//! Shared contract between the host application and the plugins.
//!
//! Keeping the FFI signature and the panic boundary in one crate prevents the
//! host and the plugins from drifting apart: a mismatch would be undefined
//! behaviour, not a type error at compile time.

mod ffi;
pub mod params;

pub use ffi::{
    PLUGIN_LAST_ERROR_SYMBOL, PROCESS_IMAGE_SYMBOL, PluginLastErrorFn, ProcessImageFn,
    plugin_last_error, run_guarded,
};
pub use params::{ParamError, Params};
