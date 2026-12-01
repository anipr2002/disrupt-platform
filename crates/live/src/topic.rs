//! One topic of a source as every panel's processor sees it: its name, how its messages
//! are written and described, and the decoder made from that, or why none could be.
//!
//! A source makes one [`Topic`] for each channel it offers and hands it, shared, with
//! every message of that channel, so a processor never looks a topic up to decode a
//! message. A channel offered again under a new id (a reconnection, a changed type) is a
//! new `Topic`: a processor that keeps something made from a topic's decoder, such as a
//! compiled message path, can tell by [`Arc::ptr_eq`] that it must make it again.

use std::sync::Arc;

use disrupt_decode::Decoder;

use crate::path::TopicRef;

/// One topic of a source.
#[derive(Debug)]
pub struct Topic {
    /// Its name, such as `/odom`.
    pub name: Arc<str>,
    /// Its schema's name, such as `nav_msgs/msg/Odometry`; empty when the source gave
    /// none.
    pub schema: String,
    /// How its messages are written: `cdr`, `ros1`, `json`, `protobuf`, `flatbuffer`.
    pub encoding: String,
    /// How its schema is written: `ros2msg`, `ros1msg`, `jsonschema`, …; empty when the
    /// source gave none.
    pub schema_encoding: String,
    /// How its messages are read, or why they cannot be.
    pub decoder: Result<Decoder, String>,
    /// Whether a user script in the page writes it, rather than the source
    /// ([`crate::scripts`]): a recording does not hold it, so it is read as played.
    pub scripted: bool,
}

/// A schema as a source describes it: its name, how it is written, and its bytes.
#[derive(Debug, Clone, Copy)]
pub struct SchemaRef<'a> {
    /// The type's name.
    pub name: &'a str,
    /// How the schema is written.
    pub encoding: &'a str,
    /// The schema.
    pub data: &'a [u8],
}

impl Topic {
    /// The topic `name`, whose messages are written in `encoding` and described by
    /// `schema`, with a decoder made from them. JSON with no schema describes itself.
    pub fn new(name: &str, encoding: &str, schema: Option<SchemaRef<'_>>) -> Self {
        let (schema_name, schema_encoding, decoder) = match schema {
            Some(schema) => (
                schema.name.to_string(),
                schema.encoding.to_string(),
                Decoder::new(encoding, schema.name, schema.encoding, schema.data)
                    .map_err(|error| error.to_string()),
            ),
            None if encoding == "json" => (
                String::new(),
                String::new(),
                Decoder::new("json", "", "", b"").map_err(|error| error.to_string()),
            ),
            None => (
                String::new(),
                String::new(),
                Err("the source gave no schema for it".to_string()),
            ),
        };
        Self {
            name: Arc::from(name),
            schema: schema_name,
            encoding: encoding.to_string(),
            schema_encoding,
            decoder,
            scripted: false,
        }
    }

    /// The output topic of a user script: JSON messages of the type `schema_name`,
    /// described by the JSON Schema `schema` (`{}` when the script's type says nothing).
    pub fn scripted(name: &str, schema_name: &str, schema: &str) -> Self {
        Self {
            scripted: true,
            ..Self::new(
                name,
                "json",
                Some(SchemaRef {
                    name: schema_name,
                    encoding: "jsonschema",
                    data: schema.as_bytes(),
                }),
            )
        }
    }

    /// A topic listed but not readable, for the reason given.
    pub fn unreadable(name: &str, reason: impl Into<String>) -> Self {
        Self {
            name: Arc::from(name),
            schema: String::new(),
            encoding: String::new(),
            schema_encoding: String::new(),
            decoder: Err(reason.into()),
            scripted: false,
        }
    }

    /// Whether its messages can be decoded.
    pub fn readable(&self) -> bool {
        self.decoder.is_ok()
    }

    /// The topic as a message path is checked against it.
    pub(crate) fn reference(&self) -> TopicRef<'_> {
        TopicRef {
            name: &self.name,
            schema: &self.schema,
            encoding: &self.encoding,
            decoder: self.decoder.as_ref().map_err(String::as_str),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn topic_should_make_its_decoder_from_its_schema() {
        let topic = Topic::new(
            "/greeting",
            "ros1",
            Some(SchemaRef {
                name: "std_msgs/String",
                encoding: "ros1msg",
                data: b"string data\n",
            }),
        );

        assert!(topic.readable());
        assert_eq!(
            (topic.schema.as_str(), topic.schema_encoding.as_str()),
            ("std_msgs/String", "ros1msg")
        );
    }

    #[test]
    fn topic_should_read_json_without_a_schema_and_refuse_anything_else_without_one() {
        assert!(Topic::new("/j", "json", None).readable());

        let bare = Topic::new("/c", "cdr", None);

        assert_eq!(
            bare.decoder.err().as_deref(),
            Some("the source gave no schema for it")
        );
    }

    #[test]
    fn scripted_topic_should_read_json_by_its_schema_and_say_it_is_scripted() {
        let topic = Topic::scripted(
            "/doubled",
            "doubled",
            r#"{"type":"object","properties":{"data":{"type":"number"}}}"#,
        );

        assert!(topic.scripted && topic.readable());
        assert_eq!(
            (topic.encoding.as_str(), topic.schema_encoding.as_str()),
            ("json", "jsonschema")
        );
        let read = topic
            .decoder
            .as_ref()
            .map(|d| d.decode(br#"{"data":4}"#).map(|v| v.to_json()));
        assert_eq!(read, Ok(Ok(serde_json::json!({"data": 4}))));
    }

    #[test]
    fn topic_should_say_why_a_schema_does_not_parse() {
        let topic = Topic::new(
            "/bad",
            "ros1",
            Some(SchemaRef {
                name: "pkg/Bad",
                encoding: "ros1msg",
                data: b"nosuchtype x\n",
            }),
        );

        assert!(topic.decoder.is_err());
    }
}
