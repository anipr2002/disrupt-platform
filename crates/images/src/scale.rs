//! Fitting a picture into a box, and scaling it there.

use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};

use crate::{Channels, Full, ImageError};

/// The filter pictures are scaled down with. Its kernel widens with the reduction, so every
/// pixel of the picture counts towards what is shown and detail finer than the shown picture
/// can hold averages out rather than flickering as it moves
/// (`tests::scale_should_not_shimmer_as_fine_detail_moves`). Catmull–Rom aliases a fifth
/// less than Hamming or bilinear filters, which cost the same as each other, keeps edges
/// sharper than bilinear, and costs half as much again (`docs/learnings.md`, 2026-11-29).
const FILTER: FilterType = FilterType::CatmullRom;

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
        // The resampler reads rows with no padding between them. Read as a wider picture
        // cropped, padded rows would lend their padding to the pixels at the right edge
        // (`tests::scale_should_not_let_row_padding_into_the_picture`), so they are copied.
        let packed_row = full.width as usize * n;
        let pixels: &[u8] = if full.stride == packed_row {
            &full.data
        } else {
            self.packed.clear();
            for y in 0..full.height as usize {
                self.packed.extend_from_slice(full.row(y));
            }
            &self.packed
        };
        let source =
            ImageRef::new(full.width, full.height, pixels, pixel_type).map_err(|_| internal())?;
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
    use std::borrow::Cow;

    use super::*;

    /// Vertical stripes `period` pixels apart, the first `offset` pixels along, as gray.
    fn stripes(width: u32, height: u32, period: u32, offset: u32) -> Vec<u8> {
        let row: Vec<u8> = (0..width)
            .map(|x| {
                if (x + offset) % period < period / 2 {
                    0
                } else {
                    255
                }
            })
            .collect();
        row.repeat(height as usize)
    }

    /// How much any shown pixel changes from frame to frame as stripes finer than the
    /// shown picture can hold slide by one pixel a frame.
    fn flicker(period: u32, shown: u32) -> u8 {
        let (width, height) = (1920, 24);
        let mut scaler = Scaler::default();
        let frames: Vec<Vec<u8>> = (0..period)
            .map(|offset| {
                let data = stripes(width, height, period, offset);
                let full = Full {
                    width,
                    height,
                    original: (width, height),
                    stride: width as usize,
                    channels: Channels::Gray,
                    data: Cow::Owned(data),
                };
                scaler.scale(&full, shown, 8).unwrap()
            })
            .collect();
        frames
            .windows(2)
            .flat_map(|pair| pair[0].iter().zip(&pair[1]).map(|(a, b)| a.abs_diff(*b)))
            .max()
            .unwrap()
    }

    fn full(
        width: u32,
        height: u32,
        stride: usize,
        channels: Channels,
        data: Vec<u8>,
    ) -> Full<'static> {
        Full {
            width,
            height,
            original: (width, height),
            stride,
            channels,
            data: Cow::Owned(data),
        }
    }

    /// A picture of smooth shading in `channels`, rows padded by `pad` bytes.
    fn shaded(width: u32, height: u32, channels: Channels, pad: usize) -> Full<'static> {
        let n = channels.bytes();
        let mut data = Vec::new();
        for y in 0..height as usize {
            for x in 0..width as usize {
                for c in 0..n {
                    data.push(((x * 7 + y * 3 + c * 50) % 256) as u8);
                }
            }
            data.extend(std::iter::repeat_n(0xa5, pad));
        }
        full(width, height, width as usize * n + pad, channels, data)
    }

    #[test]
    fn scale_should_not_let_row_padding_into_the_picture() {
        let packed = Scaler::default()
            .scale(&shaded(30, 20, Channels::Rgb, 0), 10, 7)
            .unwrap();
        let padded = Scaler::default()
            .scale(&shaded(30, 20, Channels::Rgb, 6), 10, 7)
            .unwrap();
        assert_eq!(padded, packed);
    }

    #[test]
    fn scale_should_copy_rows_padded_by_part_of_a_pixel() {
        let packed = Scaler::default()
            .scale(&shaded(30, 20, Channels::Rgb, 0), 10, 7)
            .unwrap();
        let padded = Scaler::default()
            .scale(&shaded(30, 20, Channels::Rgb, 5), 10, 7)
            .unwrap();
        assert_eq!(padded, packed);
    }

    #[test]
    fn scale_should_copy_a_picture_whose_last_row_has_no_padding() {
        let mut short = shaded(30, 20, Channels::Rgb, 6);
        let Cow::Owned(data) = &mut short.data else {
            unreachable!()
        };
        data.truncate(data.len() - 6);
        let packed = Scaler::default()
            .scale(&shaded(30, 20, Channels::Rgb, 0), 10, 7)
            .unwrap();
        assert_eq!(Scaler::default().scale(&short, 10, 7).unwrap(), packed);
    }

    #[test]
    fn scale_should_put_blue_and_red_in_place_after_scaling() {
        let bgr = full(4, 2, 12, Channels::Bgr, [10, 20, 30].repeat(8));
        assert_eq!(
            Scaler::default().scale(&bgr, 2, 1).unwrap(),
            [30, 20, 10, 255].repeat(2)
        );
        let bgra = full(4, 2, 16, Channels::Bgra, [10, 20, 30, 255].repeat(8));
        assert_eq!(
            Scaler::default().scale(&bgra, 2, 1).unwrap(),
            [30, 20, 10, 255].repeat(2)
        );
    }

    #[test]
    fn scale_should_show_gray_as_rgb() {
        let gray = full(4, 2, 4, Channels::Gray, vec![77; 8]);
        assert_eq!(
            Scaler::default().scale(&gray, 2, 1).unwrap(),
            [77, 77, 77, 255].repeat(2)
        );
    }

    // Scaled premultiplied, a transparent pixel lends nothing of its colour to its
    // neighbours.
    #[test]
    fn scale_should_not_let_transparent_colour_bleed() {
        let rgba = full(2, 1, 8, Channels::Rgba, vec![255, 0, 0, 0, 0, 0, 255, 255]);
        let out = Scaler::default().scale(&rgba, 1, 1).unwrap();
        assert_eq!(out[0], 0, "{out:?}");
        assert_eq!(out[2], 255, "{out:?}");
    }

    #[test]
    fn scale_should_convert_a_picture_it_need_not_scale_row_by_row() {
        let padded = shaded(3, 2, Channels::Bgr, 2);
        let out = Scaler::default().scale(&padded, 3, 2).unwrap();
        assert_eq!(out.len(), 3 * 2 * 4);
        assert_eq!(&out[..4], &[100, 50, 0, 255]);
        assert_eq!(&out[12..16], &[103, 53, 3, 255]);
    }

    // Stripes two and three pixels apart, slid a pixel a frame, are at least twice as fine
    // as a picture a third or less of their size can hold, so they should show as a gray
    // that barely moves. Shown by every third pixel they flicker between black and white
    // (255); averaged over each three (a box filter), by 85.
    #[test]
    fn scale_should_not_shimmer_as_fine_detail_moves() {
        for shown in [640, 560] {
            for period in [2, 3] {
                let flicker = flicker(period, shown);
                assert!(
                    flicker <= 40,
                    "stripes {period} apart shown {shown} wide flicker by {flicker}"
                );
            }
        }
    }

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
