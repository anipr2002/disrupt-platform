//! The binary message that carries one camera picture to a renderer.
//!
//! Decoded by `apps/desktop/src/lib/datalink/picture.ts`; change both together, and
//! change the magic number when the layout changes. Everything is little endian:
//!
//! | Offset | Size | What |
//! |---|---|---|
//! | 0 | 4 | magic, `DPC1` |
//! | 4 | 4 | the request's id |
//! | 8 | 8 | when it was taken, nanoseconds since 1970, signed |
//! | 16 | 4 | length of the header that follows, in bytes |
//! | 20 | that | header, JSON in UTF-8: `{"source","mime","sources","vision"}` |
//! | after it | the rest | the picture, encoded as `mime` says |
//!
//! `source` is the camera's sensor the picture came from, and `sources` every sensor
//! the camera answered with, so a renderer can offer the others. The picture is sent
//! as the camera encoded it; a renderer decodes it.
//!
//! `vision` is there only when a vision service took the picture, and says what it
//! found in it: `{"service","detections":[{"label","confidence","pixels","fractions"}],
//! "classifications":[{"label","confidence"}],"problem"}`. A detection's box is its
//! left, top, right and bottom edges, in the picture's `pixels` and as `fractions` of
//! its width and height, each null when the service did not give all four. `problem`
//! says why the service found nothing, when it failed; the picture is then the
//! camera's own. A header without `vision` is laid out as before, so the layout and
//! its magic number are unchanged; `fixtures/picture-vision.bin` holds one with it.

use disrupt_machine::{Image, Seen};
use serde::Serialize;

/// The first four bytes of a picture message: `DPC1`.
pub(crate) const PICTURE_MAGIC: u32 = u32::from_le_bytes(*b"DPC1");

#[derive(Serialize)]
struct Header<'a> {
    source: &'a str,
    mime: &'a str,
    sources: Vec<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    vision: Option<Vision<'a>>,
}

/// What a vision service found in the picture.
#[derive(Serialize)]
struct Vision<'a> {
    service: &'a str,
    detections: Vec<WireDetection<'a>>,
    classifications: Vec<WireClassification<'a>>,
    problem: Option<&'a str>,
}

#[derive(Serialize)]
struct WireDetection<'a> {
    label: &'a str,
    confidence: f64,
    pixels: Option<[i64; 4]>,
    fractions: Option<[f64; 4]>,
}

#[derive(Serialize)]
struct WireClassification<'a> {
    label: &'a str,
    confidence: f64,
}

impl<'a> From<&'a Seen> for Vision<'a> {
    fn from(seen: &'a Seen) -> Self {
        Self {
            service: &seen.service,
            detections: seen
                .detections
                .iter()
                .map(|d| WireDetection {
                    label: &d.label,
                    confidence: d.confidence,
                    pixels: d.pixels,
                    fractions: d.fractions,
                })
                .collect(),
            classifications: seen
                .classifications
                .iter()
                .map(|c| WireClassification {
                    label: &c.label,
                    confidence: c.confidence,
                })
                .collect(),
            problem: seen.problem.as_deref(),
        }
    }
}

/// The names of the sensors that took `images`.
pub(crate) fn sources_of(images: &[Image]) -> Vec<&str> {
    images.iter().map(|image| image.source.as_str()).collect()
}

/// The picture from the sensor called `wanted`, or the camera's first when it did not
/// answer with that one. `None` only when there are no pictures at all.
pub(crate) fn choose<'a>(images: &'a [Image], wanted: Option<&str>) -> Option<&'a Image> {
    wanted
        .and_then(|wanted| images.iter().find(|image| image.source == wanted))
        .or_else(|| images.first())
}

/// One picture message, answering request `id`. `sources` names every sensor the
/// camera answered with, `image`'s among them.
pub(crate) fn encode_picture(id: u32, t_ns: i64, image: &Image, sources: Vec<&str>) -> Vec<u8> {
    encode_seen_picture(id, t_ns, image, sources, None)
}

/// One picture message, as [`encode_picture`], with what a vision service found in the
/// picture when one took it.
pub(crate) fn encode_seen_picture(
    id: u32,
    t_ns: i64,
    image: &Image,
    sources: Vec<&str>,
    seen: Option<&Seen>,
) -> Vec<u8> {
    let header = Header {
        source: &image.source,
        mime: &image.mime,
        sources,
        vision: seen.map(Vision::from),
    };
    // Strings and numbers always serialise; a number that is not finite becomes null.
    let header = serde_json::to_vec(&header).unwrap_or_default();
    let mut out = Vec::with_capacity(20 + header.len() + image.bytes.len());
    out.extend_from_slice(&PICTURE_MAGIC.to_le_bytes());
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&t_ns.to_le_bytes());
    out.extend_from_slice(
        &u32::try_from(header.len())
            .unwrap_or(u32::MAX)
            .to_le_bytes(),
    );
    out.extend_from_slice(&header);
    out.extend_from_slice(&image.bytes);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(source: &str, bytes: &[u8]) -> Image {
        Image {
            source: source.to_owned(),
            mime: "image/jpeg".to_owned(),
            bytes: bytes.to_vec(),
        }
    }

    #[test]
    fn choose_should_take_the_sensor_asked_for() {
        let images = [image("color", b"c"), image("depth", b"d")];

        assert_eq!(choose(&images, Some("depth")), Some(&images[1]));
    }

    #[test]
    fn choose_should_take_the_first_when_none_is_asked_for() {
        let images = [image("color", b"c"), image("depth", b"d")];

        assert_eq!(choose(&images, None), Some(&images[0]));
    }

    #[test]
    fn choose_should_take_the_first_when_the_one_asked_for_is_missing() {
        let images = [image("color", b"c")];

        assert_eq!(choose(&images, Some("depth")), Some(&images[0]));
    }

    #[test]
    fn choose_should_find_nothing_in_no_pictures() {
        assert_eq!(choose(&[], None), None);
    }

    #[test]
    fn encode_picture_should_end_with_the_picture_as_the_camera_sent_it() {
        let images = [image("", &[0xff, 0xd8, 0xff, 1, 2])];

        let bytes = encode_picture(3, 0, &images[0], sources_of(&images));

        assert!(bytes.ends_with(&[0xff, 0xd8, 0xff, 1, 2]));
    }

    #[test]
    fn encode_picture_should_say_how_long_its_header_is() {
        let images = [image("color", b"x")];

        let bytes = encode_picture(3, 0, &images[0], sources_of(&images));
        let length = u32::from_le_bytes(bytes[16..20].try_into().expect("4 bytes"));

        assert_eq!(bytes.len(), 20 + length as usize + 1);
    }

    /// The bytes in `fixtures/picture.bin` are what the renderer's decoder is tested
    /// against. After a deliberate change to the layout, regenerate them with
    /// `UPDATE_FIXTURES=1 cargo test -p disrupt-datalink fixture`, and update the
    /// decoder and its expectations in the same change.
    #[test]
    fn encode_picture_should_match_the_fixture_shared_with_the_decoder() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/picture.bin");
        let images = [
            image("color", &[0xff, 0xd8, 0xff, 0xe0, 0x00]),
            image("depth", &[1, 2, 3]),
        ];
        let bytes = encode_picture(
            7,
            1_763_000_000_123_456_789,
            &images[0],
            sources_of(&images),
        );
        if std::env::var_os("UPDATE_FIXTURES").is_some() {
            std::fs::write(path, &bytes).expect("the fixture can be written");
        }

        let stored = std::fs::read(path).expect("the fixture exists");

        assert_eq!(bytes, stored);
    }

    fn seen() -> Seen {
        Seen {
            service: "finder".to_owned(),
            detections: vec![
                disrupt_machine::Detection {
                    label: "red square".to_owned(),
                    confidence: 0.92,
                    pixels: Some([80, 120, 239, 279]),
                    fractions: Some([0.125, 0.25, 0.3734375, 0.58125]),
                },
                disrupt_machine::Detection {
                    label: "blue bar".to_owned(),
                    confidence: 0.5,
                    pixels: None,
                    fractions: Some([0.625, 0.3333, 0.875, 0.75]),
                },
            ],
            classifications: vec![disrupt_machine::Classification {
                label: "a_classification".to_owned(),
                confidence: 0.85,
            }],
            problem: None,
        }
    }

    fn header_of(bytes: &[u8]) -> serde_json::Value {
        let length = u32::from_le_bytes(bytes[16..20].try_into().expect("4 bytes")) as usize;
        serde_json::from_slice(&bytes[20..20 + length]).expect("JSON")
    }

    #[test]
    fn a_picture_without_a_vision_service_should_have_no_vision_in_its_header() {
        let images = [image("color", b"x")];

        let bytes = encode_picture(3, 0, &images[0], sources_of(&images));

        assert_eq!(header_of(&bytes).get("vision"), None);
    }

    #[test]
    fn a_picture_a_vision_service_took_should_carry_what_it_found() {
        let images = [image("color", b"x")];

        let bytes = encode_seen_picture(3, 0, &images[0], sources_of(&images), Some(&seen()));

        assert_eq!(
            header_of(&bytes)["vision"],
            serde_json::json!({
                "service": "finder",
                "detections": [
                    { "label": "red square", "confidence": 0.92,
                      "pixels": [80, 120, 239, 279], "fractions": [0.125, 0.25, 0.3734375, 0.58125] },
                    { "label": "blue bar", "confidence": 0.5,
                      "pixels": null, "fractions": [0.625, 0.3333, 0.875, 0.75] }
                ],
                "classifications": [ { "label": "a_classification", "confidence": 0.85 } ],
                "problem": null
            })
        );
    }

    /// `fixtures/picture-vision.bin` is a picture with what a vision service found,
    /// for the renderer's decoder. Regenerated like `picture.bin`.
    #[test]
    fn encode_seen_picture_should_match_the_fixture_shared_with_the_decoder() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/picture-vision.bin");
        let images = [image("color", &[0xff, 0xd8, 0xff, 0xe0, 0x00])];
        let bytes = encode_seen_picture(
            8,
            1_763_000_000_123_456_789,
            &images[0],
            sources_of(&images),
            Some(&seen()),
        );
        if std::env::var_os("UPDATE_FIXTURES").is_some() {
            std::fs::write(path, &bytes).expect("the fixture can be written");
        }

        let stored = std::fs::read(path).expect("the fixture exists");

        assert_eq!(bytes, stored);
    }
}
