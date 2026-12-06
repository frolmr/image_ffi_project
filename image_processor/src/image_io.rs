//! Image decoding and PNG encoding.
//!
//! The pipeline works with a single flat RGBA byte buffer because that is the
//! representation shared with the plugins over FFI.

use std::path::Path;

use image::{ImageFormat, RgbaImage};

use crate::error::{AppError, Result};

/// A decoded image: dimensions plus a flat RGBA8 buffer (`width * height * 4` bytes).
#[derive(Debug)]
pub struct LoadedImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Decodes an image from `path`.
///
/// `image::open` detects the format from the file contents, not the extension,
/// so any format enabled in `Cargo.toml` is accepted. The result is converted
/// to RGBA8 regardless of the source color type.
pub fn load_image(path: &Path) -> Result<LoadedImage> {
    let image = image::open(path).map_err(|source| AppError::ImageLoad {
        path: path.to_path_buf(),
        source,
    })?;

    let rgba = image.to_rgba8();
    let (width, height) = rgba.dimensions();

    Ok(LoadedImage {
        width,
        height,
        pixels: rgba.into_raw(),
    })
}

/// Encodes `pixels` as a PNG file at `path`.
///
/// The output format is always PNG, regardless of the output extension.
pub fn save_png(path: &Path, width: u32, height: u32, pixels: Vec<u8>) -> Result<()> {
    let expected = expected_len(width, height)?;
    let actual = pixels.len();
    if actual != expected {
        return Err(AppError::InvalidBuffer {
            width,
            height,
            expected,
            actual,
        });
    }

    let buffer = RgbaImage::from_raw(width, height, pixels).ok_or(AppError::InvalidBuffer {
        width,
        height,
        expected,
        actual,
    })?;

    buffer
        .save_with_format(path, ImageFormat::Png)
        .map_err(|source| AppError::ImageSave {
            path: path.to_path_buf(),
            source,
        })
}

/// Number of RGBA bytes for the given dimensions, with overflow checking.
pub fn expected_len(width: u32, height: u32) -> Result<usize> {
    (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or(AppError::DimensionsOverflow { width, height })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn temp_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("image_processor_{}_{name}", std::process::id()))
    }

    #[test]
    fn png_round_trip_preserves_rgba_pixels() {
        let path = temp_path("round_trip.png");
        let pixels = vec![
            255, 0, 0, 255, //
            0, 255, 0, 255, //
            0, 0, 255, 255, //
            255, 255, 255, 128, //
        ];

        save_png(&path, 2, 2, pixels.clone()).unwrap();
        let loaded = load_image(&path).unwrap();
        fs::remove_file(&path).unwrap();

        assert_eq!((loaded.width, loaded.height), (2, 2));
        assert_eq!(loaded.pixels, pixels);
    }

    #[test]
    fn invalid_image_data_is_reported() {
        let path = temp_path("not_an_image.png");
        fs::write(&path, b"this is definitely not an image").unwrap();

        let error = load_image(&path).unwrap_err();
        fs::remove_file(&path).unwrap();

        assert!(matches!(error, AppError::ImageLoad { .. }));
    }

    #[test]
    fn expected_len_rejects_overflow() {
        assert!(expected_len(u32::MAX, u32::MAX).is_err());
    }
}
