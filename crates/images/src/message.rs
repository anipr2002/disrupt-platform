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

#[cfg(test)]
mod foxglove;

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use disrupt_decode::Decoder;

    use super::*;
    use crate::{Request, render};

    const ROS1_IMAGE: &str = "std_msgs/Header header
uint32 height
uint32 width
string encoding
uint8 is_bigendian
uint32 step
uint8[] data
================================================================================
MSG: std_msgs/Header
uint32 seq
time stamp
string frame_id
";

    const ROS2_IMAGE: &str = "std_msgs/Header header
uint32 height
uint32 width
string encoding
uint8 is_bigendian
uint32 step
uint8[] data
================================================================================
MSG: std_msgs/Header
builtin_interfaces/Time stamp
string frame_id
";

    const ROS2_COMPRESSED: &str = "std_msgs/Header header
string format
uint8[] data
================================================================================
MSG: std_msgs/Header
builtin_interfaces/Time stamp
string frame_id
";

    /// Little-endian bytes as ROS 1 packs them.
    #[derive(Default)]
    struct Ros1(Vec<u8>);

    impl Ros1 {
        fn u8(mut self, v: u8) -> Self {
            self.0.push(v);
            self
        }
        fn u32(mut self, v: u32) -> Self {
            self.0.extend_from_slice(&v.to_le_bytes());
            self
        }
        fn bytes(self, v: &[u8]) -> Self {
            let mut s = self.u32(v.len() as u32);
            s.0.extend_from_slice(v);
            s
        }
    }

    /// Little-endian XCDR1 as ROS 2 writes it, each value aligned to its size counted
    /// from after the four-byte header.
    struct Cdr(Vec<u8>);

    impl Cdr {
        fn new() -> Self {
            Self(vec![0, 1, 0, 0])
        }
        fn align(mut self, n: usize) -> Self {
            while !(self.0.len() - 4).is_multiple_of(n) {
                self.0.push(0);
            }
            self
        }
        fn u8(mut self, v: u8) -> Self {
            self.0.push(v);
            self
        }
        fn u32(self, v: u32) -> Self {
            let mut s = self.align(4);
            s.0.extend_from_slice(&v.to_le_bytes());
            s
        }
        fn string(self, v: &str) -> Self {
            let mut s = self.u32(v.len() as u32 + 1);
            s.0.extend_from_slice(v.as_bytes());
            s.0.push(0);
            s
        }
        fn bytes(self, v: &[u8]) -> Self {
            let mut s = self.u32(v.len() as u32);
            s.0.extend_from_slice(v);
            s
        }
    }

    /// A 2 × 1 `bgr8` picture with a pixel of padding at the end of its row: blue, then red.
    const BGR: [u8; 9] = [255, 0, 0, 0, 0, 255, 7, 7, 7];

    fn decoded(encoding: &str, name: &str, schema: &str, data: &[u8]) -> Value {
        Decoder::new(encoding, name, schema_encoding(encoding), schema.as_bytes())
            .unwrap()
            .decode(data)
            .unwrap()
    }

    fn schema_encoding(encoding: &str) -> &'static str {
        if encoding == "ros1" {
            "ros1msg"
        } else {
            "ros2msg"
        }
    }

    fn shown(picture: &Picture) -> Vec<u8> {
        render(picture, &Request::fit(2, 1)).unwrap().pixels
    }

    #[test]
    fn from_message_should_read_a_ros1_image() {
        let data = Ros1::default()
            .u32(1)
            .u32(5)
            .u32(6)
            .bytes(b"camera")
            .u32(1)
            .u32(2)
            .bytes(b"bgr8")
            .u8(0)
            .u32(9)
            .bytes(&BGR);
        let message = decoded("ros1", "sensor_msgs/Image", ROS1_IMAGE, &data.0);

        let picture = Picture::from_message(&message).unwrap();

        assert_eq!(shown(&picture), [0, 0, 255, 255, 255, 0, 0, 255]);
    }

    #[test]
    fn from_message_should_read_a_ros2_image() {
        let data = Cdr::new()
            .u32(5)
            .u32(6)
            .string("camera")
            .u32(1)
            .u32(2)
            .string("bgr8")
            .u8(0)
            .u32(9)
            .bytes(&BGR);
        let message = decoded("cdr", "sensor_msgs/msg/Image", ROS2_IMAGE, &data.0);

        let picture = Picture::from_message(&message).unwrap();

        assert_eq!(shown(&picture), [0, 0, 255, 255, 255, 0, 0, 255]);
    }

    #[test]
    fn from_message_should_borrow_the_pixels_from_the_message() {
        let data = Cdr::new()
            .u32(5)
            .u32(6)
            .string("camera")
            .u32(1)
            .u32(2)
            .string("bgr8")
            .u8(0)
            .u32(9)
            .bytes(&BGR);
        let message = decoded("cdr", "sensor_msgs/msg/Image", ROS2_IMAGE, &data.0);
        let Some(Value::Bytes(pixels)) = message.get("data") else {
            panic!("no data in {message:?}");
        };

        let Picture::Raw(raw) = Picture::from_message(&message).unwrap() else {
            panic!("not raw");
        };

        assert!(matches!(raw.data, Cow::Borrowed(b) if std::ptr::eq(b, pixels.as_slice())));
    }

    #[test]
    fn from_message_should_read_is_bigendian() {
        let data = Cdr::new()
            .u32(5)
            .u32(6)
            .string("depth")
            .u32(1)
            .u32(1)
            .string("16UC1")
            .u8(1)
            .u32(2)
            .bytes(&[0x01, 0x02]);
        let message = decoded("cdr", "sensor_msgs/msg/Image", ROS2_IMAGE, &data.0);

        let Picture::Raw(raw) = Picture::from_message(&message).unwrap() else {
            panic!("not raw");
        };

        assert!(raw.big_endian);
    }

    #[test]
    fn from_message_should_read_a_ros2_compressed_image() {
        let data = Cdr::new()
            .u32(5)
            .u32(6)
            .string("camera")
            .string("rgb8; jpeg compressed bgr8")
            .bytes(&[0xff, 0xd8, 0xff, 0xe0]);
        let message = decoded(
            "cdr",
            "sensor_msgs/msg/CompressedImage",
            ROS2_COMPRESSED,
            &data.0,
        );

        let picture = Picture::from_message(&message).unwrap();

        assert_eq!(
            picture,
            Picture::Compressed(Compressed {
                format: "rgb8; jpeg compressed bgr8",
                data: Cow::Borrowed(&[0xff, 0xd8, 0xff, 0xe0]),
            })
        );
    }

    fn message(fields: Vec<(&str, Value)>) -> Value {
        Value::Message(
            fields
                .into_iter()
                .map(|(name, value)| (Arc::from(name), value))
                .collect(),
        )
    }

    fn foxglove_raw() -> Vec<(&'static str, Value)> {
        vec![
            ("width", Value::UInt(2)),
            ("height", Value::UInt(1)),
            ("encoding", Value::String("bgr8".into())),
            ("step", Value::UInt(9)),
            ("data", Value::Bytes(BGR.to_vec())),
        ]
    }

    #[test]
    fn from_message_should_take_a_message_without_is_bigendian_as_little_endian() {
        let value = message(foxglove_raw());
        let Picture::Raw(raw) = Picture::from_message(&value).unwrap() else {
            panic!("not raw");
        };
        assert!(!raw.big_endian);
    }

    // JSON gives whole numbers as signed or as floats, and bytes with no schema to call
    // them so as an array of numbers.
    #[test]
    fn from_message_should_read_numbers_and_bytes_as_json_writes_them() {
        let mut fields = foxglove_raw();
        fields[0].1 = Value::Int(2);
        fields[1].1 = Value::Float(1.0);
        // Signed and unsigned both, as a JSON reader may give either.
        fields[4].1 = Value::Array(
            BGR.iter()
                .enumerate()
                .map(|(i, &b)| {
                    if i % 2 == 0 {
                        Value::UInt(u64::from(b))
                    } else {
                        Value::Int(i64::from(b))
                    }
                })
                .collect(),
        );
        let value = message(fields);

        let picture = Picture::from_message(&value).unwrap();

        assert_eq!(shown(&picture), [0, 0, 255, 255, 255, 0, 0, 255]);
    }

    #[test]
    fn from_message_should_take_a_missing_step_as_rows_without_padding() {
        let mut fields = foxglove_raw();
        fields.remove(3);
        fields[3].1 = Value::Bytes(BGR[..6].to_vec());
        let value = message(fields);

        let Picture::Raw(raw) = Picture::from_message(&value).unwrap() else {
            panic!("not raw");
        };

        assert_eq!(raw.step, 0);
        assert_eq!(shown(&Picture::Raw(raw)), [0, 0, 255, 255, 255, 0, 0, 255]);
    }

    #[test]
    fn from_message_should_say_which_field_a_picture_lacks() {
        let mut fields = foxglove_raw();
        fields.remove(0);
        assert_eq!(
            Picture::from_message(&message(fields)),
            Err(ImageError::NotAPicture("width"))
        );
        assert_eq!(
            Picture::from_message(&message(vec![("format", Value::String("png".into()))])),
            Err(ImageError::NotAPicture("data"))
        );
        assert_eq!(
            Picture::from_message(&message(vec![("data", Value::Bytes(vec![]))])),
            Err(ImageError::NotAPicture("encoding"))
        );
    }

    #[test]
    fn from_message_should_refuse_a_width_that_is_not_a_whole_number() {
        for width in [
            Value::Int(-1),
            Value::Float(2.5),
            Value::UInt(1 << 40),
            Value::String("2".into()),
        ] {
            let mut fields = foxglove_raw();
            fields[0].1 = width;
            assert!(
                matches!(
                    Picture::from_message(&message(fields)),
                    Err(ImageError::Field { field: "width", .. })
                ),
                "accepted"
            );
        }
    }

    #[test]
    fn from_message_should_refuse_data_that_is_not_bytes() {
        let mut fields = foxglove_raw();
        fields[4].1 = Value::Array(vec![Value::UInt(256)]);
        assert_eq!(
            Picture::from_message(&message(fields)),
            Err(ImageError::Field {
                field: "data",
                expected: "bytes"
            })
        );
    }

    #[test]
    fn from_message_should_refuse_an_encoding_or_format_that_is_not_text() {
        let mut fields = foxglove_raw();
        fields[2].1 = Value::UInt(3);
        assert!(matches!(
            Picture::from_message(&message(fields)),
            Err(ImageError::Field {
                field: "encoding",
                ..
            })
        ));
        let compressed = message(vec![
            ("format", Value::UInt(1)),
            ("data", Value::Bytes(vec![])),
        ]);
        assert!(matches!(
            Picture::from_message(&compressed),
            Err(ImageError::Field {
                field: "format",
                ..
            })
        ));
    }

    #[test]
    fn from_message_should_refuse_a_value_that_is_not_a_message() {
        assert_eq!(
            Picture::from_message(&Value::Bytes(vec![1])),
            Err(ImageError::NotAPicture("data"))
        );
    }
}
