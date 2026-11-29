//! How long a whole message takes to decode in each format: a small pose and a 640×480
//! RGB picture, each written by its real library (the Foxglove SDK for protobuf and JSON,
//! the `cdr` crate and rclpy for CDR, flatc for the FlatBuffers fixture).
//!
//! ```bash
//! cargo run --release -p disrupt-decode --example decode_bench
//! ```

use std::error::Error;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use disrupt_decode::Decoder;
use foxglove::Encode;
use foxglove::messages::{Pose, PoseInFrame, Quaternion, RawImage, Timestamp, Vector3};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn fixture(path: &str) -> Result<Vec<u8>> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(path);
    Ok(std::fs::read(path)?)
}

/// Decodes `data` for about a second and prints the time per message and the rate.
fn measure(label: &str, decoder: &Decoder, data: &[u8]) -> Result<()> {
    decoder.decode(data)?;
    let mut runs = 0u32;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(1) {
        for _ in 0..64 {
            std::hint::black_box(decoder.decode(std::hint::black_box(data)).ok());
        }
        runs += 64;
    }
    let each = start.elapsed() / runs;
    let rate = data.len() as f64 / each.as_secs_f64() / 1e6;
    println!(
        "{label:<30} {:>9} B {:>10.2} µs {rate:>9.0} MB/s",
        data.len(),
        each.as_secs_f64() * 1e6
    );
    Ok(())
}

fn protobuf<T: Encode>(message: &T) -> Result<(Decoder, Vec<u8>)>
where
    T::Error: 'static,
{
    let schema = T::get_schema().ok_or("no schema")?;
    let decoder = Decoder::new("protobuf", &schema.name, &schema.encoding, &schema.data)?;
    let mut data = Vec::new();
    message.encode(&mut data)?;
    Ok((decoder, data))
}

/// `foxglove::RawImage` as its OMG IDL declares it, for the `cdr` crate to write.
#[derive(serde::Serialize)]
struct CdrImage {
    timestamp: (u32, u32),
    frame_id: String,
    width: u32,
    height: u32,
    encoding: String,
    step: u32,
    data: Vec<u8>,
}

fn main() -> Result<()> {
    let pose = PoseInFrame {
        timestamp: Some(Timestamp::new(1, 2)),
        frame_id: "map".into(),
        pose: Some(Pose {
            position: Some(Vector3 {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            }),
            orientation: Some(Quaternion {
                x: 0.0,
                y: 0.0,
                z: 0.0,
                w: 1.0,
            }),
        }),
    };
    let pixels: Vec<u8> = (0..640 * 480 * 3).map(|i| (i % 251) as u8).collect();
    let image = RawImage {
        timestamp: Some(Timestamp::new(1, 2)),
        frame_id: "camera".into(),
        width: 640,
        height: 480,
        encoding: "rgb8".into(),
        step: 640 * 3,
        data: pixels.clone().into(),
    };

    println!(
        "{:<30} {:>11} {:>13} {:>14}",
        "message", "size", "per message", "rate"
    );

    let schema = fixture("ros2/fixture_pose/schema")?;
    let decoder = Decoder::new("cdr", "geometry_msgs/msg/PoseStamped", "ros2msg", &schema)?;
    measure(
        "pose, cdr (ros2msg)",
        &decoder,
        &fixture("ros2/fixture_pose/0.bin")?,
    )?;

    let (decoder, data) = protobuf(&pose)?;
    measure("pose, protobuf", &decoder, &data)?;

    let decoder = Decoder::new("json", "foxglove.PoseInFrame", "", b"")?;
    measure("pose, json", &decoder, &serde_json::to_vec(&pose)?)?;

    let schema = fixture("flatbuffer/test.bfbs")?;
    let decoder = Decoder::new("flatbuffer", "test.Everything", "flatbuffer", &schema)?;
    measure(
        "every field, flatbuffer",
        &decoder,
        &fixture("flatbuffer/everything.bin")?,
    )?;

    let (decoder, data) = protobuf(&image)?;
    measure("640x480 rgb8, protobuf", &decoder, &data)?;

    let schema = fixture("foxglove/jsonschema/RawImage.json")?;
    let decoder = Decoder::new("json", "foxglove.RawImage", "jsonschema", &schema)?;
    measure("640x480 rgb8, json", &decoder, &serde_json::to_vec(&image)?)?;

    let schema = [
        fixture("foxglove/omgidl/RawImage.idl")?,
        fixture("foxglove/omgidl/Time.idl")?,
    ]
    .concat();
    let decoder = Decoder::new("cdr", "foxglove::RawImage", "omgidl", &schema)?;
    let cdr_image = CdrImage {
        timestamp: (1, 2),
        frame_id: "camera".into(),
        width: 640,
        height: 480,
        encoding: "rgb8".into(),
        step: 640 * 3,
        data: pixels,
    };
    let data = cdr::serialize::<_, _, cdr::CdrLe>(&cdr_image, cdr::Infinite)?;
    measure("640x480 rgb8, cdr (omgidl)", &decoder, &data)?;
    Ok(())
}
