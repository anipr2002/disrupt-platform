//! Reading one field from many messages: a compiled path against decoding each whole
//! message and looking the field up, as a plot would do for every message of a topic.
//!
//! Messages are `geometry_msgs/PoseStamped`, with the definitions the real bridges sent
//! (`crates/decode/fixtures`), in ROS 2's CDR and in ROS 1, with frame ids of different
//! lengths so that `pose.position.x` moves about and must be found by walking past the
//! frame id. A `geometry_msgs/Twist` shows the case where nothing before the field varies,
//! so the compiled read is a load at a constant offset; a bare load from that offset is
//! shown beside it as the floor.
//!
//! ```text
//! cargo run --release -p disrupt-paths --example path_bench [messages]
//! ```

use std::error::Error;
use std::hint::black_box;
use std::time::Instant;

use disrupt_decode::{Decoder, Value};
use disrupt_paths::{Encoding, Path, Variables};

const POSE_ROS2: &str = include_str!("../../decode/fixtures/ros2/fixture_pose/schema");
const POSE_ROS1: &str = include_str!("../../decode/fixtures/ros1/fixture_pose/schema");
const TWIST: &str = "Vector3 linear\nVector3 angular\n================================================================================\nMSG: geometry_msgs/Vector3\nfloat64 x\nfloat64 y\nfloat64 z\n";

const FRAMES: [&str; 4] = ["map", "base_link", "odom", "camera_color_optical_frame"];
const RUNS: usize = 7;

/// Many messages in one buffer, each from `starts[i]` to `starts[i + 1]`.
struct Messages {
    bytes: Vec<u8>,
    starts: Vec<usize>,
}

impl Messages {
    fn new() -> Self {
        Self {
            bytes: Vec::new(),
            starts: vec![0],
        }
    }

    fn end_message(&mut self) {
        self.starts.push(self.bytes.len());
    }

    fn iter(&self) -> impl Iterator<Item = &[u8]> {
        self.starts.windows(2).map(|w| &self.bytes[w[0]..w[1]])
    }

    fn len(&self) -> usize {
        self.starts.len() - 1
    }
}

fn x_of(i: usize) -> f64 {
    (i % 1000) as f64 * 0.25 - 100.0
}

/// PoseStamped in CDR (XCDR1, little-endian), as ROS 2 writes it.
fn poses_cdr(count: usize) -> Messages {
    let mut out = Messages::new();
    for i in 0..count {
        let start = out.bytes.len();
        let b = &mut out.bytes;
        b.extend_from_slice(&[0x00, 0x01, 0x00, 0x00]);
        b.extend_from_slice(&(i as i32).to_le_bytes());
        b.extend_from_slice(&7u32.to_le_bytes());
        let frame = FRAMES[i % FRAMES.len()];
        b.extend_from_slice(&(frame.len() as u32 + 1).to_le_bytes());
        b.extend_from_slice(frame.as_bytes());
        b.push(0);
        while !(b.len() - start - 4).is_multiple_of(8) {
            b.push(0);
        }
        for value in [x_of(i), 2.0, 3.0, 0.0, 0.0, 0.0, 1.0] {
            b.extend_from_slice(&value.to_le_bytes());
        }
        out.end_message();
    }
    out
}

/// PoseStamped in ROS 1, packed.
fn poses_ros1(count: usize) -> Messages {
    let mut out = Messages::new();
    for i in 0..count {
        let b = &mut out.bytes;
        b.extend_from_slice(&(i as u32).to_le_bytes());
        b.extend_from_slice(&(i as u32).to_le_bytes());
        b.extend_from_slice(&7u32.to_le_bytes());
        let frame = FRAMES[i % FRAMES.len()];
        b.extend_from_slice(&(frame.len() as u32).to_le_bytes());
        b.extend_from_slice(frame.as_bytes());
        for value in [x_of(i), 2.0, 3.0, 0.0, 0.0, 0.0, 1.0] {
            b.extend_from_slice(&value.to_le_bytes());
        }
        out.end_message();
    }
    out
}

/// Twist in CDR: six doubles after the header.
fn twists_cdr(count: usize) -> Messages {
    let mut out = Messages::new();
    for i in 0..count {
        let b = &mut out.bytes;
        b.extend_from_slice(&[0x00, 0x01, 0x00, 0x00]);
        for value in [x_of(i), 0.0, 0.0, 0.0, 0.0, 0.5] {
            b.extend_from_slice(&value.to_le_bytes());
        }
        out.end_message();
    }
    out
}

/// The best and the median of several runs of `f` over every message, in nanoseconds per
/// message, and the sum `f` gave, to check that every way read the same values.
fn time(messages: &Messages, mut f: impl FnMut(&[u8]) -> f64) -> (f64, f64, f64) {
    let mut per_message = Vec::with_capacity(RUNS);
    let mut sum = 0.0;
    for _ in 0..RUNS {
        let start = Instant::now();
        sum = 0.0;
        for message in messages.iter() {
            sum += f(black_box(message));
        }
        black_box(sum);
        per_message.push(start.elapsed().as_nanos() as f64 / messages.len() as f64);
    }
    per_message.sort_by(f64::total_cmp);
    (per_message[0], per_message[RUNS / 2], sum)
}

fn report(name: &str, (best, median, _): (f64, f64, f64), baseline: Option<f64>) {
    let speedup = baseline.map_or(String::new(), |b| format!("  {:>6.1}× faster", b / median));
    println!(
        "  {name:<44} {best:>7.1} ns best  {median:>7.1} ns median  {:>6.1} M messages/s{speedup}",
        1e3 / median
    );
}

fn compare(
    title: &str,
    messages: &Messages,
    decoder: &Decoder,
    path: &str,
    encoding: Encoding,
) -> Result<(), Box<dyn Error>> {
    let vars = Variables::new();
    let checked = Path::parse(path)?.check(decoder.definitions())?;
    let reader = checked.compile(encoding);
    let steps: Vec<&str> = path.split('.').skip(1).collect();
    println!(
        "{title}: {path}, {} messages of {} to {} bytes, offset {:?}",
        messages.len(),
        messages.iter().map(<[u8]>::len).min().unwrap_or(0),
        messages.iter().map(<[u8]>::len).max().unwrap_or(0),
        reader.offset()
    );
    let decoded = time(messages, |m| {
        decoder
            .decode(m)
            .ok()
            .and_then(|v| v.at(&steps).and_then(Value::as_f64))
            .unwrap_or(f64::NAN)
    });
    let evaluated = time(messages, |m| {
        decoder
            .decode(m)
            .ok()
            .and_then(|v| checked.evaluate(&v, &vars).first().and_then(Value::as_f64))
            .unwrap_or(f64::NAN)
    });
    let compiled = time(messages, |m| {
        reader
            .read_first(m, &vars)
            .ok()
            .flatten()
            .and_then(|v| v.as_f64())
            .unwrap_or(f64::NAN)
    });
    let mut out = Vec::new();
    let into = time(messages, |m| {
        out.clear();
        let _ = reader.read_into(m, &vars, &mut out);
        out.first().and_then(Value::as_f64).unwrap_or(f64::NAN)
    });
    let number = time(messages, |m| {
        reader
            .read_number(m, &vars)
            .ok()
            .flatten()
            .unwrap_or(f64::NAN)
    });
    report(
        "decode whole message, then look up the field",
        decoded,
        None,
    );
    report(
        "decode whole message, then evaluate the path",
        evaluated,
        Some(decoded.1),
    );
    report("compiled reader, read_first", compiled, Some(decoded.1));
    report(
        "compiled reader, read_into a reused buffer",
        into,
        Some(decoded.1),
    );
    report("compiled reader, read_number", number, Some(decoded.1));
    if let Some(offset) = reader.offset() {
        let floor = time(messages, |m| {
            m.get(offset..offset + 8)
                .and_then(|b| b.try_into().ok())
                .map_or(f64::NAN, f64::from_le_bytes)
        });
        report(
            "a bare load from that offset (the floor)",
            floor,
            Some(decoded.1),
        );
        if floor.2 != decoded.2 {
            return Err("the bare load read different values".into());
        }
    }
    for (name, other) in [
        ("evaluated", evaluated),
        ("compiled", compiled),
        ("read_into", into),
        ("read_number", number),
    ] {
        if other.2 != decoded.2 {
            return Err(
                format!("{name} read different values: {} != {}", other.2, decoded.2).into(),
            );
        }
    }
    println!();
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let count = match std::env::args().nth(1) {
        Some(n) => n.parse()?,
        None => 500_000,
    };
    let ros2 = Decoder::new(
        "cdr",
        "geometry_msgs/msg/PoseStamped",
        "ros2msg",
        POSE_ROS2.as_bytes(),
    )?;
    let ros1 = Decoder::new(
        "ros1",
        "geometry_msgs/PoseStamped",
        "ros1msg",
        POSE_ROS1.as_bytes(),
    )?;
    let twist = Decoder::new(
        "cdr",
        "geometry_msgs/msg/Twist",
        "ros2msg",
        TWIST.as_bytes(),
    )?;
    println!("best and median of {RUNS} runs, per message\n");
    compare(
        "ROS 2 PoseStamped (CDR)",
        &poses_cdr(count),
        &ros2,
        "/pose.pose.position.x",
        Encoding::Cdr,
    )?;
    compare(
        "ROS 1 PoseStamped",
        &poses_ros1(count),
        &ros1,
        "/pose.pose.position.x",
        Encoding::Ros1,
    )?;
    compare(
        "ROS 2 Twist (CDR), nothing variable before the field",
        &twists_cdr(count),
        &twist,
        "/cmd_vel.linear.x",
        Encoding::Cdr,
    )?;
    Ok(())
}
