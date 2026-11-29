//! What the tests share: the captured ROS fixtures, decoded, and messages written by the
//! Foxglove SDK's own encoders.

use std::path::PathBuf;

use disrupt_decode::{Decoder, Value};

use crate::Time;

/// The stamp every captured message carries (`fixtures/capture/contents.py`, `STAMP`).
pub(crate) const STAMP: Time = Time {
    sec: 1_700_000_000,
    nsec: 500,
};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

/// The decoder of a captured topic (`fixtures/ros1/<name>` or `ros2/<name>`), from the
/// definition the bridge would send.
pub(crate) fn decoder(folder: &str) -> Decoder {
    let dir = fixtures().join(folder);
    let channel: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("channel.json")).unwrap()).unwrap();
    let schema = std::fs::read(dir.join("schema")).unwrap();
    Decoder::new(
        channel["encoding"].as_str().unwrap(),
        channel["schema_name"].as_str().unwrap(),
        channel["schema_encoding"].as_str().unwrap(),
        &schema,
    )
    .unwrap()
}

/// The bytes of a captured topic's messages, `0.bin`, `1.bin` and on, as they arrived.
pub(crate) fn captured_bytes(folder: &str) -> Vec<Vec<u8>> {
    let dir = fixtures().join(folder);
    (0..)
        .map(|i| dir.join(format!("{i}.bin")))
        .take_while(|path| path.exists())
        .map(|path| std::fs::read(path).unwrap())
        .collect()
}

/// A captured topic's messages, decoded.
pub(crate) fn captured(folder: &str) -> Vec<Value> {
    let decoder = decoder(folder);
    captured_bytes(folder)
        .iter()
        .map(|bytes| decoder.decode(bytes).unwrap())
        .collect()
}

/// A Foxglove message as the SDK's own encoder writes it (protobuf, with its own
/// descriptor), decoded.
pub(crate) fn sdk<T: foxglove::Encode>(message: &T) -> Value {
    let schema = T::get_schema().unwrap();
    let decoder = Decoder::new("protobuf", &schema.name, &schema.encoding, &schema.data).unwrap();
    let mut data = Vec::new();
    message.encode(&mut data).unwrap();
    decoder.decode(&data).unwrap()
}

/// A Draco payload the Foxglove SDK's own encoder wrote, sequential at 12 bits, with the
/// cloud Foxglove's app decodes it to: 256 points of `x y z intensity` (float32) and
/// `ring` (uint16), 18 bytes each. Kept by `crates/clouds`, whose README says how both
/// were made.
pub(crate) fn sdk_draco() -> (Vec<u8>, Vec<u8>) {
    let clouds = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../clouds/fixtures");
    (
        std::fs::read(clouds.join("draco/sdk-sequential-12.drc")).unwrap(),
        std::fs::read(clouds.join("expected/sdk-sequential-12.bin")).unwrap(),
    )
}
