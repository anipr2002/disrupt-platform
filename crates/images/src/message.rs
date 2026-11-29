//! Pictures as messages carry them.

use std::borrow::Cow;

use disrupt_decode::Value;

use crate::ImageError;

/// A picture as a message carries it, before it is decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picture<'a> {
    /// Pixels as they are, in a named encoding.
    Raw(Raw<'a>),
    /// A JPEG, PNG or WebP file.
    Compressed(Compressed<'a>),
}

/// An uncompressed picture: `sensor_msgs/Image` or `foxglove.RawImage`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Raw<'a> {
    /// Width, in pixels.
    pub width: u32,
    /// Height, in pixels.
    pub height: u32,
    /// How the pixels are laid out: `rgb8`, `mono16`, `bayer_rggb8` and so on.
    pub encoding: &'a str,
    /// Bytes from the start of one row to the start of the next. Zero, which protobuf
    /// writes for a step never set, is taken as rows with no padding.
    pub step: u32,
    /// Whether values wider than a byte are big-endian. `foxglove.RawImage` has no such
    /// field; its values are little-endian.
    pub big_endian: bool,
    /// The pixels.
    pub data: Cow<'a, [u8]>,
}

impl<'a> Raw<'a> {
    /// A little-endian picture whose rows have no padding.
    pub fn packed(encoding: &'a str, width: u32, height: u32, data: &'a [u8]) -> Self {
        Self {
            width,
            height,
            encoding,
            step: 0,
            big_endian: false,
            data: Cow::Borrowed(data),
        }
    }
}

/// A compressed picture: `sensor_msgs/CompressedImage` or `foxglove.CompressedImage`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compressed<'a> {
    /// What the message says the data is: `jpeg`, `png`, ROS's `rgb8; jpeg compressed
    /// bgr8`, and so on. The data's own first bytes are trusted over it.
    pub format: &'a str,
    /// The compressed file.
    pub data: Cow<'a, [u8]>,
}

impl<'a> Picture<'a> {
    /// The picture in a decoded `sensor_msgs/Image`, `sensor_msgs/CompressedImage`,
    /// `foxglove.RawImage` or `foxglove.CompressedImage`, from ROS 1, ROS 2 or any
    /// encoding Foxglove's schemas come in.
    ///
    /// A message with a `format` and no `encoding` is compressed; any other is raw. The
    /// pixels are borrowed from the message, not copied, unless they arrived as an
    /// array of numbers rather than as bytes.
    pub fn from_message(message: &'a Value) -> Result<Self, ImageError> {
        if !matches!(message, Value::Message(_)) {
            return Err(ImageError::NotAPicture("data"));
        }
        let data = bytes(message)?;
        if message.get("encoding").is_none()
            && let Some(format) = message.get("format")
        {
            let Value::String(format) = format else {
                return Err(ImageError::Field {
                    field: "format",
                    expected: "text",
                });
            };
            return Ok(Picture::Compressed(Compressed { format, data }));
        }
        let encoding = match message.get("encoding") {
            Some(Value::String(encoding)) => encoding,
            Some(_) => {
                return Err(ImageError::Field {
                    field: "encoding",
                    expected: "text",
                });
            }
            None => return Err(ImageError::NotAPicture("encoding")),
        };
        Ok(Picture::Raw(Raw {
            width: whole(message, "width")?,
            height: whole(message, "height")?,
            encoding,
            step: match message.get("step") {
                Some(_) => whole(message, "step")?,
                None => 0,
            },
            big_endian: match message.get("is_bigendian") {
                None => false,
                Some(Value::Bool(b)) => *b,
                Some(value) => match value.as_f64() {
                    Some(n) => n != 0.0,
                    None => {
                        return Err(ImageError::Field {
                            field: "is_bigendian",
                            expected: "a number or true or false",
                        });
                    }
                },
            },
            data,
        }))
    }
}

/// `data`, borrowed where it is bytes.
fn bytes(message: &Value) -> Result<Cow<'_, [u8]>, ImageError> {
    const EXPECTED: ImageError = ImageError::Field {
        field: "data",
        expected: "bytes",
    };
    match message.get("data") {
        Some(Value::Bytes(data)) => Ok(Cow::Borrowed(data)),
        // JSON with no schema to say the field is bytes.
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| match item {
                Value::UInt(n) => u8::try_from(*n).ok(),
                Value::Int(n) => u8::try_from(*n).ok(),
                _ => None,
            })
            .collect::<Option<Vec<u8>>>()
            .map(Cow::Owned)
            .ok_or(EXPECTED),
        Some(_) => Err(EXPECTED),
        None => Err(ImageError::NotAPicture("data")),
    }
}

/// A field that holds a whole number from 0 to `u32::MAX`, as any encoding writes one.
fn whole(message: &Value, field: &'static str) -> Result<u32, ImageError> {
    let wrong = ImageError::Field {
        field,
        expected: "a whole number from 0 to 4294967295",
    };
    match message.get(field) {
        Some(Value::UInt(n)) => u32::try_from(*n).map_err(|_| wrong),
        Some(Value::Int(n)) => u32::try_from(*n).map_err(|_| wrong),
        Some(Value::Float(f)) if f.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(f) => {
            Ok(*f as u32)
        }
        Some(_) => Err(wrong),
        None => Err(ImageError::NotAPicture(field)),
    }
}
