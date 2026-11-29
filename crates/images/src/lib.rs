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
//! | `bayer_rggb8`, `_bggr8`, `_gbrg8`, `_grbg8` and their `12` forms, `rccg12` | Demosaiced bilinearly, as OpenCV does; 12-bit values sit in 16-bit words |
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
//! - AVIF and video (`h264`, `h265`, `vp9`, `av1`) are refused with [`ImageError::Unsupported`].
//!
//! # Scaling
//!
//! Pictures are scaled down with a convolution whose kernel widens with the reduction
//! (`fast_image_resize`, with NEON and AVX2), so that fine detail averages out instead of
//! flickering as it moves. Per-pixel conversions that do not depend on their neighbours
//! (swapping blue and red, gray to RGB) happen after scaling, on the few pixels left.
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
    /// Fitted inside `width × height`, with single-channel pictures in gray.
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
        let (width, height) = fitted(full.width, full.height, request.width, request.height);
        let pixels = self.scaler.scale(&full, width, height)?;
        Ok(Rgba {
            width,
            height,
            full_width: full.width,
            full_height: full.height,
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
/// own bytes where they already are such, or what a conversion made.
#[derive(Debug)]
struct Full<'a> {
    width: u32,
    height: u32,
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
