//! Raw pictures, checked against their bytes and brought to channels that scale.

use std::borrow::Cow;

use crate::bayer::{self, Depth, Finish, Pattern};
use crate::mono::{Palette, Range};
use crate::yuv::{self, Order};
use crate::{Channels, Full, ImageError, Raw, Request, fitted};

/// The encodings Foxglove's Image panel shows, by every name it accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Encoding {
    Rgb8,
    Rgba8,
    Bgr8,
    Bgra8,
    Mono8,
    Mono16,
    Float,
    Yuv422(Order),
    Nv12,
    Bayer8(Pattern),
    Bayer12(Pattern),
    Rccg12,
}

impl Encoding {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "rgb8" => Encoding::Rgb8,
            "rgba8" => Encoding::Rgba8,
            "bgr8" | "8UC3" => Encoding::Bgr8,
            "bgra8" => Encoding::Bgra8,
            "mono8" | "8UC1" => Encoding::Mono8,
            "mono16" | "16UC1" => Encoding::Mono16,
            "32FC1" => Encoding::Float,
            "uyvy" | "yuv422" => Encoding::Yuv422(Order::Uyvy),
            "yuyv" | "yuv422_yuy2" => Encoding::Yuv422(Order::Yuyv),
            "nv12" => Encoding::Nv12,
            "bayer_rggb8" => Encoding::Bayer8(Pattern::Rggb),
            "bayer_bggr8" => Encoding::Bayer8(Pattern::Bggr),
            "bayer_gbrg8" => Encoding::Bayer8(Pattern::Gbrg),
            "bayer_grbg8" => Encoding::Bayer8(Pattern::Grbg),
            "bayer_rggb12" => Encoding::Bayer12(Pattern::Rggb),
            "bayer_bggr12" => Encoding::Bayer12(Pattern::Bggr),
            "bayer_gbrg12" => Encoding::Bayer12(Pattern::Gbrg),
            "bayer_grbg12" => Encoding::Bayer12(Pattern::Grbg),
            "rccg12" => Encoding::Rccg12,
            _ => return None,
        })
    }

    /// The bytes one row of `width` pixels needs.
    fn row_bytes(self, width: u64) -> u64 {
        match self {
            Encoding::Mono8 | Encoding::Bayer8(_) => width,
            Encoding::Mono16 | Encoding::Bayer12(_) | Encoding::Rccg12 => width * 2,
            Encoding::Rgb8 | Encoding::Bgr8 => width * 3,
            Encoding::Rgba8 | Encoding::Bgra8 | Encoding::Float => width * 4,
            // Whole pairs, so an odd last pixel still has its chroma.
            Encoding::Yuv422(_) => width.div_ceil(2) * 4,
            // The luma row; the chroma row below it needs as many bytes, rounded to pairs.
            Encoding::Nv12 => width.div_ceil(2) * 2,
        }
    }

    /// The bytes a picture needs: every row but the last a whole step, the last only as
    /// long as its pixels. A message may claim more than a 64-bit count holds; that much
    /// is `u64::MAX`, which no data is as long as.
    fn needs(self, width: u64, height: u64, step: u64) -> u64 {
        let row = self.row_bytes(width);
        let rows = match self {
            // The luma plane's rows, then the chroma plane's.
            Encoding::Nv12 => height.saturating_add(height.div_ceil(2)),
            _ => height,
        };
        step.saturating_mul(rows - 1).saturating_add(row)
    }
}

/// The picture in channels that scale, borrowing its bytes where they already are such,
/// and converting into `scratch` where they are not.
pub(crate) fn convert<'a>(
    raw: &'a Raw,
    request: &Request,
    scratch: &'a mut Vec<u8>,
) -> Result<Full<'a>, ImageError> {
    let encoding = Encoding::parse(raw.encoding)
        .ok_or_else(|| ImageError::Unsupported(raw.encoding.into()))?;
    let (width, height) = (raw.width, raw.height);
    if width == 0 || height == 0 {
        return Err(ImageError::Empty { width, height });
    }
    let row = encoding.row_bytes(u64::from(width));
    let step = if raw.step == 0 {
        row
    } else {
        u64::from(raw.step)
    };
    if step < row {
        return Err(ImageError::Step {
            encoding: raw.encoding.into(),
            width,
            step: raw.step,
            needed: row,
        });
    }
    let needed = encoding.needs(u64::from(width), u64::from(height), step);
    if (raw.data.len() as u64) < needed {
        return Err(ImageError::TooShort {
            encoding: raw.encoding.into(),
            width,
            height,
            needed,
            len: raw.data.len(),
        });
    }
    // The data holds every row, so these fit in memory.
    let (w, h, step) = (width as usize, height as usize, step as usize);
    let data: &[u8] = &raw.data;
    let borrowed = |channels| Full {
        width,
        height,
        original: (width, height),
        stride: step,
        channels,
        data: Cow::Borrowed(data),
    };
    Ok(match encoding {
        Encoding::Rgb8 => borrowed(Channels::Rgb),
        Encoding::Rgba8 => borrowed(Channels::Rgba),
        Encoding::Bgr8 => borrowed(Channels::Bgr),
        Encoding::Bgra8 => borrowed(Channels::Bgra),
        Encoding::Mono8 | Encoding::Mono16 | Encoding::Float => {
            let palette = Palette::new(request.colors.mode);
            let default_max = match encoding {
                Encoding::Mono8 => 255.0,
                Encoding::Mono16 => 10_000.0,
                _ => 1.0,
            };
            let range = Range::new(&request.colors, default_max);
            if encoding == Encoding::Mono8
                && palette.is_identity()
                && (0..=255).all(|v| range.index(f64::from(v)) == v as u8)
            {
                borrowed(Channels::Gray)
            } else {
                let channels = if palette.gray {
                    Channels::Gray
                } else {
                    Channels::Rgb
                };
                let lookup = Lookup::new(encoding, raw.big_endian, &range, &palette);
                made(width, height, channels, scratch, |out| {
                    lookup.apply(data, w, h, step, channels, out)
                })
            }
        }
        Encoding::Yuv422(order) => made(width, height, Channels::Rgb, scratch, |out| {
            yuv::from_422(data, w, h, step, order, out)
        }),
        Encoding::Nv12 => made(width, height, Channels::Rgb, scratch, |out| {
            yuv::from_nv12(data, w, h, step, out)
        }),
        Encoding::Bayer8(_) | Encoding::Bayer12(_) | Encoding::Rccg12 => {
            let (pattern, depth, finish) = match encoding {
                Encoding::Bayer8(pattern) => (pattern, Depth::Eight, Finish::Rgb),
                Encoding::Bayer12(pattern) => (
                    pattern,
                    Depth::Twelve {
                        big_endian: raw.big_endian,
                    },
                    Finish::Rgb,
                ),
                _ => (
                    Pattern::Rggb,
                    Depth::Twelve {
                        big_endian: raw.big_endian,
                    },
                    Finish::Correct(request.correction.unwrap_or(bayer::RCCG_DEFAULT)),
                ),
            };
            let (shown_width, shown_height) = fitted(width, height, request.width, request.height);
            // Shown at half its size or less, a mosaic is binned rather than demosaiced.
            let half = |shown: u32, own: u32| u64::from(shown) * 2 <= u64::from(own);
            if half(shown_width, width) && half(shown_height, height) {
                let mut full = made(width / 2, height / 2, Channels::Rgb, scratch, |out| {
                    bayer::bin(data, w, h, step, pattern, depth, &finish, out)
                });
                full.original = (width, height);
                full
            } else {
                made(width, height, Channels::Rgb, scratch, |out| {
                    bayer::demosaic(data, w, h, step, pattern, depth, &finish, out)
                })
            }
        }
    })
}

/// A picture made in `scratch` by `fill`, which writes every one of its bytes, so what a
/// previous picture left there is not cleared first.
fn made<'a>(
    width: u32,
    height: u32,
    channels: Channels,
    scratch: &'a mut Vec<u8>,
    fill: impl FnOnce(&mut [u8]),
) -> Full<'a> {
    let row = width as usize * channels.bytes();
    scratch.resize(row * height as usize, 0);
    fill(scratch);
    Full {
        width,
        height,
        original: (width, height),
        stride: row,
        channels,
        data: Cow::Borrowed(scratch),
    }
}

/// A single-channel picture's values to colours.
enum Lookup {
    /// Each byte's colour.
    Bytes(Box<[[u8; 3]; 256]>),
    /// Each 16-bit value's palette index, and the palette.
    Words {
        index: Box<[u8; 65_536]>,
        palette: Box<[[u8; 3]; 256]>,
        big_endian: bool,
    },
    /// Floats, placed one by one.
    Floats {
        range: Range,
        palette: Box<[[u8; 3]; 256]>,
        big_endian: bool,
    },
}

impl Lookup {
    fn new(encoding: Encoding, big_endian: bool, range: &Range, palette: &Palette) -> Self {
        let colors = Box::new(palette.colors);
        match encoding {
            Encoding::Mono8 => {
                let mut bytes = Box::new([[0u8; 3]; 256]);
                for (v, color) in bytes.iter_mut().enumerate() {
                    *color = palette.colors[usize::from(range.index(v as f64))];
                }
                Lookup::Bytes(bytes)
            }
            // A table of every value costs 65,536 placements, a few per cent of a 1080p
            // picture's, and saves a division per pixel.
            Encoding::Mono16 => {
                let mut index = Box::new([0u8; 65_536]);
                for (v, i) in index.iter_mut().enumerate() {
                    *i = range.index(v as f64);
                }
                Lookup::Words {
                    index,
                    palette: colors,
                    big_endian,
                }
            }
            _ => Lookup::Floats {
                range: *range,
                palette: colors,
                big_endian,
            },
        }
    }

    /// Writes the picture's colours into `out`, packed, in `channels` (gray or RGB).
    fn apply(
        &self,
        data: &[u8],
        width: usize,
        height: usize,
        step: usize,
        channels: Channels,
        out: &mut [u8],
    ) {
        let n = channels.bytes();
        for (y, out_row) in out.chunks_exact_mut(width * n).take(height).enumerate() {
            let src = &data[y * step..];
            match self {
                Lookup::Bytes(colors) => {
                    let values = src[..width].iter();
                    put(n, out_row, values.map(|&v| colors[usize::from(v)]));
                }
                Lookup::Words {
                    index,
                    palette,
                    big_endian,
                } => {
                    let words = src[..width * 2].as_chunks::<2>().0.iter();
                    let color = |v: u16| palette[usize::from(index[usize::from(v)])];
                    if *big_endian {
                        put(n, out_row, words.map(|&w| color(u16::from_be_bytes(w))));
                    } else {
                        put(n, out_row, words.map(|&w| color(u16::from_le_bytes(w))));
                    }
                }
                Lookup::Floats {
                    range,
                    palette,
                    big_endian,
                } => {
                    let floats = src[..width * 4].as_chunks::<4>().0.iter();
                    let color = |v: f32| {
                        if v.is_finite() {
                            palette[usize::from(range.index(f64::from(v)))]
                        } else {
                            [0; 3]
                        }
                    };
                    if *big_endian {
                        put(n, out_row, floats.map(|&b| color(f32::from_be_bytes(b))));
                    } else {
                        put(n, out_row, floats.map(|&b| color(f32::from_le_bytes(b))));
                    }
                }
            }
        }
    }
}

/// Colours written as gray (`n` is 1, the palette being all grays) or as RGB.
#[inline]
fn put(n: usize, out: &mut [u8], colors: impl Iterator<Item = [u8; 3]>) {
    if n == 1 {
        for (px, color) in out.iter_mut().zip(colors) {
            *px = color[0];
        }
    } else {
        for (px, color) in out.as_chunks_mut::<3>().0.iter_mut().zip(colors) {
            *px = color;
        }
    }
}
