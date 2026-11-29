//! Fitting a picture into a box, and scaling it there.

use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};

use crate::{Channels, Full, ImageError};

/// The filter pictures are scaled down with. Its kernel widens with the reduction, so every
/// pixel of the picture counts towards what is shown and fine detail averages out rather
/// than flickering as it moves (`tests::scale_should_not_shimmer_as_fine_detail_moves`).
const FILTER: FilterType = FilterType::Hamming;

/// The largest size with the picture's shape that fits inside `box_width × box_height`,
/// and never larger than the picture itself. Neither side is less than one pixel.
pub fn fitted(width: u32, height: u32, box_width: u32, box_height: u32) -> (u32, u32) {
    let scale = (f64::from(box_width) / f64::from(width))
        .min(f64::from(box_height) / f64::from(height))
        .min(1.0);
    let side = |n: u32| ((f64::from(n) * scale).round() as u32).max(1);
    (side(width), side(height))
}

/// Scales pictures, keeping the resampler's buffers between them.
#[derive(Debug, Default)]
pub(crate) struct Scaler {
    resizer: Resizer,
    /// A copy of a picture whose rows the resampler cannot step over in place.
    packed: Vec<u8>,
}

impl Scaler {
    /// The picture at `width × height`, as packed RGBA.
    pub(crate) fn scale(
        &mut self,
        full: &Full,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, ImageError> {
        let channels = full.channels;
        let n = channels.bytes();
        if (width, height) == (full.width, full.height) {
            let mut out = Vec::with_capacity(width as usize * height as usize * 4);
            for y in 0..height as usize {
                to_rgba(full.row(y), channels, &mut out);
            }
            return Ok(out);
        }
        let pixel_type = match channels {
            Channels::Gray => PixelType::U8,
            Channels::Rgb | Channels::Bgr => PixelType::U8x3,
            Channels::Rgba | Channels::Bgra => PixelType::U8x4,
        };
        let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FILTER));
        // The resampler reads rows with no padding between them. Rows padded by a whole
        // number of pixels are a wider picture cropped, read in place; others are copied.
        let (source, options) = if full.stride.is_multiple_of(n)
            && full.data.len() >= full.stride * full.height as usize
        {
            let source = ImageRef::new(
                (full.stride / n) as u32,
                full.height,
                &full.data,
                pixel_type,
            )
            .map_err(|_| internal())?;
            let crop = options.crop(0.0, 0.0, f64::from(full.width), f64::from(full.height));
            (source, crop)
        } else {
            self.packed.clear();
            for y in 0..full.height as usize {
                self.packed.extend_from_slice(full.row(y));
            }
            let source = ImageRef::new(full.width, full.height, &self.packed, pixel_type)
                .map_err(|_| internal())?;
            (source, options)
        };
        let mut scaled = Image::new(width, height, pixel_type);
        self.resizer
            .resize(&source, &mut scaled, &options)
            .map_err(|_| internal())?;
        let mut out = Vec::with_capacity(width as usize * height as usize * 4);
        to_rgba(scaled.buffer(), channels, &mut out);
        Ok(out)
    }
}

/// The resampler refuses only pictures whose buffers do not match their sizes, which
/// these always do.
fn internal() -> ImageError {
    ImageError::Unsupported("a picture the resampler refused".into())
}

/// Packed pixels in `channels`, appended to `out` as RGBA.
fn to_rgba(pixels: &[u8], channels: Channels, out: &mut Vec<u8>) {
    match channels {
        Channels::Gray => out.extend(pixels.iter().flat_map(|&g| [g, g, g, 255])),
        Channels::Rgb => out.extend(
            pixels
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2], 255]),
        ),
        Channels::Bgr => out.extend(
            pixels
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|p| [p[2], p[1], p[0], 255]),
        ),
        Channels::Rgba => out.extend_from_slice(pixels),
        Channels::Bgra => out.extend(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| [p[2], p[1], p[0], p[3]]),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fitted_should_keep_the_shape_inside_a_wider_box() {
        assert_eq!(fitted(1920, 1080, 1000, 360), (640, 360));
    }

    #[test]
    fn fitted_should_keep_the_shape_inside_a_taller_box() {
        assert_eq!(fitted(1920, 1080, 640, 1000), (640, 360));
    }

    #[test]
    fn fitted_should_never_enlarge_a_picture() {
        assert_eq!(fitted(320, 240, 1920, 1080), (320, 240));
    }

    #[test]
    fn fitted_should_round_the_shorter_side() {
        assert_eq!(fitted(1920, 1080, 100, 100), (100, 56));
    }

    #[test]
    fn fitted_should_keep_a_side_of_at_least_one_pixel() {
        assert_eq!(fitted(10_000, 2, 100, 100), (100, 1));
    }
}
