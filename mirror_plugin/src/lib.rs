//! `mirror` plugin: reflects the image horizontally and/or vertically.
//!
//! Parameters (see `params/mirror.txt`):
//! - `horizontal=true|false` (default `false`)
//! - `vertical=true|false` (default `false`)

use std::os::raw::c_char;

use plugin_interface::{ParamError, Params};

/// Parameters accepted by the mirror plugin.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MirrorParams {
    pub horizontal: bool,
    pub vertical: bool,
}

impl MirrorParams {
    /// Parses the plugin parameter string.
    ///
    /// Missing keys keep their default (`false`) values; unknown keys are
    /// ignored. A malformed entry or a non-boolean value is an error.
    pub fn parse(input: &str) -> Result<Self, ParamError> {
        let params = Params::parse(input)?;
        let defaults = Self::default();

        Ok(Self {
            horizontal: params.get_bool("horizontal", defaults.horizontal)?,
            vertical: params.get_bool("vertical", defaults.vertical)?,
        })
    }
}

/// FFI entry point. See [`plugin_interface::ProcessImageFn`] for the contract.
// `run_guarded` checks the pointers; a Rust caller cannot prove the C contract,
// which is why this exported function must stay `unsafe` in spirit.
#[allow(clippy::not_unsafe_ptr_arg_deref)]
#[unsafe(no_mangle)]
pub extern "C" fn process_image(
    width: u32,
    height: u32,
    rgba_data: *mut u8,
    params: *const c_char,
) {
    // SAFETY: the host guarantees a valid RGBA buffer of `width * height * 4`
    // bytes and a NUL-terminated (or null) parameter string for this call.
    unsafe {
        plugin_interface::run_guarded(
            width,
            height,
            rgba_data,
            params,
            |buffer, width, height, raw_params| {
                let params = MirrorParams::parse(raw_params).map_err(|error| error.to_string())?;
                mirror_rgba(buffer, width, height, &params);
                Ok(())
            },
        );
    }
}

fn mirror_rgba(buffer: &mut [u8], width: u32, height: u32, params: &MirrorParams) {
    let width = width as usize;
    let height = height as usize;
    let row_len = width * 4;

    if params.horizontal {
        for row in 0..height {
            let row_start = row * row_len;
            for x in 0..width / 2 {
                swap_pixels(buffer, row_start + x * 4, row_start + (width - 1 - x) * 4);
            }
        }
    }

    if params.vertical {
        for y in 0..height / 2 {
            let top_start = y * row_len;
            let bottom_start = (height - 1 - y) * row_len;
            for x in 0..width {
                swap_pixels(buffer, top_start + x * 4, bottom_start + x * 4);
            }
        }
    }
}

fn swap_pixels(buffer: &mut [u8], left: usize, right: usize) {
    for channel in 0..4 {
        buffer.swap(left + channel, right + channel);
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;

    use super::*;

    fn buffer_2x2() -> Vec<u8> {
        vec![
            10, 11, 12, 13, //
            20, 21, 22, 23, //
            30, 31, 32, 33, //
            40, 41, 42, 43, //
        ]
    }

    #[test]
    fn parses_explicit_flags() {
        let params = MirrorParams::parse("horizontal=true,vertical=false").unwrap();

        assert_eq!(
            params,
            MirrorParams {
                horizontal: true,
                vertical: false,
            }
        );
    }

    #[test]
    fn missing_keys_keep_defaults() {
        let params = MirrorParams::parse("").unwrap();
        assert_eq!(params, MirrorParams::default());

        let params = MirrorParams::parse("horizontal=true").unwrap();
        assert!(params.horizontal);
        assert!(!params.vertical);
    }

    #[test]
    fn unknown_keys_are_ignored() {
        let params = MirrorParams::parse("horizontal=true,unknown=1").unwrap();
        assert!(params.horizontal);
    }

    #[test]
    fn invalid_boolean_is_rejected() {
        assert!(MirrorParams::parse("horizontal=perhaps").is_err());
    }

    #[test]
    fn malformed_entry_is_rejected() {
        assert!(MirrorParams::parse("horizontal").is_err());
    }

    #[test]
    fn horizontal_mirror_flips_columns() {
        let mut buffer = buffer_2x2();
        let params = MirrorParams {
            horizontal: true,
            vertical: false,
        };

        mirror_rgba(&mut buffer, 2, 2, &params);

        assert_eq!(
            buffer,
            [
                20, 21, 22, 23, //
                10, 11, 12, 13, //
                40, 41, 42, 43, //
                30, 31, 32, 33, //
            ]
        );
    }

    #[test]
    fn vertical_mirror_flips_rows() {
        let mut buffer = buffer_2x2();
        let params = MirrorParams {
            horizontal: false,
            vertical: true,
        };

        mirror_rgba(&mut buffer, 2, 2, &params);

        assert_eq!(
            buffer,
            [
                30, 31, 32, 33, //
                40, 41, 42, 43, //
                10, 11, 12, 13, //
                20, 21, 22, 23, //
            ]
        );
    }

    #[test]
    fn both_axes_rotate_by_180_degrees() {
        let mut buffer = buffer_2x2();
        let params = MirrorParams {
            horizontal: true,
            vertical: true,
        };

        mirror_rgba(&mut buffer, 2, 2, &params);

        assert_eq!(
            buffer,
            [
                40, 41, 42, 43, //
                30, 31, 32, 33, //
                20, 21, 22, 23, //
                10, 11, 12, 13, //
            ]
        );
    }

    #[test]
    fn no_flags_leave_buffer_untouched() {
        let mut buffer = buffer_2x2();
        let original = buffer.clone();

        mirror_rgba(&mut buffer, 2, 2, &MirrorParams::default());

        assert_eq!(buffer, original);
    }

    #[test]
    fn ffi_entry_point_applies_mirroring() {
        let mut buffer = buffer_2x2();
        let params = CString::new("horizontal=true,vertical=false").unwrap();

        process_image(2, 2, buffer.as_mut_ptr(), params.as_ptr());

        assert_eq!(
            buffer,
            [
                20, 21, 22, 23, //
                10, 11, 12, 13, //
                40, 41, 42, 43, //
                30, 31, 32, 33, //
            ]
        );
    }
}
