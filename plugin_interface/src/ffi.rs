//! FFI-side helpers shared by every plugin.
//!
//! The host passes raw pointers across the boundary; this module is the single
//! place where those pointers are turned into safe Rust values, checked, and
//! guarded against panics.

use std::any::Any;
use std::cell::RefCell;
use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// Signature of the `process_image` symbol exported by every plugin.
///
/// # Safety
///
/// The caller must guarantee that:
/// - `rgba_data` points to a writable buffer of `width * height * 4` bytes;
/// - `params` is either null or a valid, NUL-terminated C string;
/// - both the buffer and the string stay valid for the whole call.
pub type ProcessImageFn = unsafe extern "C" fn(u32, u32, *mut u8, *const c_char);

/// NUL-terminated symbol name expected by [`libloading::Library::get`].
pub const PROCESS_IMAGE_SYMBOL: &[u8] = b"process_image\0";

/// Optional symbol exported by plugins built with this crate.
///
/// It returns the most recent plugin error as a NUL-terminated string, or null
/// after a successful call. The pointer is owned by the plugin and stays valid
/// until the next plugin call on the same thread; the host must copy it before
/// calling the plugin again.
pub const PLUGIN_LAST_ERROR_SYMBOL: &[u8] = b"plugin_last_error\0";

/// Signature of the optional [`PLUGIN_LAST_ERROR_SYMBOL`] accessor.
pub type PluginLastErrorFn = unsafe extern "C" fn() -> *const c_char;

thread_local! {
    /// Error recorded by the most recent [`run_guarded`] call on this thread.
    static LAST_ERROR: RefCell<Option<CString>> = const { RefCell::new(None) };
}

/// Runs the body of a plugin's `process_image` with the FFI contract checked.
///
/// The closure receives the RGBA buffer, its dimensions, and the parameter
/// string. It must either succeed or return a human-readable error; it must
/// not keep references to the buffer after returning.
///
/// The guard:
/// - rejects null pointers, overflowing dimensions, and non-UTF-8 parameters;
/// - keeps a backup of the RGBA buffer and restores it if the closure returns
///   an error or panics, matching the "buffer unchanged on failure" contract;
/// - contains panics with [`catch_unwind`], so they never cross the FFI
///   boundary (crossing it would be undefined behaviour);
/// - stores the failure message for [`plugin_last_error`]; the host is
///   responsible for reporting it. The `log` facade is not used here because a
///   cdylib may link its own copy of `log`, and its records would not reliably
///   reach the host's logger.
///
/// # Safety
///
/// The caller must guarantee that:
/// - `rgba_data` is non-null and points to a writable buffer of
///   `width * height * 4` bytes for the whole call;
/// - if `params` is not null, it points to a valid NUL-terminated C string
///   that stays valid for the whole call.
pub unsafe fn run_guarded<F>(
    width: u32,
    height: u32,
    rgba_data: *mut u8,
    params: *const c_char,
    process: F,
) where
    F: FnOnce(&mut [u8], u32, u32, &str) -> Result<(), String>,
{
    clear_last_error();

    let Some(len) = rgba_len(width, height) else {
        record_failure(
            "invalid dimensions: width * height * 4 overflows usize; processing skipped",
        );
        return;
    };

    if rgba_data.is_null() {
        record_failure("received a null RGBA pointer; processing skipped");
        return;
    }

    let params = match unsafe { params_to_string(params) } {
        Ok(params) => params,
        Err(message) => {
            record_failure(&format!("{message}; processing skipped"));
            return;
        }
    };

    let buffer = unsafe { std::slice::from_raw_parts_mut(rgba_data, len) };

    let backup = buffer.to_vec();

    let outcome = catch_unwind(AssertUnwindSafe(|| process(buffer, width, height, &params)));

    match outcome {
        Ok(Ok(())) => {}
        Ok(Err(message)) => {
            buffer.copy_from_slice(&backup);
            record_failure(&format!("{message}; image buffer rolled back"));
        }
        Err(payload) => {
            buffer.copy_from_slice(&backup);
            record_failure(&format!(
                "panic caught at the FFI boundary: {}; image buffer rolled back",
                panic_message(payload.as_ref())
            ));
        }
    }
}

fn rgba_len(width: u32, height: u32) -> Option<usize> {
    (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)
}

/// Converts the host's parameter pointer into an owned Rust string.
///
/// # Safety
///
/// `params` must be null or point to a valid NUL-terminated C string.
unsafe fn params_to_string(params: *const c_char) -> Result<String, String> {
    if params.is_null() {
        return Ok(String::new());
    }

    let c_str = unsafe { CStr::from_ptr(params) };
    c_str
        .to_str()
        .map(str::to_owned)
        .map_err(|error| format!("parameters are not valid UTF-8: {error}"))
}

fn panic_message(payload: &(dyn Any + Send)) -> &str {
    if let Some(message) = payload.downcast_ref::<&str>() {
        message
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.as_str()
    } else {
        "non-string panic payload"
    }
}

/// Returns the error recorded by the last [`run_guarded`] call on this thread.
///
/// A null pointer means that the call succeeded. The returned pointer is valid
/// until the next plugin call on the same thread; the host must copy the string
/// immediately. Plugins built with this crate export this symbol so the host
/// can detect plugin-side failures even though `process_image` returns `void`.
#[unsafe(no_mangle)]
pub extern "C" fn plugin_last_error() -> *const c_char {
    LAST_ERROR.with(|slot| {
        slot.borrow()
            .as_ref()
            .map_or(std::ptr::null(), |message| message.as_ptr())
    })
}

fn clear_last_error() {
    LAST_ERROR.with(|slot| *slot.borrow_mut() = None);
}

fn record_failure(message: &str) {
    let sanitized = message.replace('\0', "\\0");

    if let Ok(message) = CString::new(sanitized) {
        LAST_ERROR.with(|slot| *slot.borrow_mut() = Some(message));
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::ffi::{CStr, CString};
    use std::ptr;

    use super::*;

    unsafe fn last_error() -> Option<String> {
        let pointer = plugin_last_error();
        if pointer.is_null() {
            return None;
        }

        Some(
            unsafe { CStr::from_ptr(pointer) }
                .to_string_lossy()
                .into_owned(),
        )
    }

    #[test]
    fn passes_buffer_dimensions_and_params_to_the_plugin() {
        let mut buffer = vec![0_u8; 4];
        let params = CString::new("horizontal=true").unwrap();
        let mut seen = None;

        unsafe {
            run_guarded(
                1,
                1,
                buffer.as_mut_ptr(),
                params.as_ptr(),
                |buf, width, height, raw_params| {
                    seen = Some((width, height, raw_params.to_owned()));
                    buf.copy_from_slice(&[7, 8, 9, 10]);
                    Ok(())
                },
            );
        }

        assert_eq!(seen, Some((1, 1, "horizontal=true".to_owned())));
        assert_eq!(buffer, [7, 8, 9, 10]);
    }

    #[test]
    fn treats_null_params_as_empty_string() {
        let mut buffer = vec![0_u8; 4];

        unsafe {
            run_guarded(
                1,
                1,
                buffer.as_mut_ptr(),
                ptr::null(),
                |_, _, _, raw_params| {
                    assert_eq!(raw_params, "");
                    Ok(())
                },
            );
        }
    }

    #[test]
    fn null_buffer_is_rejected_without_calling_the_plugin() {
        let called = Cell::new(false);

        unsafe {
            run_guarded(1, 1, ptr::null_mut(), ptr::null(), |_, _, _, _| {
                called.set(true);
                Ok(())
            });
        }

        assert!(!called.get());
    }

    #[test]
    fn error_rolls_back_partial_changes() {
        let mut buffer = vec![1_u8, 2, 3, 4];

        unsafe {
            run_guarded(1, 1, buffer.as_mut_ptr(), ptr::null(), |buf, _, _, _| {
                buf.fill(9);
                Err("plugin failed".to_owned())
            });
        }

        assert_eq!(buffer, [1, 2, 3, 4]);
    }

    #[test]
    fn exposes_failure_and_clears_it_on_success() {
        let mut buffer = vec![1_u8; 4];

        unsafe {
            run_guarded(1, 1, buffer.as_mut_ptr(), ptr::null(), |buf, _, _, _| {
                buf.fill(9);
                Err("bad parameters".to_owned())
            });

            assert_eq!(
                last_error().as_deref(),
                Some("bad parameters; image buffer rolled back")
            );

            run_guarded(1, 1, buffer.as_mut_ptr(), ptr::null(), |_, _, _, _| Ok(()));

            assert_eq!(last_error(), None);
        }
    }

    #[test]
    fn panic_is_contained_and_rolls_back_partial_changes() {
        let mut buffer = vec![5_u8; 4];

        let previous_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));

        let result = catch_unwind(AssertUnwindSafe(|| unsafe {
            run_guarded(1, 1, buffer.as_mut_ptr(), ptr::null(), |buf, _, _, _| {
                buf.fill(0);
                panic!("deliberate test panic");
            });
        }));

        std::panic::set_hook(previous_hook);

        assert!(result.is_ok(), "the panic must not escape the guard");
        assert_eq!(buffer, [5, 5, 5, 5]);

        let message = unsafe { last_error() }.expect("panic should be recorded");
        assert!(message.contains("panic caught at the FFI boundary"));
    }
}
