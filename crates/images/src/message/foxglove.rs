//! Foxglove's own picture messages, written by Foxglove's own encoders, read back.

use disrupt_decode::{Decoder, Value};
use foxglove::Encode;
use foxglove::messages::{CompressedImage, RawImage, Timestamp};
use image::ImageEncoder as _;

use crate::{Picture, Request, render};

/// The decode crate's copies of Foxglove's schemas.
fn schema(path: &str) -> Vec<u8> {
    let path = format!(
        "{}/../decode/fixtures/foxglove/{path}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// A 2 × 1 `bgr8` picture with a pixel of padding: blue, then red.
fn raw_image() -> RawImage {
    RawImage {
        timestamp: Some(Timestamp::new(1_700_000_000, 5)),
        frame_id: "camera".into(),
        width: 2,
        height: 1,
        encoding: "bgr8".into(),
        step: 9,
        data: vec![255, 0, 0, 0, 0, 255, 7, 7, 7].into(),
    }
}

const BLUE_THEN_RED: [u8; 8] = [0, 0, 255, 255, 255, 0, 0, 255];

/// A 1 × 1 PNG of one colour.
fn png() -> Vec<u8> {
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new(&mut out)
        .write_image(&[10, 200, 30], 1, 1, image::ExtendedColorType::Rgb8)
        .unwrap();
    out
}

fn compressed_image(format: &str) -> CompressedImage {
    CompressedImage {
        timestamp: Some(Timestamp::new(1, 2)),
        frame_id: "camera".into(),
        data: png().into(),
        format: format.into(),
    }
}

fn shown(message: &Value) -> Vec<u8> {
    let picture = Picture::from_message(message).unwrap();
    render(&picture, &Request::fit(2, 1)).unwrap().pixels
}

fn protobuf<T: Encode>(message: &T) -> Value {
    let schema = T::get_schema().unwrap();
    let decoder = Decoder::new("protobuf", &schema.name, &schema.encoding, &schema.data).unwrap();
    let mut data = Vec::new();
    message.encode(&mut data).unwrap();
    decoder.decode(&data).unwrap()
}

fn json(name: &str, message: &impl serde::Serialize) -> Value {
    let decoder = Decoder::new(
        "json",
        &format!("foxglove.{name}"),
        "jsonschema",
        &schema(&format!("jsonschema/{name}.json")),
    )
    .unwrap();
    decoder
        .decode(&serde_json::to_vec(message).unwrap())
        .unwrap()
}

#[test]
fn from_message_should_read_a_raw_image_the_foxglove_sdk_wrote_in_protobuf() {
    assert_eq!(shown(&protobuf(&raw_image())), BLUE_THEN_RED);
}

#[test]
fn from_message_should_read_a_raw_image_the_foxglove_sdk_wrote_in_json() {
    assert_eq!(shown(&json("RawImage", &raw_image())), BLUE_THEN_RED);
}

#[test]
fn from_message_should_read_a_compressed_image_the_foxglove_sdk_wrote_in_protobuf() {
    let pixels = shown(&protobuf(&compressed_image("png")));
    assert_eq!(pixels, [10, 200, 30, 255]);
}

#[test]
fn from_message_should_read_a_compressed_image_the_foxglove_sdk_wrote_in_json() {
    let pixels = shown(&json("CompressedImage", &compressed_image("png")));
    assert_eq!(pixels, [10, 200, 30, 255]);
}

// flatc wrote this one, from `raw_image.json` beside it: 2 × 1 `rgb8`.
#[test]
fn from_message_should_read_a_raw_image_flatc_wrote() {
    let decoder = Decoder::new(
        "flatbuffer",
        "foxglove.RawImage",
        "flatbuffer",
        &schema("flatbuffer/RawImage.bfbs"),
    )
    .unwrap();
    let message = decoder.decode(&schema("flatbuffer/raw_image.bin")).unwrap();
    assert_eq!(shown(&message), [1, 2, 3, 255, 4, 5, 255, 255]);
}

// The `cdr` crate is what the Foxglove SDK writes its OMG IDL types with.
#[test]
fn from_message_should_read_a_raw_image_in_omgidl() {
    #[derive(serde::Serialize)]
    struct Time {
        sec: u32,
        nsec: u32,
    }
    #[derive(serde::Serialize)]
    struct Image {
        timestamp: Time,
        frame_id: String,
        width: u32,
        height: u32,
        encoding: String,
        step: u32,
        data: Vec<u8>,
    }
    let image = Image {
        timestamp: Time { sec: 1, nsec: 2 },
        frame_id: "camera".into(),
        width: 2,
        height: 1,
        encoding: "bgr8".into(),
        step: 9,
        data: vec![255, 0, 0, 0, 0, 255, 7, 7, 7],
    };
    let idl = [schema("omgidl/RawImage.idl"), schema("omgidl/Time.idl")].join(&b'\n');
    let decoder = Decoder::new("cdr", "foxglove::RawImage", "omgidl", &idl).unwrap();
    let data = cdr::serialize::<_, _, cdr::CdrLe>(&image, cdr::Infinite).unwrap();
    assert_eq!(shown(&decoder.decode(&data).unwrap()), BLUE_THEN_RED);
}
