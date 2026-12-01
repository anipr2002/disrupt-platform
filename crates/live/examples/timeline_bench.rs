//! How long the timeline takes to open a large recording's tracks, and to answer each
//! view of them, through the timeline processor as the app asks it.
//!
//! Writes, once, a recording of 34 topics at rates from 10 Hz to 1 kHz over five
//! minutes, about 1.3 million messages, each topic quiet once for a while
//! (`tracks-1.3m.mcap`); and the same with a `/rosout` at 10 Hz, its levels changing, and
//! a `/camera` of 320 × 180 PNGs at 5 Hz (`tracks-1.3m-all.mcap`). Then opens each, asks
//! for the tracks (the first ask reads every message's time from the file's message
//! indexes, and finds the gaps), and asks for counts of every track across 2,400 columns
//! (an 800-pixel view with a view either side) over the whole recording and zoomed in;
//! and of the second, how long the log's levels take to read, and a filmstrip of 40
//! pictures 44 pixels tall, made and then kept.
//!
//! With `--large`, it instead writes and opens a recording of 50 million messages over
//! 1,000 seconds (`tracks-50m.mcap`, about 1.5 GB: delete it when done), whose times the
//! timeline summarises; run it under `/usr/bin/time -l` for its peak memory.
//!
//! ```text
//! cargo run --release -p disrupt-live --example timeline_bench -- [folder] [--large]
//! ```
//!
//! The recordings are left in the folder (`target/timeline-bench` unless given) for the
//! app to open; delete them when done.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use disrupt_engine::Engine;
use disrupt_live::Sources;
use disrupt_live::processor::Answer;
use serde_json::{Value, json};

/// Topics by rate: how many of each.
const RATES: &[(u32, usize)] = &[(1000, 2), (200, 4), (100, 8), (50, 10), (30, 6), (10, 4)];
const SECONDS: u64 = 300;
/// The large recording: topics by rate, and how long.
const LARGE_RATES: &[(u32, usize)] = &[(4000, 10), (500, 20)];
const LARGE_SECONDS: u64 = 1_000;
/// When the recording starts: a clock time, as a robot's would be.
const START_NS: u64 = 1_764_500_000_000_000_000;

type Failed = Box<dyn std::error::Error>;

fn main() -> Result<(), Failed> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let large = args.iter().any(|a| a == "--large");
    let folder = PathBuf::from(
        args.iter()
            .find(|a| !a.starts_with("--"))
            .cloned()
            .unwrap_or_else(|| "target/timeline-bench".into()),
    );
    std::fs::create_dir_all(&folder)?;
    let files = if large {
        vec![(folder.join("tracks-50m.mcap"), Extra::Large)]
    } else {
        vec![
            (folder.join("tracks-1.3m.mcap"), Extra::None),
            (folder.join("tracks-1.3m-all.mcap"), Extra::LogAndCamera),
        ]
    };
    for (file, extra) in &files {
        if !file.exists() {
            let started = Instant::now();
            let written = write(file, *extra)?;
            println!(
                "wrote {written} messages to {}, {:.1} MB, in {:.1} s",
                file.display(),
                std::fs::metadata(file)?.len() as f64 / 1e6,
                started.elapsed().as_secs_f64()
            );
        }
    }

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    for (file, extra) in files {
        runtime.block_on(measure(&file, extra))?;
    }
    Ok(())
}

async fn measure(file: &Path, extra: Extra) -> Result<(), Failed> {
    println!("\n{}", file.display());
    let sources = Sources::new(Arc::new(Engine::new(16)))?;
    let started = Instant::now();
    sources.open_files(vec![file.display().to_string()]).await?;
    println!("opened by its summary in {:.1} ms", ms(started));
    let viewer = sources.viewer();
    let ask = |body: Value| {
        let viewer = &viewer;
        async move {
            let started = Instant::now();
            let (_, answer) = viewer.ask("timeline", "timeline", body).await?;
            Ok::<_, Failed>((ms(started), answer))
        }
    };

    let (first, answer) = ask(json!({"what": "tracks"})).await?;
    let Answer::Json(listing) = answer else {
        return Err("the tracks came as bytes".into());
    };
    let tracks = listing["tracks"].as_array().cloned().unwrap_or_default();
    let topics: Vec<String> = tracks
        .iter()
        .filter_map(|t| t["topic"].as_str().map(str::to_owned))
        .collect();
    let messages: u64 = tracks.iter().filter_map(|t| t["count"].as_u64()).sum();
    let gaps: u64 = tracks.iter().filter_map(|t| t["gaps"].as_u64()).sum();
    println!(
        "tracks first asked: {first:.1} ms ({} topics, {messages} messages, {gaps} gaps, summarised: {}; reading the times took {:.1} ms)",
        topics.len(),
        listing["coarse"],
        listing["took_ms"].as_f64().unwrap_or(0.0),
    );
    let (again, _) = ask(json!({"what": "tracks"})).await?;
    println!("tracks asked again: {again:.2} ms");

    let seconds = if extra == Extra::Large {
        LARGE_SECONDS
    } else {
        SECONDS
    };
    let length = seconds * 1_000_000_000;
    let middle = START_NS + length / 2;
    for (name, from, to) in [
        ("whole recording", START_NS, START_NS + length),
        ("10 s", middle, middle + 10_000_000_000),
        ("100 ms", middle, middle + 100_000_000),
    ] {
        let mut took = Vec::new();
        let mut bytes = 0;
        for _ in 0..20 {
            let (t, answer) = ask(json!({
                "what": "density", "from_ns": from.to_string(), "to_ns": to.to_string(),
                "columns": 2400, "topics": topics,
            }))
            .await?;
            took.push(t);
            if let Answer::Binary(b) = answer {
                bytes = b.len();
            }
        }
        took.sort_by(f64::total_cmp);
        println!(
            "counts of {} tracks × 2400 columns, {name}: median {:.2} ms, worst {:.2} ms, {:.0} KB",
            topics.len(),
            took[took.len() / 2],
            took[took.len() - 1],
            bytes as f64 / 1e3
        );
    }

    if extra == Extra::LogAndCamera {
        let started = Instant::now();
        loop {
            let (_, answer) = ask(json!({
                "what": "density", "from_ns": START_NS.to_string(),
                "to_ns": (START_NS + length).to_string(), "columns": 2400, "topics": ["/rosout"],
            }))
            .await?;
            let Answer::Binary(b) = answer else { break };
            if u32::from_le_bytes([b[40], b[41], b[42], b[43]]) & 2 == 0 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        println!(
            "the log's levels read in {:.1} ms (more, since the first counts asked)",
            ms(started)
        );
        let slots: Vec<String> = (0..40)
            .map(|i| (START_NS + i * length / 40).to_string())
            .collect();
        // Twelve are made an answer, so making them takes several; kept, one.
        for round in ["made", "kept"] {
            let started = Instant::now();
            let mut asks = 0;
            let mut sent = 0;
            loop {
                asks += 1;
                let before = sent;
                let (_, answer) = ask(json!({
                    "what": "film", "topic": "/camera", "times_ns": slots, "height": 44,
                    "have": [],
                }))
                .await?;
                let Answer::Binary(b) = answer else { break };
                sent = u32::from_le_bytes([b[8], b[9], b[10], b[11]]);
                // Done once an answer makes nothing new.
                if sent == before || asks >= 10 {
                    break;
                }
            }
            println!(
                "a filmstrip of 40 pictures 44 px tall, {round}: {:.1} ms in {asks} answers ({sent} sent in the last)",
                ms(started)
            );
        }
        let (t, _) = ask(json!({
            "what": "log_at", "topic": "/rosout", "from_ns": middle.to_string(),
            "to_ns": (middle + 300_000_000).to_string(),
        }))
        .await?;
        println!("the log under the pointer: {t:.2} ms");
    }
    Ok(())
}

fn ms(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1e3
}

/// What a recording holds beside its steady topics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Extra {
    None,
    LogAndCamera,
    Large,
}

/// `rosgraph_msgs/Log` as ROS 1 defines it.
const ROS1_LOG: &str = "byte DEBUG=1\nbyte INFO=2\nbyte WARN=4\nbyte ERROR=8\nbyte FATAL=16\n\
    Header header\nbyte level\nstring name\nstring msg\nstring file\nstring function\n\
    uint32 line\nstring[] topics\n\
    ================================================================================\n\
    MSG: std_msgs/Header\nuint32 seq\ntime stamp\nstring frame_id\n";
/// `sensor_msgs/CompressedImage` as ROS 1 defines it.
const ROS1_COMPRESSED: &str = "Header header\nstring format\nuint8[] data\n\
    ================================================================================\n\
    MSG: std_msgs/Header\nuint32 seq\ntime stamp\nstring frame_id\n";

/// A ROS 1 string or byte array: its length, then its bytes.
fn ros1_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&u32::try_from(bytes.len()).unwrap_or(u32::MAX).to_le_bytes());
    out.extend_from_slice(bytes);
}

/// A ROS 1 header stamped `t`.
fn ros1_header(out: &mut Vec<u8>, t: u64) {
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&u32::try_from(t / 1_000_000_000).unwrap_or(0).to_le_bytes());
    out.extend_from_slice(&u32::try_from(t % 1_000_000_000).unwrap_or(0).to_le_bytes());
    ros1_bytes(out, b"");
}

/// Ten PNGs of 320 × 180, each a gradient of its own colour.
fn pictures() -> Result<Vec<Vec<u8>>, Failed> {
    (0..10u8)
        .map(|k| {
            let picture = image::RgbImage::from_fn(320, 180, |x, y| {
                image::Rgb([
                    k.wrapping_mul(25),
                    u8::try_from(x * 255 / 320).unwrap_or(0),
                    u8::try_from(y * 255 / 180).unwrap_or(0),
                ])
            });
            let mut png = Vec::new();
            picture.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)?;
            Ok(png)
        })
        .collect()
}

/// Writes the recording: every topic steady at its rate, each quiet once, for between
/// one and three seconds, at a place of its own; and what `extra` asks for. Written a
/// second at a time, so even the large one needs little memory.
fn write(file: &Path, extra: Extra) -> Result<u64, Failed> {
    let out = std::io::BufWriter::new(std::fs::File::create(file)?);
    let mut writer = mcap::Writer::new(out)?;
    let schema = writer.add_schema(
        "bench/Sample",
        "jsonschema",
        br#"{"type":"object","properties":{"v":{"type":"number"}}}"#,
    )?;
    let (rates, seconds) = if extra == Extra::Large {
        (LARGE_RATES, LARGE_SECONDS)
    } else {
        (RATES, SECONDS)
    };
    let mut topics = Vec::new();
    for &(rate, count) in rates {
        for i in 0..count {
            let name = format!("/bench/{rate}hz/{i}");
            let channel = writer.add_channel(schema, &name, "json", &BTreeMap::new())?;
            let n = topics.len() as u64;
            let quiet_from = START_NS + (20 + n * 8) * 1_000_000_000;
            let quiet_to = quiet_from + (1 + n % 3) * 1_000_000_000;
            topics.push((channel, u64::from(rate), quiet_from, quiet_to));
        }
    }
    let (log, camera) = if extra == Extra::LogAndCamera {
        let log = writer.add_schema("rosgraph_msgs/Log", "ros1msg", ROS1_LOG.as_bytes())?;
        let log = writer.add_channel(log, "/rosout", "ros1", &BTreeMap::new())?;
        let camera = writer.add_schema(
            "sensor_msgs/CompressedImage",
            "ros1msg",
            ROS1_COMPRESSED.as_bytes(),
        )?;
        let camera = writer.add_channel(camera, "/camera", "ros1", &BTreeMap::new())?;
        (Some(log), Some(camera))
    } else {
        (None, None)
    };
    let pngs = if camera.is_some() {
        pictures()?
    } else {
        Vec::new()
    };
    let data = br#"{"v":1.0}"#;
    let mut written = 0u64;
    let mut sequence = 0u32;
    for second in 0..seconds {
        let from = START_NS + second * 1_000_000_000;
        let to = from + 1_000_000_000;
        // This second's messages, merged, so the file is written in log-time order.
        let mut all: Vec<(u64, u16)> = Vec::new();
        for &(channel, rate, quiet_from, quiet_to) in &topics {
            let period = 1_000_000_000 / rate;
            let mut t = from;
            while t < to {
                if !(quiet_from..quiet_to).contains(&t) {
                    all.push((t, channel));
                }
                t += period;
            }
        }
        if let (Some(log), Some(camera)) = (log, camera) {
            all.extend((0..10).map(|i| (from + i * 100_000_000 + 1, log)));
            all.extend((0..5).map(|i| (from + i * 200_000_000 + 2, camera)));
        }
        all.sort_unstable();
        for (t, channel) in all {
            let message: Vec<u8> = if Some(channel) == log {
                // Mostly info, a warning every two seconds, an error every ten.
                let level: u8 = if t % 10_000_000_000 < 100_000_000 {
                    8
                } else if t % 2_000_000_000 < 100_000_000 {
                    4
                } else {
                    2
                };
                let mut out = Vec::new();
                ros1_header(&mut out, t);
                out.push(level);
                ros1_bytes(&mut out, b"/bench");
                ros1_bytes(&mut out, format!("step at {t}").as_bytes());
                ros1_bytes(&mut out, b"bench.rs");
                ros1_bytes(&mut out, b"write");
                out.extend_from_slice(&1u32.to_le_bytes());
                out.extend_from_slice(&0u32.to_le_bytes());
                out
            } else if Some(channel) == camera {
                let mut out = Vec::new();
                ros1_header(&mut out, t);
                ros1_bytes(&mut out, b"png");
                let k = usize::try_from(t / 200_000_000 % 10).unwrap_or(0);
                ros1_bytes(&mut out, &pngs[k]);
                out
            } else {
                data.to_vec()
            };
            writer.write_to_known_channel(
                &mcap::records::MessageHeader {
                    channel_id: channel,
                    sequence,
                    log_time: t,
                    publish_time: t,
                },
                &message,
            )?;
            sequence = sequence.wrapping_add(1);
            written += 1;
        }
    }
    writer.finish()?;
    Ok(written)
}
