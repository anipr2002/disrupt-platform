//! Compressed pictures: JPEG, PNG and WebP, all decoded in pure Rust.

use std::borrow::Cow;
use std::io::Cursor;

use image::{DynamicImage, ImageFormat, ImageReader, Limits};
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

use crate::{Channels, Compressed, Full, ImageError, MAX_PIXELS};

/// What a compressed picture is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Jpeg,
    Png,
    WebP,
}

/// What the data is, by its first bytes, or else by what `format` says.
fn kind(compressed: &Compressed) -> Result<Kind, ImageError> {
    let data = &compressed.data;
    if data.starts_with(&[0xff, 0xd8, 0xff]) {
        return Ok(Kind::Jpeg);
    }
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Ok(Kind::Png);
    }
    if data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        return Ok(Kind::WebP);
    }
    let format = compressed.format.to_ascii_lowercase();
    // ROS names the codec inside a longer format: `rgb8; jpeg compressed bgr8`.
    if format.contains("jpeg") || format.contains("jpg") {
        Ok(Kind::Jpeg)
    } else if format.contains("png") {
        Ok(Kind::Png)
    } else if format.contains("webp") {
        Ok(Kind::WebP)
    } else {
        Err(ImageError::Unsupported(compressed.format.into()))
    }
}

/// The picture decoded, at its full size.
pub(crate) fn decode(compressed: &Compressed) -> Result<Full<'static>, ImageError> {
    match kind(compressed)? {
        Kind::Jpeg => jpeg(&compressed.data),
        Kind::Png => other(&compressed.data, ImageFormat::Png, "PNG"),
        Kind::WebP => other(&compressed.data, ImageFormat::WebP, "WebP"),
    }
}

fn too_large(width: u64, height: u64) -> Result<(), ImageError> {
    if width * height > MAX_PIXELS {
        return Err(ImageError::TooLarge { width, height });
    }
    Ok(())
}

/// JPEG straight to RGB, whatever its colour space (gray, YCbCr, CMYK).
fn jpeg(data: &[u8]) -> Result<Full<'static>, ImageError> {
    let corrupt = |error: zune_jpeg::errors::DecodeErrors| ImageError::Corrupt {
        format: "JPEG",
        reason: error.to_string(),
    };
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(data), options);
    decoder.decode_headers().map_err(corrupt)?;
    let (width, height) = decoder.dimensions().ok_or_else(|| ImageError::Corrupt {
        format: "JPEG",
        reason: "no size in its header".into(),
    })?;
    too_large(width as u64, height as u64)?;
    let pixels = decoder.decode().map_err(corrupt)?;
    Ok(Full {
        width: width as u32,
        height: height as u32,
        original: (width as u32, height as u32),
        stride: width * 3,
        channels: Channels::Rgb,
        data: Cow::Owned(pixels),
    })
}

/// PNG or WebP through `image`, its size checked before its pixels are made.
fn other(
    data: &[u8],
    format: ImageFormat,
    name: &'static str,
) -> Result<Full<'static>, ImageError> {
    let corrupt = |error: image::ImageError| ImageError::Corrupt {
        format: name,
        reason: error.to_string(),
    };
    let reader = || {
        let mut reader = ImageReader::with_format(Cursor::new(data), format);
        let mut limits = Limits::default();
        // What the largest picture the size check lets through takes at 16 bits and four
        // channels, so that only a picture lying about its size reaches this limit.
        limits.max_alloc = Some(MAX_PIXELS * 8 + (1 << 20));
        reader.limits(limits);
        reader
    };
    let (width, height) = reader().into_dimensions().map_err(corrupt)?;
    too_large(u64::from(width), u64::from(height))?;
    let image = reader().decode().map_err(corrupt)?;
    let (width, height) = (image.width(), image.height());
    let (channels, pixels) = match image {
        DynamicImage::ImageLuma8(gray) => (Channels::Gray, gray.into_raw()),
        DynamicImage::ImageRgb8(rgb) => (Channels::Rgb, rgb.into_raw()),
        DynamicImage::ImageRgba8(rgba) => (Channels::Rgba, rgba.into_raw()),
        // Sixteen bits, or gray with alpha: to eight bits, as a browser shows them.
        other if other.color().has_alpha() => (Channels::Rgba, other.into_rgba8().into_raw()),
        other if other.color().has_color() => (Channels::Rgb, other.into_rgb8().into_raw()),
        other => (Channels::Gray, other.into_luma8().into_raw()),
    };
    Ok(Full {
        width,
        height,
        original: (width, height),
        stride: width as usize * channels.bytes(),
        channels,
        data: Cow::Owned(pixels),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compressed<'a>(format: &'a str, data: &'a [u8]) -> Compressed<'a> {
        Compressed {
            format,
            data: Cow::Borrowed(data),
        }
    }

    #[test]
    fn too_large_should_let_through_a_picture_of_exactly_the_most_pixels() {
        assert_eq!(too_large(8192, 8192), Ok(()));
        assert_eq!(too_large(MAX_PIXELS, 1), Ok(()));
    }

    #[test]
    fn too_large_should_refuse_one_pixel_more() {
        assert_eq!(
            too_large(MAX_PIXELS + 1, 1),
            Err(ImageError::TooLarge {
                width: MAX_PIXELS + 1,
                height: 1
            })
        );
    }

    #[test]
    fn kind_should_trust_the_bytes_over_the_format() {
        let png = b"\x89PNG\r\n\x1a\nrest";
        assert_eq!(kind(&compressed("jpeg", png)), Ok(Kind::Png));
    }

    #[test]
    fn kind_should_find_the_codec_in_a_ros_format() {
        let unknown = [0u8; 16];
        assert_eq!(
            kind(&compressed("rgb8; jpeg compressed bgr8", &unknown)),
            Ok(Kind::Jpeg)
        );
        assert_eq!(kind(&compressed("JPG", &unknown)), Ok(Kind::Jpeg));
        assert_eq!(
            kind(&compressed("bgr8; png compressed bgr8", &unknown)),
            Ok(Kind::Png)
        );
        assert_eq!(kind(&compressed("webp", &unknown)), Ok(Kind::WebP));
    }

    #[test]
    fn kind_should_know_webp_by_its_riff_header() {
        let webp = b"RIFF\x10\0\0\0WEBPVP8 ";
        assert_eq!(kind(&compressed("", webp)), Ok(Kind::WebP));
    }

    #[test]
    fn kind_should_refuse_what_it_cannot_decode() {
        for format in ["avif", "h264", ""] {
            assert_eq!(
                kind(&compressed(format, &[0; 16])),
                Err(ImageError::Unsupported(format.into()))
            );
        }
    }
}
