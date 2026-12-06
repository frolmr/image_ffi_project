//! Application-level error type.

use std::path::PathBuf;

use thiserror::Error;

pub type Result<T> = std::result::Result<T, AppError>;

/// Every fallible operation in the host application returns this error.
#[derive(Debug, Error)]
pub enum AppError {
    #[error("input file not found (or not a regular file): {path}")]
    InputNotFound { path: PathBuf },

    #[error("parameters file not found (or not a regular file): {path}")]
    ParamsNotFound { path: PathBuf },

    #[error("failed to read parameters file `{path}`: {source}")]
    ParamsRead {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("parameter text contains an interior NUL byte, which cannot cross the FFI boundary")]
    ParamsNul,

    #[error("invalid plugin name `{name}`: {reason}")]
    InvalidPluginName { name: String, reason: &'static str },

    #[error("plugin library not found: {path} (run `cargo build --workspace` first)")]
    PluginNotFound { path: PathBuf },

    #[error("failed to load plugin library `{path}`: {source}")]
    PluginLoad {
        path: PathBuf,
        #[source]
        source: libloading::Error,
    },

    #[error("plugin library `{path}` does not export `process_image`: {source}")]
    PluginSymbol {
        path: PathBuf,
        #[source]
        source: libloading::Error,
    },

    #[error("plugin `{plugin}` failed: {message}")]
    PluginFailed { plugin: PathBuf, message: String },

    #[error("failed to load image `{path}`: {source}")]
    ImageLoad {
        path: PathBuf,
        #[source]
        source: image::ImageError,
    },

    #[error("failed to save PNG `{path}`: {source}")]
    ImageSave {
        path: PathBuf,
        #[source]
        source: image::ImageError,
    },

    #[error("image dimensions {width}x{height} are too large")]
    DimensionsOverflow { width: u32, height: u32 },

    #[error("RGBA buffer for {width}x{height} must be {expected} bytes, but is {actual} bytes")]
    InvalidBuffer {
        width: u32,
        height: u32,
        expected: usize,
        actual: usize,
    },
}
