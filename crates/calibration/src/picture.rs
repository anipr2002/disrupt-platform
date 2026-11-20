//! A camera's picture read into grey, for finding a board's corners in it.

use image::ImageFormat;

use crate::CalibrationError;

/// A grey picture that owns its pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct GrayPicture {
    /// Its width in pixels.
    pub width: usize,
    /// Its height in pixels.
    pub height: usize,
    /// One byte a pixel, row by row.
    pub pixels: Vec<u8>,
}

impl GrayPicture {
    /// The picture to find corners in.
    #[must_use]
    pub fn view(&self) -> crate::Gray<'_> {
        crate::Gray {
            width: self.width,
            height: self.height,
            pixels: &self.pixels,
        }
    }
}

/// `bytes`, a picture encoded as `mime` says, in grey.
///
/// # Errors
///
/// [`CalibrationError::Picture`] for a type other than JPEG or PNG, or bytes that are
/// not one.
pub fn gray(bytes: &[u8], mime: &str) -> Result<GrayPicture, CalibrationError> {
    let format = match mime {
        "image/jpeg" | "image/jpg" => ImageFormat::Jpeg,
        "image/png" => ImageFormat::Png,
        other => {
            return Err(CalibrationError::Picture {
                what: format!(
                    "a picture as {other}, in which corners cannot be found; only JPEG and PNG"
                ),
            });
        }
    };
    let decoded = image::load_from_memory_with_format(bytes, format).map_err(|e| {
        CalibrationError::Picture {
            what: format!("the picture could not be read: {e}"),
        }
    })?;
    let luma = decoded.to_luma8();
    Ok(GrayPicture {
        width: luma.width() as usize,
        height: luma.height() as usize,
        pixels: luma.into_raw(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gray_should_refuse_a_picture_type_it_cannot_read() {
        assert!(matches!(
            gray(b"", "image/vnd.viam.rgba"),
            Err(CalibrationError::Picture { .. })
        ));
    }

    #[test]
    fn gray_should_read_a_png_into_grey() {
        let mut png = Vec::new();
        let picture = image::GrayImage::from_fn(4, 3, |x, y| image::Luma([(x * 10 + y) as u8]));
        picture
            .write_to(&mut std::io::Cursor::new(&mut png), ImageFormat::Png)
            .unwrap();

        let read = gray(&png, "image/png").unwrap();

        assert_eq!((read.width, read.height), (4, 3));
        assert_eq!(read.pixels[5], 11);
    }
}
