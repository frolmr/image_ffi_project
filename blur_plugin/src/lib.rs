//! `blur` plugin: box blur with a configurable radius and iteration count.
//!
//! Parameters (see `params/blur.txt`):
//! - `radius=<u32>` (default `1`) - half the side of the averaging square
//! - `iterations=<u32>` (default `1`) - number of blur passes
//!
//! A box blur is separable: one horizontal pass plus one vertical pass is
//! equivalent to averaging a square window, but costs `O(width * height)` per
//! iteration instead of `O(width * height * radius^2)`.

use std::os::raw::c_char;

use plugin_interface::{ParamError, Params};

const DEFAULT_RADIUS: u32 = 1;
const DEFAULT_ITERATIONS: u32 = 1;

/// Parameters accepted by the blur plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlurParams {
    pub radius: u32,
    pub iterations: u32,
}

impl Default for BlurParams {
    fn default() -> Self {
        Self {
            radius: DEFAULT_RADIUS,
            iterations: DEFAULT_ITERATIONS,
        }
    }
}

impl BlurParams {
    /// Parses the plugin parameter string.
    ///
    /// Missing keys keep their default values; unknown keys are ignored.
    /// Malformed entries and non-numeric values are errors.
    pub fn parse(input: &str) -> Result<Self, ParamError> {
        let params = Params::parse(input)?;
        let defaults = Self::default();

        Ok(Self {
            radius: params.get_u32("radius", defaults.radius)?,
            iterations: params.get_u32("iterations", defaults.iterations)?,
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
                let params = BlurParams::parse(raw_params).map_err(|error| error.to_string())?;
                blur_rgba(buffer, width, height, &params);
                Ok(())
            },
        );
    }
}

/// Applies `params.iterations` box-blur passes to `buffer` in place.
///
/// `radius == 0` or `iterations == 0` leaves the image unchanged.
pub fn blur_rgba(buffer: &mut [u8], width: u32, height: u32, params: &BlurParams) {
    let width = width as usize;
    let height = height as usize;

    if width == 0 || height == 0 || params.radius == 0 || params.iterations == 0 {
        return;
    }

    let Some(expected_len) = width
        .checked_mul(height)
        .and_then(|pixels| pixels.checked_mul(4))
    else {
        return;
    };
    debug_assert_eq!(buffer.len(), expected_len);

    let radius = params.radius as usize;
    let mut scratch = vec![0_u8; expected_len];

    for _ in 0..params.iterations {
        blur_lines(buffer, &mut scratch, height, width, 4, radius, |row| {
            row * width * 4
        });
        blur_lines(
            &scratch,
            buffer,
            width,
            height,
            width * 4,
            radius,
            |column| column * 4,
        );
    }
}

fn blur_lines(
    src: &[u8],
    dst: &mut [u8],
    line_count: usize,
    line_len: usize,
    stride: usize,
    radius: usize,
    line_offset: impl Fn(usize) -> usize,
) {
    debug_assert!(line_len > 0);

    for line in 0..line_count {
        let base = line_offset(line);
        let offset = |position: usize| base + position * stride;

        let initial_end = radius.min(line_len - 1);
        let mut sums = [0_u64; 4];
        for position in 0..=initial_end {
            let index = offset(position);
            for (channel, sum) in sums.iter_mut().enumerate() {
                *sum += src[index + channel] as u64;
            }
        }
        let mut count = initial_end + 1;

        for position in 0..line_len {
            let index = offset(position);
            let divisor = count as u64;
            for (channel, sum) in sums.iter().enumerate() {
                dst[index + channel] = ((sum + divisor / 2) / divisor) as u8;
            }

            let old_start = position.saturating_sub(radius);
            let new_start = (position + 1).saturating_sub(radius);
            let old_end = position.saturating_add(radius).min(line_len - 1);
            let new_end = (position + 1).saturating_add(radius).min(line_len - 1);

            if new_end > old_end {
                let index = offset(new_end);
                for (channel, sum) in sums.iter_mut().enumerate() {
                    *sum += src[index + channel] as u64;
                }
                count += 1;
            }
            if new_start > old_start {
                let index = offset(old_start);
                for (channel, sum) in sums.iter_mut().enumerate() {
                    *sum -= src[index + channel] as u64;
                }
                count -= 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;

    use super::*;

    fn naive_box_blur(src: &[u8], width: usize, height: usize, radius: usize) -> Vec<u8> {
        let mut out = vec![0_u8; src.len()];

        for y in 0..height {
            for x in 0..width {
                let y0 = y.saturating_sub(radius);
                let y1 = (y + radius).min(height - 1);
                let x0 = x.saturating_sub(radius);
                let x1 = (x + radius).min(width - 1);
                let count = (y1 - y0 + 1) * (x1 - x0 + 1);

                for channel in 0..4 {
                    let mut sum = 0_u64;
                    for yy in y0..=y1 {
                        for xx in x0..=x1 {
                            sum += src[(yy * width + xx) * 4 + channel] as u64;
                        }
                    }
                    let divisor = count as u64;
                    out[(y * width + x) * 4 + channel] = ((sum + divisor / 2) / divisor) as u8;
                }
            }
        }

        out
    }

    fn gradient_buffer(width: usize, height: usize) -> Vec<u8> {
        (0..width * height * 4)
            .map(|index| ((index * 37 + 11) % 256) as u8)
            .collect()
    }

    #[test]
    fn parses_explicit_parameters() {
        let params = BlurParams::parse("radius=4,iterations=3").unwrap();

        assert_eq!(
            params,
            BlurParams {
                radius: 4,
                iterations: 3,
            }
        );
    }

    #[test]
    fn empty_string_uses_defaults() {
        assert_eq!(BlurParams::parse("").unwrap(), BlurParams::default());
    }

    #[test]
    fn missing_iterations_keeps_default() {
        let params = BlurParams::parse("radius=5").unwrap();

        assert_eq!(params.radius, 5);
        assert_eq!(params.iterations, DEFAULT_ITERATIONS);
    }

    #[test]
    fn unknown_keys_are_ignored() {
        let params = BlurParams::parse("radius=2,sharpen=9").unwrap();

        assert_eq!(params.radius, 2);
    }

    #[test]
    fn non_numeric_value_is_rejected() {
        assert!(BlurParams::parse("radius=wide").is_err());
        assert!(BlurParams::parse("iterations=1.5").is_err());
    }

    #[test]
    fn empty_value_is_rejected() {
        assert!(BlurParams::parse("radius=").is_err());
    }

    #[test]
    fn malformed_entry_is_rejected() {
        assert!(BlurParams::parse("radius").is_err());
    }

    #[test]
    fn uniform_buffer_is_unchanged() {
        let (width, height) = (6_usize, 4_usize);
        let mut buffer = Vec::with_capacity(width * height * 4);
        for _ in 0..width * height {
            buffer.extend_from_slice(&[100, 150, 200, 255]);
        }
        let original = buffer.clone();

        blur_rgba(
            &mut buffer,
            width as u32,
            height as u32,
            &BlurParams {
                radius: 2,
                iterations: 3,
            },
        );

        assert_eq!(buffer, original);
    }

    fn assert_within_rounding(actual: &[u8], expected: &[u8], context: &str) {
        assert_eq!(actual.len(), expected.len());

        for (index, (actual, expected)) in actual.iter().zip(expected).enumerate() {
            let difference = (*actual as i16 - *expected as i16).abs();
            assert!(
                difference <= 1,
                "{context}: byte {index} is {actual}, expected {expected} (difference {difference})"
            );
        }
    }

    #[test]
    fn bright_center_spreads_to_neighbors() {
        let (width, height) = (3_usize, 3_usize);
        let mut buffer = vec![0_u8; width * height * 4];
        let center = (width + 1) * 4;
        buffer[center..center + 4].copy_from_slice(&[255, 255, 255, 255]);

        blur_rgba(
            &mut buffer,
            3,
            3,
            &BlurParams {
                radius: 1,
                iterations: 1,
            },
        );

        for (index, pixel) in buffer.as_chunks::<4>().0.iter().enumerate() {
            assert!(
                pixel.iter().any(|&value| value > 0),
                "pixel {index} stayed black"
            );
        }
        assert!(buffer[center] < 255, "the center should be dimmed");
    }

    #[test]
    fn separable_blur_matches_naive_box_blur() {
        let (width, height) = (5_usize, 7_usize);
        let source = gradient_buffer(width, height);

        for radius in [1_u32, 2, 3] {
            let mut actual = source.clone();
            blur_rgba(
                &mut actual,
                width as u32,
                height as u32,
                &BlurParams {
                    radius,
                    iterations: 1,
                },
            );

            let expected = naive_box_blur(&source, width, height, radius as usize);
            assert_within_rounding(&actual, &expected, &format!("radius {radius}"));
        }
    }

    #[test]
    fn zero_radius_and_zero_iterations_are_identity() {
        let (width, height) = (4_usize, 4_usize);
        let source = gradient_buffer(width, height);

        for params in [
            BlurParams {
                radius: 0,
                iterations: 3,
            },
            BlurParams {
                radius: 2,
                iterations: 0,
            },
        ] {
            let mut buffer = source.clone();
            blur_rgba(&mut buffer, width as u32, height as u32, &params);
            assert_eq!(buffer, source);
        }
    }

    #[test]
    fn ffi_entry_point_applies_blur() {
        let (width, height) = (3_usize, 3_usize);
        let mut buffer = vec![0_u8; width * height * 4];
        let center = (width + 1) * 4;
        buffer[center..center + 4].copy_from_slice(&[255, 255, 255, 255]);
        let params = CString::new("radius=1,iterations=1").unwrap();

        process_image(3, 3, buffer.as_mut_ptr(), params.as_ptr());

        for pixel in buffer.as_chunks::<4>().0 {
            assert!(pixel.iter().any(|&value| value > 0));
        }
    }
}
