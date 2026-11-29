//! Just enough CBOR to read what rosbridge sends for a `cbor-raw` subscription: a map of
//! text keys whose values are text, whole numbers, byte strings and maps of the same.
//!
//! rosbridge writes it with Python's `cbor2` (ROS 2) or its own bundled encoder (ROS 1),
//! both of which give every item its length up front. Byte and text strings split into
//! pieces are refused rather than copied together, since neither encoder writes them and a
//! message's bytes are meant to stay a slice of the frame they arrived in. Maps and arrays
//! of unknown length are read, so that a value this client skips cannot trip it up.

use bytes::Bytes;
use ciborium_ll::{Decoder, Header};

/// How deeply items may nest before the reader gives up, so a hostile frame cannot exhaust
/// the stack. rosbridge's messages nest two deep.
const MOST_NESTING: usize = 32;

/// Why CBOR could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CborError {
    /// The frame ended inside an item, or an item's header was not CBOR.
    #[error("the CBOR is cut short or malformed at byte {0}")]
    Malformed(usize),
    /// An item was not the kind expected there.
    #[error("CBOR at byte {at} is {found}, where {wanted} was expected")]
    Unexpected {
        /// Where the item starts.
        at: usize,
        /// What was expected.
        wanted: &'static str,
        /// What was there.
        found: &'static str,
    },
    /// Items nested more deeply than any rosbridge message.
    #[error("CBOR at byte {0} nests more than {MOST_NESTING} deep")]
    TooDeep(usize),
    /// Text that was not UTF-8.
    #[error("CBOR text at byte {0} is not UTF-8")]
    NotUtf8(usize),
    /// A byte or text string sent in pieces.
    #[error("CBOR at byte {0} sends a string in pieces, which rosbridge never does")]
    Segmented(usize),
}

/// Reads items one after another from a frame, handing out byte strings as slices of it.
pub(crate) struct Reader<'a> {
    frame: &'a Bytes,
    at: usize,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(frame: &'a Bytes) -> Self {
        Self { frame, at: 0 }
    }

    /// Where the next item starts.
    #[cfg(test)]
    pub(crate) fn position(&self) -> usize {
        self.at
    }

    fn header(&mut self) -> Result<Header, CborError> {
        let rest = self.frame.get(self.at..).unwrap_or_default();
        let mut decoder = Decoder::from(rest);
        let header = decoder.pull().map_err(|_| CborError::Malformed(self.at))?;
        self.at += decoder.offset();
        Ok(header)
    }

    /// The `len` bytes that follow, as a range of the frame.
    fn body(&mut self, start: usize, len: usize) -> Result<std::ops::Range<usize>, CborError> {
        let end = self
            .at
            .checked_add(len)
            .filter(|end| *end <= self.frame.len())
            .ok_or(CborError::Malformed(start))?;
        let range = self.at..end;
        self.at = end;
        Ok(range)
    }

    /// The number of pairs in a map that follows, or `None` for a map ended by a break.
    pub(crate) fn map(&mut self) -> Result<Option<usize>, CborError> {
        let at = self.at;
        match self.header()? {
            Header::Map(len) => Ok(len),
            other => Err(unexpected(at, "a map", other)),
        }
    }

    /// Whether a map of unknown length ends here, taking the break if it does.
    pub(crate) fn at_break(&mut self) -> Result<bool, CborError> {
        let at = self.at;
        if self.header()? == Header::Break {
            Ok(true)
        } else {
            self.at = at;
            Ok(false)
        }
    }

    /// Text that follows.
    pub(crate) fn text(&mut self) -> Result<&'a str, CborError> {
        let at = self.at;
        match self.header()? {
            Header::Text(Some(len)) => {
                let range = self.body(at, len)?;
                let frame: &'a Bytes = self.frame;
                std::str::from_utf8(&frame[range]).map_err(|_| CborError::NotUtf8(at))
            }
            Header::Text(None) => Err(CborError::Segmented(at)),
            other => Err(unexpected(at, "text", other)),
        }
    }

    /// A byte string that follows, sharing the frame's memory.
    pub(crate) fn bytes(&mut self) -> Result<Bytes, CborError> {
        let at = self.at;
        match self.header()? {
            Header::Bytes(Some(len)) => {
                let range = self.body(at, len)?;
                Ok(self.frame.slice(range))
            }
            Header::Bytes(None) => Err(CborError::Segmented(at)),
            other => Err(unexpected(at, "bytes", other)),
        }
    }

    /// A whole number that is not negative.
    pub(crate) fn unsigned(&mut self) -> Result<u64, CborError> {
        let at = self.at;
        match self.header()? {
            Header::Positive(value) => Ok(value),
            other => Err(unexpected(at, "a whole number", other)),
        }
    }

    /// Steps over the next item, whatever it is.
    pub(crate) fn skip(&mut self) -> Result<(), CborError> {
        self.skip_nested(0)
    }

    fn skip_nested(&mut self, depth: usize) -> Result<(), CborError> {
        let at = self.at;
        if depth > MOST_NESTING {
            return Err(CborError::TooDeep(at));
        }
        match self.header()? {
            Header::Bytes(Some(len)) | Header::Text(Some(len)) => {
                self.body(at, len)?;
            }
            Header::Bytes(None) | Header::Text(None) => return Err(CborError::Segmented(at)),
            Header::Array(Some(len)) => {
                for _ in 0..len {
                    self.skip_nested(depth + 1)?;
                }
            }
            Header::Map(Some(len)) => {
                for _ in 0..len {
                    self.skip_nested(depth + 1)?;
                    self.skip_nested(depth + 1)?;
                }
            }
            Header::Array(None) | Header::Map(None) => {
                while !self.at_break()? {
                    self.skip_nested(depth + 1)?;
                }
            }
            Header::Tag(_) => self.skip_nested(depth + 1)?,
            Header::Break => return Err(unexpected(at, "an item", Header::Break)),
            Header::Positive(_) | Header::Negative(_) | Header::Float(_) | Header::Simple(_) => {}
        }
        Ok(())
    }
}

fn unexpected(at: usize, wanted: &'static str, found: Header) -> CborError {
    let found = match found {
        Header::Positive(_) => "a whole number",
        Header::Negative(_) => "a negative number",
        Header::Float(_) => "a floating-point number",
        Header::Simple(_) => "a simple value",
        Header::Tag(_) => "a tag",
        Header::Break => "a break",
        Header::Bytes(_) => "bytes",
        Header::Text(_) => "text",
        Header::Array(_) => "an array",
        Header::Map(_) => "a map",
    };
    CborError::Unexpected { at, wanted, found }
}

#[cfg(test)]
pub(crate) mod tests {
    use ciborium_ll::Encoder;

    use super::*;

    /// Writes CBOR for the tests, as rosbridge would.
    #[derive(Default)]
    pub(crate) struct Writer(pub(crate) Vec<u8>);

    impl Writer {
        pub(crate) fn header(mut self, header: Header) -> Self {
            Encoder::from(&mut self.0).push(header).expect("writes");
            self
        }
        pub(crate) fn map(self, len: usize) -> Self {
            self.header(Header::Map(Some(len)))
        }
        pub(crate) fn text(mut self, text: &str) -> Self {
            Encoder::from(&mut self.0).text(text, None).expect("writes");
            self
        }
        pub(crate) fn bytes(mut self, bytes: &[u8]) -> Self {
            Encoder::from(&mut self.0)
                .bytes(bytes, None)
                .expect("writes");
            self
        }
        pub(crate) fn unsigned(self, value: u64) -> Self {
            self.header(Header::Positive(value))
        }
        pub(crate) fn raw(mut self, bytes: &[u8]) -> Self {
            self.0.extend_from_slice(bytes);
            self
        }
        pub(crate) fn frame(self) -> Bytes {
            Bytes::from(self.0)
        }
    }

    #[test]
    fn bytes_should_be_a_slice_of_the_frame() {
        let frame = Writer::default().bytes(b"ros bytes").frame();

        let bytes = Reader::new(&frame).bytes().expect("reads");

        assert_eq!(&bytes[..], b"ros bytes");
        assert_eq!(bytes.as_ptr(), frame[frame.len() - 9..].as_ptr());
    }

    #[test]
    fn bytes_should_be_refused_when_the_frame_ends_inside_them() {
        let mut frame = Writer::default().bytes(b"ros bytes").0;
        frame.truncate(5);

        let error = Reader::new(&Bytes::from(frame)).bytes();

        assert_eq!(error, Err(CborError::Malformed(0)));
    }

    #[test]
    fn bytes_sent_in_pieces_should_be_refused() {
        // 0x5f opens a byte string of unknown length, sent as pieces.
        let frame = Writer::default().raw(&[0x5f, 0x41, 1, 0xff]).frame();

        assert_eq!(Reader::new(&frame).bytes(), Err(CborError::Segmented(0)));
    }

    #[test]
    fn text_should_be_refused_when_not_utf8() {
        let frame = Writer::default().raw(&[0x62, 0xff, 0xfe]).frame();

        assert_eq!(Reader::new(&frame).text(), Err(CborError::NotUtf8(0)));
    }

    #[test]
    fn text_sent_in_pieces_should_be_refused() {
        let frame = Writer::default().raw(&[0x7f, 0x61, b'a', 0xff]).frame();

        assert_eq!(Reader::new(&frame).text(), Err(CborError::Segmented(0)));
    }

    #[test]
    fn a_header_that_is_not_cbor_should_be_refused() {
        // Additional information 28 to 30 is reserved.
        let frame = Writer::default().raw(&[0x1c]).frame();

        assert_eq!(Reader::new(&frame).unsigned(), Err(CborError::Malformed(0)));
    }

    #[test]
    fn an_item_of_the_wrong_kind_should_say_what_it_was() {
        let frame = Writer::default().text("secs").frame();

        assert_eq!(
            Reader::new(&frame).unsigned(),
            Err(CborError::Unexpected {
                at: 0,
                wanted: "a whole number",
                found: "text"
            })
        );
    }

    #[test]
    fn skip_should_step_over_nested_items_of_every_kind() {
        let frame = Writer::default()
            .map(2)
            .text("a")
            .header(Header::Array(None))
            .header(Header::Negative(3))
            .header(Header::Float(1.5))
            .header(Header::Simple(21))
            .header(Header::Tag(2))
            .bytes(b"xy")
            .header(Header::Break)
            .text("b")
            .header(Header::Map(None))
            .text("c")
            .unsigned(1)
            .header(Header::Break)
            .text("after")
            .frame();
        let mut reader = Reader::new(&frame);

        reader.skip().expect("skips");

        assert_eq!(reader.text(), Ok("after"));
    }

    #[test]
    fn skip_should_refuse_a_break_with_nothing_open() {
        let frame = Writer::default().header(Header::Break).frame();

        assert!(matches!(
            Reader::new(&frame).skip(),
            Err(CborError::Unexpected {
                found: "a break",
                ..
            })
        ));
    }

    #[test]
    fn skip_should_refuse_strings_sent_in_pieces() {
        let frame = Writer::default().raw(&[0x5f, 0x41, 1, 0xff]).frame();

        assert_eq!(Reader::new(&frame).skip(), Err(CborError::Segmented(0)));
    }

    /// Every way one item holds another.
    const HOLDERS: [&str; 6] = [
        "array",
        "map key",
        "map value",
        "array of unknown length",
        "map of unknown length",
        "tag",
    ];

    /// Items held one inside another `levels` deep, with a number at the bottom.
    fn nested(holder: &str, levels: usize) -> Vec<u8> {
        if levels == 0 {
            return Writer::default().unsigned(0).0;
        }
        let inner = nested(holder, levels - 1);
        let writer = Writer::default();
        match holder {
            "array" => writer.header(Header::Array(Some(1))).raw(&inner),
            "map key" => writer.map(1).raw(&inner).unsigned(0),
            "map value" => writer.map(1).text("k").raw(&inner),
            "array of unknown length" => writer
                .header(Header::Array(None))
                .raw(&inner)
                .header(Header::Break),
            "map of unknown length" => writer
                .header(Header::Map(None))
                .text("k")
                .raw(&inner)
                .header(Header::Break),
            _ => writer.header(Header::Tag(1)).raw(&inner),
        }
        .0
    }

    #[test]
    fn skip_should_step_over_items_nested_as_deep_as_allowed() {
        for holder in HOLDERS {
            let frame = Bytes::from(nested(holder, MOST_NESTING));

            assert_eq!(Reader::new(&frame).skip(), Ok(()), "{holder}");
        }
    }

    #[test]
    fn skip_should_give_up_on_nesting_deeper_than_allowed() {
        for holder in HOLDERS {
            let frame = Bytes::from(nested(holder, MOST_NESTING + 1));

            assert!(
                matches!(Reader::new(&frame).skip(), Err(CborError::TooDeep(_))),
                "{holder}"
            );
        }
    }

    #[test]
    fn at_break_should_leave_anything_else_to_be_read() {
        let frame = Writer::default().unsigned(7).frame();
        let mut reader = Reader::new(&frame);

        assert_eq!(reader.at_break(), Ok(false));
        assert_eq!(reader.unsigned(), Ok(7));
        assert_eq!(reader.position(), 1);
    }
}
