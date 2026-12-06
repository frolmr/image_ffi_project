//! Resolution and loading of plugin dynamic libraries.
//!
//! The CLI accepts only the bare plugin name (`mirror`); the OS-specific
//! prefix/suffix is added here. [`Plugin`] keeps the loaded [`Library`] alive
//! for as long as the symbol may be called.

use std::ffi::CStr;
use std::path::{Path, PathBuf};

use libloading::{Library, Symbol};
use plugin_interface::{
    PLUGIN_LAST_ERROR_SYMBOL, PROCESS_IMAGE_SYMBOL, PluginLastErrorFn, ProcessImageFn,
};

use crate::error::{AppError, Result};
use crate::image_io::expected_len;

/// Returns the platform-specific file name for a plugin:
/// `lib{name}.so` (Linux), `lib{name}.dylib` (macOS), `{name}.dll` (Windows).
pub fn library_file_name(plugin_name: &str) -> String {
    format!(
        "{}{}{}",
        std::env::consts::DLL_PREFIX,
        plugin_name,
        std::env::consts::DLL_SUFFIX
    )
}

/// Validates a bare plugin name and builds `{plugin_path}/{library_file_name}`.
pub fn resolve_plugin_path(plugin_path: &Path, plugin_name: &str) -> Result<PathBuf> {
    validate_plugin_name(plugin_name)?;
    Ok(plugin_path.join(library_file_name(plugin_name)))
}

fn validate_plugin_name(plugin_name: &str) -> Result<()> {
    let invalid = |reason: &'static str| AppError::InvalidPluginName {
        name: plugin_name.to_owned(),
        reason,
    };

    if plugin_name.is_empty() {
        return Err(invalid("the name must not be empty"));
    }
    if plugin_name.contains('/') || plugin_name.contains('\\') || matches!(plugin_name, "." | "..")
    {
        return Err(invalid("pass a bare plugin name, not a path"));
    }
    if plugin_name.ends_with(".so")
        || plugin_name.ends_with(".dylib")
        || plugin_name.ends_with(".dll")
    {
        return Err(invalid("omit the library extension"));
    }

    Ok(())
}

/// A plugin loaded from a dynamic library.
///
/// The [`Library`] is owned by this value, and the [`Symbol`] used for a call
/// is borrowed from it, so the library cannot be unloaded while the plugin
/// function is running.
pub struct Plugin {
    library: Library,
    path: PathBuf,
    has_error_channel: bool,
}

impl Plugin {
    /// Opens the plugin library at `path` and verifies that it exports
    /// `process_image`.
    ///
    /// # Safety
    ///
    /// This is a safe wrapper, but loading a dynamic library executes its
    /// platform-specific initializers. The path comes from the user's
    /// `--plugin-path` and is expected to point at a trusted plugin build.
    pub fn load(path: &Path) -> Result<Self> {
        if !path.is_file() {
            return Err(AppError::PluginNotFound {
                path: path.to_path_buf(),
            });
        }

        let library = unsafe { Library::new(path) }.map_err(|source| AppError::PluginLoad {
            path: path.to_path_buf(),
            source,
        })?;

        let _symbol: Symbol<'_, ProcessImageFn> = unsafe { library.get(PROCESS_IMAGE_SYMBOL) }
            .map_err(|source| AppError::PluginSymbol {
                path: path.to_path_buf(),
                source,
            })?;

        let has_error_channel =
            unsafe { library.get::<PluginLastErrorFn>(PLUGIN_LAST_ERROR_SYMBOL) }.is_ok();
        if !has_error_channel {
            log::warn!(
                "plugin `{}` does not export `plugin_last_error`; \
                 plugin-side failures will not be detected",
                path.display()
            );
        }

        Ok(Self {
            library,
            path: path.to_path_buf(),
            has_error_channel,
        })
    }

    /// Calls the plugin's `process_image`, which modifies `pixels` in place.
    ///
    /// `pixels` must be an RGBA8 buffer of exactly `width * height * 4` bytes.
    pub fn process_image(
        &self,
        width: u32,
        height: u32,
        pixels: &mut [u8],
        params: &CStr,
    ) -> Result<()> {
        let expected = expected_len(width, height)?;
        if pixels.len() != expected {
            return Err(AppError::InvalidBuffer {
                width,
                height,
                expected,
                actual: pixels.len(),
            });
        }

        let symbol: Symbol<'_, ProcessImageFn> = unsafe { self.library.get(PROCESS_IMAGE_SYMBOL) }
            .map_err(|source| AppError::PluginSymbol {
                path: self.path.clone(),
                source,
            })?;

        unsafe { symbol(width, height, pixels.as_mut_ptr(), params.as_ptr()) };

        if self.has_error_channel {
            self.check_last_error()?;
        }

        Ok(())
    }

    fn check_last_error(&self) -> Result<()> {
        let get_error: Symbol<'_, PluginLastErrorFn> = unsafe {
            self.library.get(PLUGIN_LAST_ERROR_SYMBOL)
        }
        .map_err(|source| AppError::PluginSymbol {
            path: self.path.clone(),
            source,
        })?;

        let pointer = unsafe { get_error() };
        if pointer.is_null() {
            return Ok(());
        }

        let message = unsafe { CStr::from_ptr(pointer) }
            .to_string_lossy()
            .into_owned();

        Err(AppError::PluginFailed {
            plugin: self.path.clone(),
            message,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_file_name_follows_platform_rules() {
        let name = library_file_name("mirror");

        #[cfg(target_os = "linux")]
        assert_eq!(name, "libmirror.so");
        #[cfg(target_os = "macos")]
        assert_eq!(name, "libmirror.dylib");
        #[cfg(target_os = "windows")]
        assert_eq!(name, "mirror.dll");
    }

    #[test]
    fn plugin_path_is_joined_to_library_name() {
        let path = resolve_plugin_path(Path::new("target/debug"), "blur").unwrap();
        assert_eq!(
            path,
            Path::new("target/debug").join(library_file_name("blur"))
        );
    }

    #[test]
    fn rejects_paths_and_extensions() {
        assert!(resolve_plugin_path(Path::new("."), "../mirror").is_err());
        assert!(resolve_plugin_path(Path::new("."), "libmirror.so").is_err());
        assert!(resolve_plugin_path(Path::new("."), "").is_err());
    }

    #[test]
    fn missing_library_is_reported() {
        let path = std::env::temp_dir().join(format!(
            "image_processor_missing_plugin_{}.so",
            std::process::id()
        ));

        assert!(matches!(
            Plugin::load(&path),
            Err(AppError::PluginNotFound { .. })
        ));
    }
}
