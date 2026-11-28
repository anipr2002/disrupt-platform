//! What the tests of every format share: fixtures, and checks that a whole message was
//! read.

use std::path::PathBuf;

use crate::{Decoder, Format, Value};

/// A file in `fixtures/`.
pub(crate) fn fixture(path: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(path);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// A channel captured from a real bridge (`crates/foxglove-ws/examples/capture.rs`):
/// its decoder and its messages, as they arrived.
pub(crate) fn captured(folder: &str) -> (Decoder, Vec<Vec<u8>>) {
    let channel: serde_json::Value =
        serde_json::from_slice(&fixture(&format!("{folder}/channel.json"))).unwrap();
    let schema = fixture(&format!("{folder}/schema"));
    let decoder = Decoder::new(
        channel["encoding"].as_str().unwrap(),
        channel["schema_name"].as_str().unwrap(),
        channel["schema_encoding"].as_str().unwrap(),
        &schema,
    )
    .unwrap();
    (decoder, captured_messages(folder))
}

/// The messages captured in a folder, `0.bin`, `1.bin` and on.
pub(crate) fn captured_messages(folder: &str) -> Vec<Vec<u8>> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(folder);
    (0..)
        .map(|i| dir.join(format!("{i}.bin")))
        .take_while(|path| path.exists())
        .map(|path| std::fs::read(path).unwrap())
        .collect()
}

/// A `ros2idl` schema as rosbag2 and the bridges write it: the first type's `.idl` file,
/// then each dependency's after a line of 80 `=` and `IDL: pkg/msg/Type`. The files are
/// copied from ROS 2 Jazzy (`fixtures/ros2idl/idl/`).
pub(crate) fn ros2idl(types: &[&str]) -> String {
    let mut text = String::new();
    for (i, ty) in types.iter().enumerate() {
        let (package, name) = ty.split_once('/').unwrap();
        if i > 0 {
            text.push_str(&format!(
                "\n{}\nIDL: {package}/msg/{name}\n",
                "=".repeat(80)
            ));
        }
        let file = fixture(&format!("ros2idl/idl/{package}/{name}.idl"));
        text.push_str(std::str::from_utf8(&file).unwrap());
    }
    text
}

/// Decodes, and checks the definition accounted for the whole message: all of it in
/// ROS 1, all but CDR's closing padding in CDR.
pub(crate) fn whole(decoder: &Decoder, data: &[u8]) -> Value {
    let (value, read) = decoder.decode_counting(data).unwrap();
    let left = data.len() - read;
    match &*decoder.format {
        Format::Cdr { ros1: true, .. } => assert_eq!(left, 0, "{left} bytes left unread"),
        Format::Cdr { ros1: false, .. } => assert!(left < 4, "{left} bytes left unread"),
        _ => assert_eq!(left, 0, "{left} bytes left unread"),
    }
    value
}

/// A number at a path in a decoded message.
pub(crate) fn number(value: &Value, path: &[&str]) -> f64 {
    value
        .at(path)
        .and_then(Value::as_f64)
        .unwrap_or_else(|| panic!("{path:?} in {value:?}"))
}

/// Text at a path in a decoded message.
pub(crate) fn text<'a>(value: &'a Value, path: &[&str]) -> &'a str {
    match value.at(path) {
        Some(Value::String(s)) => s,
        other => panic!("{path:?} is {other:?}"),
    }
}
