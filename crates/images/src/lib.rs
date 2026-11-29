//! Turns a camera picture into RGBA pixels at the size it is shown.
//!
//! A picture reaches the screen at the size it is drawn, never whole (`docs/plan.md`,
//! rule 1): a 1080p camera shown in a panel 640 pixels wide sends 640 × 360 pixels, and a
//! filmstrip 40 pixels high sends 40-pixel-high frames. [`render`] takes a picture and the
//! box it is shown in, and gives back RGBA pixels fitted inside that box, keeping the
//! picture's shape. It never makes a picture larger than it is: the screen stretches a
//! small picture for nothing, and more pixels than the picture holds tell no one anything.
//!
//! ```
//! use disrupt_images::{Picture, Raw, Request, render};
//!
//! // A red picture 4 × 2, as a blue-green-red camera sends it.
//! let data = [0, 0, 255].repeat(8);
//! let picture = Picture::Raw(Raw::packed("bgr8", 4, 2, &data));
//!
//! // Shown in a square box 2 pixels wide, it keeps its shape.
//! let shown = render(&picture, &Request::fit(2, 2))?;
//!
//! assert_eq!((shown.width, shown.height), (2, 1));
//! assert_eq!(shown.pixels, [255, 0, 0, 255].repeat(2));
//! # Ok::<(), disrupt_images::ImageError>(())
//! ```
//!
//! # What it reads
//!
//! The messages Foxglove's Image panel shows: `sensor_msgs/Image` and
//! `sensor_msgs/CompressedImage` from ROS 1 and ROS 2, and `foxglove.RawImage` and
//! `foxglove.CompressedImage` in any encoding `disrupt-decode` reads. [`Picture::from_message`]
//! takes the decoded message and borrows its pixels; nothing is copied until they are
//! converted.
//!
//! | Encoding | How it is read |
//! |---|---|
//! | `rgb8`, `rgba8`, `bgr8` and `8UC3`, `bgra8` | As they are. Alpha is kept and scaled premultiplied |
//! | `mono8` and `8UC1`, `mono16` and `16UC1`, `32FC1` | Through [`Colors`]: a value range, then a gradient or a colour map, as Foxglove's colour mode settings do |
//! | `uyvy` and `yuv422`, `yuyv` and `yuv422_yuy2`, `nv12` | BT.601 with video range, in OpenCV's integer arithmetic |
//! | `bayer_rggb8`, `_bggr8`, `_gbrg8`, `_grbg8` and their `12` forms, `rccg12` | Demosaiced bilinearly, as OpenCV does; shown at half size or less, each 2 × 2 cell binned to one pixel instead. 12-bit values sit in 16-bit words |
//! | JPEG, PNG, WebP | Recognised by their bytes, whatever `format` says |
//!
//! Every row honours `step`; 16-bit and float pictures honour `is_bigendian`; odd widths
//! and heights work for every encoding. A picture's shape is checked against its bytes
//! before anything is read, and a compressed picture may not claim more than
//! [`MAX_PIXELS`], so no message can make this allocate much more than its own size.
//!
//! What differs from Foxglove, and why:
//!
//! - Bayer pictures are demosaiced (each pixel gets the colours its neighbours saw),
//!   where Foxglove's last open release copied each 2 × 2 block's colours to all four of
//!   its pixels, at half the resolution.
//! - 12-bit Bayer layouts are not written down by Foxglove. Here they are as Video4Linux
//!   lays out `SRGGB12` and its kin, one value to a 16-bit little-endian word (or big-endian
//!   where `is_bigendian` says so), and shown by scaling 4095 to 255.
//! - YUV is BT.601 with video range, as OpenCV and ROS's image viewers show it. Foxglove's
//!   last open release used RViz's full-range coefficients, which wash a camera's blacks
//!   out to gray; Foxglove 2.49 says it has since made these colours "more accurate", and
//!   does not say how.
//! - Turbo is Google's table of 256 colours, as OpenCV and matplotlib carry it. Foxglove's
//!   last open release evaluated Google's polynomial fit of it instead, which differs by 7
//!   levels of 255 on average and by up to 28 at the dark end.
//! - AVIF and video (`h264`, `h265`, `vp9`, `av1`) are refused with [`ImageError::Unsupported`].
//!
//! # Scaling
//!
//! Pictures are scaled down with a Catmull–Rom convolution whose kernel widens with the
//! reduction (`fast_image_resize`, with NEON and AVX2), so that detail finer than the shown
//! picture can hold averages out instead of flickering as it moves. Conversions that do
//! not depend on a pixel's neighbours (swapping blue and red, gray to RGB) happen after
//! scaling, on the few pixels left; the rest happen at full size, so a colour map colours
//! values and a demosaic sees its true neighbours. The one exception is a Bayer picture
//! shown at half its size or less, whose 2 × 2 cells are averaged into pixels first.
//!
//! A 1920 × 1080 picture shown at 640 × 360 takes about 4 ms in `rgb8` and 11 ms as a
//! JPEG on one core of an M1 Pro (`examples/images_bench.rs`): a camera at 30 Hz leaves
//! the core free two thirds of the time or more.
//!
//! The crate does no I/O and runs no async.

mod bayer;
mod compressed;
mod message;
mod mono;
mod raw;
#[cfg(test)]
mod reference;
mod scale;
mod yuv;

use std::borrow::Cow;

pub use message::{Compressed, Picture, Raw};
pub use mono::{ColorMap, ColorMode, Colors};
pub use scale::fitted;

use scale::Scaler;

/// The most pixels a compressed picture may say it has: 8192 × 8192. Its header could
/// otherwise claim gigabytes in a few bytes.
pub const MAX_PIXELS: u64 = 8192 * 8192;

/// Why a picture could not be shown.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum ImageError {
    /// The message lacks a field every picture has.
    #[error("the message is not a picture: it has no `{0}`")]
    NotAPicture(&'static str),
    /// A field holds something other than what it should.
    #[error("`{field}` should be {expected}")]
    Field {
        /// The field.
        field: &'static str,
        /// What it should hold.
        expected: &'static str,
    },
    /// An encoding or format that cannot be shown.
    #[error("pictures in `{0}` cannot be shown")]
    Unsupported(String),
    /// A row is shorter than the width says it must be.
    #[error(
        "a {width} pixels wide `{encoding}` picture needs rows of {needed} bytes, but its step is {step}"
    )]
    Step {
        /// The encoding.
        encoding: String,
        /// The width, in pixels.
        width: u32,
        /// The step the message gave.
        step: u32,
        /// The step it needs at least.
        needed: u64,
    },
    /// The data ends before the picture does.
    #[error("a {width} × {height} `{encoding}` picture needs {needed} bytes, but has {len}")]
    TooShort {
        /// The encoding.
        encoding: String,
        /// The width, in pixels.
        width: u32,
        /// The height, in pixels.
        height: u32,
        /// The bytes it needs.
        needed: u64,
        /// The bytes it has.
        len: usize,
    },
    /// A picture with no pixels.
    #[error("the picture is {width} × {height}, which has no pixels")]
    Empty {
        /// The width, in pixels.
        width: u32,
        /// The height, in pixels.
        height: u32,
    },
    /// A compressed picture that says it is larger than [`MAX_PIXELS`].
    #[error("the picture says it is {width} × {height}, more than this shows")]
    TooLarge {
        /// The width, in pixels.
        width: u64,
        /// The height, in pixels.
        height: u64,
    },
    /// A box with no room in it.
    #[error("a picture cannot be shown in a box of {width} × {height}")]
    NoRoom {
        /// The box's width.
        width: u32,
        /// The box's height.
        height: u32,
    },
    /// A compressed picture its decoder could not read.
    #[error("the {format} picture cannot be read: {reason}")]
    Corrupt {
        /// `JPEG`, `PNG` or `WebP`.
        format: &'static str,
        /// What its decoder said.
        reason: String,
    },
}

/// Pixels to draw: rows of red, green, blue and alpha, 8 bits each, with no padding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rgba {
    /// Width, in pixels.
    pub width: u32,
    /// Height, in pixels.
    pub height: u32,
    /// The picture's own width, before it was scaled: what a pixel's coordinates count in.
    pub full_width: u32,
    /// The picture's own height, before it was scaled.
    pub full_height: u32,
    /// `width × height × 4` bytes.
    pub pixels: Vec<u8>,
}

/// How a picture is to be shown.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    /// The widest it may be shown, in pixels.
    pub width: u32,
    /// The tallest it may be shown, in pixels.
    pub height: u32,
    /// How the values of a picture with one channel become colours.
    pub colors: Colors,
    /// For `rccg12`: the matrix, row by row, that maps a pixel's red, clear and green to
    /// the red, green and blue shown. `None` shows red, green and clear as red, green and
    /// blue, as Foxglove does with no matrix.
    pub correction: Option<[[f32; 3]; 3]>,
}

impl Request {
    /// Fitted inside `width × height`, with single-channel pictures in gray. A side that
    /// should not limit the picture can be `u32::MAX`: a filmstrip's frames are
    /// `fit(u32::MAX, strip_height)`.
    pub fn fit(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            colors: Colors::default(),
            correction: None,
        }
    }
}

/// Shows pictures one after another, keeping its working memory between them.
///
/// A camera's pictures are all the same size, so the full-size buffers a conversion needs
/// are made once rather than once a frame.
#[derive(Debug, Default)]
pub struct Renderer {
    scaler: Scaler,
    full: Vec<u8>,
}

impl Renderer {
    /// A renderer with no memory taken yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// The picture as RGBA, fitted inside the box `request` gives.
    pub fn render(&mut self, picture: &Picture, request: &Request) -> Result<Rgba, ImageError> {
        if request.width == 0 || request.height == 0 {
            return Err(ImageError::NoRoom {
                width: request.width,
                height: request.height,
            });
        }
        let full = match picture {
            Picture::Raw(raw) => raw::convert(raw, request, &mut self.full)?,
            Picture::Compressed(compressed) => compressed::decode(compressed)?,
        };
        let (full_width, full_height) = full.original;
        let (width, height) = fitted(full_width, full_height, request.width, request.height);
        let pixels = self.scaler.scale(&full, width, height)?;
        Ok(Rgba {
            width,
            height,
            full_width,
            full_height,
            pixels,
        })
    }
}

/// The picture as RGBA, fitted inside the box `request` gives. [`Renderer`] does the same
/// for a stream of pictures, without taking memory afresh for each.
pub fn render(picture: &Picture, request: &Request) -> Result<Rgba, ImageError> {
    Renderer::new().render(picture, request)
}

/// The channels of a picture held at its full size, before scaling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Channels {
    Gray,
    Rgb,
    Bgr,
    Rgba,
    Bgra,
}

impl Channels {
    fn bytes(self) -> usize {
        match self {
            Channels::Gray => 1,
            Channels::Rgb | Channels::Bgr => 3,
            Channels::Rgba | Channels::Bgra => 4,
        }
    }
}

/// A picture at its full size, in channels that scale without conversion: the message's
/// own bytes where they already are such, or what a conversion made. A Bayer picture
/// shown at half its size or less is binned to half its size first.
#[derive(Debug)]
struct Full<'a> {
    width: u32,
    height: u32,
    /// The size of the picture the message carries, which binning halves `width` and
    /// `height` from.
    original: (u32, u32),
    /// Bytes from the start of one row to the start of the next.
    stride: usize,
    channels: Channels,
    data: Cow<'a, [u8]>,
}

impl Full<'_> {
    /// One row's pixels, without its padding.
    fn row(&self, y: usize) -> &[u8] {
        let start = y * self.stride;
        &self.data[start..start + self.width as usize * self.channels.bytes()]
    }
}

#[cfg(test)]
mod tests {
    use image::ImageEncoder as _;

    use super::*;

    fn raw<'a>(encoding: &'a str, width: u32, height: u32, data: &'a [u8]) -> Picture<'a> {
        Picture::Raw(Raw::packed(encoding, width, height, data))
    }

    fn compressed(format: &str, data: &[u8]) -> Result<Rgba, ImageError> {
        let picture = Picture::Compressed(Compressed {
            format,
            data: Cow::Borrowed(data),
        });
        render(&picture, &Request::fit(64, 64))
    }

    /// A JPEG of `width × height` gray pixels.
    fn jpeg(width: u16, height: u16) -> Vec<u8> {
        let mut out = Vec::new();
        let pixels = vec![128; usize::from(width) * usize::from(height) * 3];
        jpeg_encoder::Encoder::new(&mut out, 90)
            .encode(&pixels, width, height, jpeg_encoder::ColorType::Rgb)
            .unwrap();
        out
    }

    fn png(pixels: &[u8], width: u32, height: u32, color: image::ExtendedColorType) -> Vec<u8> {
        let mut out = Vec::new();
        image::codecs::png::PngEncoder::new(&mut out)
            .write_image(pixels, width, height, color)
            .unwrap();
        out
    }

    /// CRC-32 as PNG checks its chunks with.
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = !0u32;
        for &b in bytes {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    #[test]
    fn render_should_refuse_an_encoding_it_does_not_know() {
        assert_eq!(
            render(&raw("bayer_rggb16", 2, 2, &[0; 8]), &Request::fit(2, 2)),
            Err(ImageError::Unsupported("bayer_rggb16".into()))
        );
    }

    #[test]
    fn render_should_refuse_a_picture_with_no_pixels() {
        assert_eq!(
            render(&raw("rgb8", 0, 4, &[]), &Request::fit(2, 2)),
            Err(ImageError::Empty {
                width: 0,
                height: 4
            })
        );
    }

    #[test]
    fn render_should_refuse_a_step_shorter_than_a_row() {
        let picture = Picture::Raw(Raw {
            step: 5,
            ..Raw::packed("rgb8", 2, 1, &[0; 6])
        });
        assert_eq!(
            render(&picture, &Request::fit(2, 1)),
            Err(ImageError::Step {
                encoding: "rgb8".into(),
                width: 2,
                step: 5,
                needed: 6
            })
        );
    }

    // An odd width's last pixel in 4:2:2 still needs its whole pair.
    #[test]
    fn render_should_refuse_a_yuv_row_without_its_last_pair() {
        let picture = Picture::Raw(Raw {
            step: 10,
            ..Raw::packed("uyvy", 5, 1, &[0; 12])
        });
        assert!(matches!(
            render(&picture, &Request::fit(5, 1)),
            Err(ImageError::Step { needed: 12, .. })
        ));
    }

    #[test]
    fn render_should_refuse_data_shorter_than_the_picture() {
        assert_eq!(
            render(&raw("mono16", 3, 2, &[0; 11]), &Request::fit(3, 2)),
            Err(ImageError::TooShort {
                encoding: "mono16".into(),
                width: 3,
                height: 2,
                needed: 12,
                len: 11
            })
        );
    }

    // Luma 4 × 2, then one row of chroma pairs, each row 6 bytes apart: the last row needs
    // only its pixels.
    #[test]
    fn render_should_count_both_planes_of_nv12() {
        let picture = |len| {
            Picture::Raw(Raw {
                step: 6,
                ..Raw::packed("nv12", 4, 2, &[128; 18][..len])
            })
        };
        assert!(render(&picture(16), &Request::fit(4, 2)).is_ok());
        assert!(matches!(
            render(&picture(15), &Request::fit(4, 2)),
            Err(ImageError::TooShort { needed: 16, .. })
        ));
    }

    // Both planes of a picture that claims the largest step and height there are would
    // need more bytes than a 64-bit count holds.
    #[test]
    fn render_should_refuse_a_picture_too_large_to_count() {
        let picture = Picture::Raw(Raw {
            step: u32::MAX,
            ..Raw::packed("nv12", 2, u32::MAX, &[0; 64])
        });
        assert!(matches!(
            render(&picture, &Request::fit(2, 2)),
            Err(ImageError::TooShort {
                needed: u64::MAX,
                ..
            })
        ));
    }

    #[test]
    fn render_should_refuse_a_box_with_no_room() {
        assert_eq!(
            render(&raw("mono8", 1, 1, &[0]), &Request::fit(0, 10)),
            Err(ImageError::NoRoom {
                width: 0,
                height: 10
            })
        );
    }

    #[test]
    fn render_should_refuse_avif_and_video() {
        for format in ["avif", "h264", "h265", "vp9", "av1"] {
            assert_eq!(
                compressed(format, &[0; 32]),
                Err(ImageError::Unsupported(format.into()))
            );
        }
    }

    // Its header says 9000 × 9000; the pixels behind it are one gray block.
    #[test]
    fn render_should_refuse_a_jpeg_that_claims_too_many_pixels() {
        let mut data = jpeg(8, 8);
        let sof = data.windows(2).position(|w| w == [0xff, 0xc0]).unwrap();
        data[sof + 5..sof + 9].copy_from_slice(&[0x23, 0x28, 0x23, 0x28]);
        assert_eq!(
            compressed("jpeg", &data),
            Err(ImageError::TooLarge {
                width: 9000,
                height: 9000
            })
        );
    }

    #[test]
    fn render_should_refuse_a_png_that_claims_too_many_pixels() {
        let mut data = png(&[0; 3], 1, 1, image::ExtendedColorType::Rgb8);
        // The IHDR chunk: its type at 12, its width and height at 16, its CRC at 29.
        data[16..24].copy_from_slice(&[0, 0, 0x23, 0x28, 0, 0, 0x23, 0x28]);
        let crc = crc32(&data[12..29]);
        data[29..33].copy_from_slice(&crc.to_be_bytes());
        assert_eq!(
            compressed("png", &data),
            Err(ImageError::TooLarge {
                width: 9000,
                height: 9000
            })
        );
    }

    #[test]
    fn render_should_say_a_jpeg_cannot_be_read() {
        let mut data = jpeg(16, 16);
        data.truncate(20);
        assert!(matches!(
            compressed("jpeg", &data),
            Err(ImageError::Corrupt { format: "JPEG", .. })
        ));
    }

    #[test]
    fn render_should_say_a_png_cannot_be_read() {
        let mut data = png(&[0; 12], 2, 2, image::ExtendedColorType::Rgb8);
        data.truncate(40);
        assert!(matches!(
            compressed("png", &data),
            Err(ImageError::Corrupt { format: "PNG", .. })
        ));
    }

    // Sixteen bits to eight, rounded, as a browser shows them.
    #[test]
    fn render_should_bring_sixteen_bit_png_to_eight_bits() {
        let rgb16: Vec<u8> = [0xffffu16, 0x8080, 0x0101]
            .iter()
            .flat_map(|v| v.to_be_bytes())
            .collect();
        let shown = compressed("png", &png(&rgb16, 1, 1, image::ExtendedColorType::Rgb16));
        assert_eq!(shown.unwrap().pixels, [255, 128, 1, 255]);
    }

    #[test]
    fn render_should_keep_the_alpha_of_gray_png() {
        let gray_alpha = png(&[200, 100], 1, 1, image::ExtendedColorType::La8);
        assert_eq!(
            compressed("png", &gray_alpha).unwrap().pixels,
            [200, 200, 200, 100]
        );
    }

    // The range mono8 shows as it is, given to a 16-bit picture: its values still clamp.
    #[test]
    fn render_should_place_16_bit_values_on_a_range_of_255() {
        let request = Request {
            colors: Colors {
                min: Some(0.0),
                max: Some(255.0),
                ..Colors::default()
            },
            ..Request::fit(2, 1)
        };
        let data: Vec<u8> = [100u16, 300].iter().flat_map(|v| v.to_le_bytes()).collect();
        let shown = render(&raw("16UC1", 2, 1, &data), &request).unwrap();
        assert_eq!(shown.pixels, [100, 100, 100, 255, 255, 255, 255, 255]);
    }

    #[test]
    fn render_should_colour_mono8_through_a_colour_map() {
        let request = Request {
            colors: Colors {
                mode: ColorMode::Map(ColorMap::Turbo),
                min: None,
                max: None,
            },
            ..Request::fit(2, 1)
        };
        let shown = render(&raw("mono8", 2, 1, &[0, 255]), &request).unwrap();
        assert_eq!(shown.pixels, [48, 18, 59, 255, 122, 4, 3, 255]);
    }

    // Red, clear and green all 4095 on a flat scene, with clear sent to blue at half.
    #[test]
    fn render_should_show_rccg12_through_the_matrix_it_is_given() {
        let data: Vec<u8> = (0..9).flat_map(|_| 4095u16.to_le_bytes()).collect();
        let request = Request {
            correction: Some([[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.5, 0.0]]),
            ..Request::fit(3, 3)
        };
        let shown = render(&raw("rccg12", 3, 3, &data), &request).unwrap();
        assert_eq!(&shown.pixels[16..20], &[255, 255, 128, 255]);
    }

    /// A smooth scene in RGB, and the RGGB mosaic a Bayer camera would make of it.
    fn scene(width: usize, height: usize) -> (Vec<u8>, Vec<u8>) {
        let mut rgb = Vec::new();
        let mut mosaic = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let px = [
                    (x * 255 / width) as u8,
                    (y * 255 / height) as u8,
                    ((x + y) * 128 / (width + height)) as u8 + 60,
                ];
                rgb.extend_from_slice(&px);
                mosaic.push(match (y % 2, x % 2) {
                    (0, 0) => px[0],
                    (1, 1) => px[2],
                    _ => px[1],
                });
            }
        }
        (rgb, mosaic)
    }

    // Shown at a third of its size, a mosaic of a smooth scene looks like the scene.
    #[test]
    fn render_should_show_a_small_bayer_picture_as_the_scene_it_saw() {
        let (rgb, mosaic) = scene(240, 120);
        let request = Request::fit(80, 80);
        let seen = render(&raw("bayer_rggb8", 240, 120, &mosaic), &request).unwrap();
        let scene = render(&raw("rgb8", 240, 120, &rgb), &request).unwrap();
        assert_eq!((seen.width, seen.height), (80, 40));
        let worst = seen
            .pixels
            .iter()
            .zip(&scene.pixels)
            .map(|(a, b)| a.abs_diff(*b))
            .max();
        assert!(worst <= Some(3), "{worst:?}");
    }

    // At exactly half its size each pixel shown is one cell of the mosaic, unscaled.
    #[test]
    fn render_should_bin_a_bayer_picture_shown_at_half_its_size() {
        let data = [10, 20, 30, 40, 50, 61, 70, 80];
        let shown = render(&raw("bayer_grbg8", 4, 2, &data), &Request::fit(2, 1)).unwrap();
        assert_eq!(shown.pixels, [20, 36, 50, 255, 40, 55, 70, 255]);
        assert_eq!((shown.full_width, shown.full_height), (4, 2));
    }

    // Shown above half its size, a lone red pixel is demosaiced in its own place; at half,
    // it is its cell's red.
    #[test]
    fn render_should_demosaic_a_bayer_picture_shown_above_half_its_size() {
        let mut data = vec![0u8; 8 * 6];
        data[2 * 8 + 2] = 255;
        let shown = render(&raw("bayer_rggb8", 8, 6, &data), &Request::fit(8, 6)).unwrap();
        assert_eq!(
            &shown.pixels[(2 * 8 + 2) * 4..(2 * 8 + 2) * 4 + 4],
            &[255, 0, 0, 255]
        );
        let binned = render(&raw("bayer_rggb8", 8, 6, &data), &Request::fit(4, 3)).unwrap();
        assert_eq!(
            &binned.pixels[(8 / 2 + 1) * 4..(8 / 2 + 1) * 4 + 4],
            &[255, 0, 0, 255]
        );
    }

    // 4 × 3 in a 2 × 2 box is shown 2 × 2: half as wide but more than half as tall, so it
    // is demosaiced, and its third row, which binning would leave out, is seen.
    #[test]
    fn render_should_bin_only_a_picture_shown_at_half_its_size_both_ways() {
        let mut data = vec![0u8; 4 * 3];
        data[8..].fill(255);
        let shown = render(&raw("bayer_rggb8", 4, 3, &data), &Request::fit(2, 2)).unwrap();
        assert_eq!((shown.width, shown.height), (2, 2));
        assert!(shown.pixels[8..].iter().any(|&b| b > 0 && b < 255));
    }

    #[test]
    fn renderer_should_show_a_smaller_picture_after_a_larger_one_as_if_fresh() {
        let large: Vec<u8> = (0..64 * 48 * 2).map(|i| (i * 7 % 251) as u8).collect();
        let small: Vec<u8> = (0..10 * 6 * 2).map(|i| (i * 3 % 241) as u8).collect();
        let request = Request::fit(16, 16);
        let mut renderer = Renderer::new();
        renderer
            .render(&raw("yuyv", 64, 48, &large), &request)
            .unwrap();

        let again = renderer.render(&raw("yuyv", 10, 6, &small), &request);

        assert_eq!(again, render(&raw("yuyv", 10, 6, &small), &request));
    }

    #[test]
    fn render_should_say_how_large_the_picture_itself_is() {
        let shown = render(&raw("mono8", 40, 20, &[9; 800]), &Request::fit(10, 10)).unwrap();
        assert_eq!(
            (
                shown.width,
                shown.height,
                shown.full_width,
                shown.full_height
            ),
            (10, 5, 40, 20)
        );
    }
}
