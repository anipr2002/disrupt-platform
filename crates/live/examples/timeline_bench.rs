//! How long the timeline takes to open a large recording's tracks, and to answer each
//! view of them, through the timeline processor as the app asks it.
//!
//! Writes, once, a recording of 34 topics at rates from 10 Hz to 1 kHz over five
//! minutes, about 1.3 million messages, each topic quiet once for a while; then opens
//! it, asks for the tracks (the first ask reads every message's time from the file's
//! message indexes, and finds the gaps), and asks for counts of every track across
//! 2,400 columns (an 800-pixel view with a view either side) over the whole recording
//! and zoomed in.
//!
//! ```text
//! cargo run --release -p disrupt-live --example timeline_bench -- [folder]
//! ```
//!
//! The recording is left in the folder (`target/timeline-bench` unless given) for the
//! app to open; delete it when done.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use disrupt_engine::Engine;
use disrupt_live::Sources;
use disrupt_live::processor::Answer;
use serde_json::json;

/// Topics by rate: how many of each.
const RATES: &[(u32, usize)] = &[(1000, 2), (200, 4), (100, 8), (50, 10), (30, 6), (10, 4)];
const SECONDS: u64 = 300;
/// When the recording starts: a clock time, as a robot's would be.
const START_NS: u64 = 1_764_500_000_000_000_000;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let folder = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "target/timeline-bench".into()),
    );
    std::fs::create_dir_all(&folder)?;
    let file = folder.join("tracks-1.3m.mcap");
    if !file.exists() {
        let started = Instant::now();
        let written = write(&file)?;
        println!(
            "wrote {} messages on {} topics, {:.1} MB, in {:.1} s",
            written,
            RATES.iter().map(|(_, n)| n).sum::<usize>(),
            std::fs::metadata(&file)?.len() as f64 / 1e6,
            started.elapsed().as_secs_f64()
        );
    }

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let sources = Sources::new(Arc::new(Engine::new(16)))?;
        let started = Instant::now();
        sources
            .open_files(vec![file.display().to_string()])
            .await?;
        println!("opened by its summary in {:.1} ms", ms(started));
        let viewer = sources.viewer();

        let started = Instant::now();
        let (_, answer) = viewer
            .ask("timeline", "timeline", json!({"what": "tracks"}))
            .await?;
        let first = ms(started);
        let Answer::Json(listing) = answer else {
            return Err("the tracks came as bytes".into());
        };
        let topics: Vec<String> = listing["tracks"]
            .as_array()
            .map(|tracks| {
                tracks
                    .iter()
                    .filter_map(|t| t["topic"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        let messages: u64 = listing["tracks"]
            .as_array()
            .map(|t| t.iter().filter_map(|t| t["count"].as_u64()).sum())
            .unwrap_or(0);
        let gaps: u64 = listing["tracks"]
            .as_array()
            .map(|t| t.iter().filter_map(|t| t["gaps"].as_u64()).sum())
            .unwrap_or(0);
        println!(
            "tracks first asked: {first:.1} ms ({} topics, {messages} messages, {gaps} gaps; reading the times took {:.1} ms)",
            topics.len(),
            listing["took_ms"].as_f64().unwrap_or(0.0),
        );
        let started = Instant::now();
        viewer
            .ask("timeline", "timeline", json!({"what": "tracks"}))
            .await?;
        println!("tracks asked again: {:.2} ms", ms(started));

        let length = SECONDS * 1_000_000_000;
        for (name, from, to) in [
            ("whole recording", START_NS, START_NS + length),
            ("10 s", START_NS + length / 2, START_NS + length / 2 + 10_000_000_000),
            ("100 ms", START_NS + length / 2, START_NS + length / 2 + 100_000_000),
        ] {
            let mut took = Vec::new();
            let mut bytes = 0;
            for _ in 0..50 {
                let started = Instant::now();
                let (_, answer) = viewer
                    .ask(
                        "timeline",
                        "timeline",
                        json!({
                            "what": "density",
                            "from_ns": from.to_string(),
                            "to_ns": to.to_string(),
                            "columns": 2400,
                            "topics": topics,
                        }),
                    )
                    .await?;
                took.push(ms(started));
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
        Ok::<_, Box<dyn std::error::Error>>(())
    })?;
    Ok(())
}

fn ms(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1e3
}

/// Writes the recording: every topic steady at its rate, each quiet once, for between
/// one and three seconds, at a place of its own.
fn write(file: &Path) -> Result<u64, Box<dyn std::error::Error>> {
    let out = std::io::BufWriter::new(std::fs::File::create(file)?);
    let mut writer = mcap::Writer::new(out)?;
    let schema = writer.add_schema("bench/Sample", "jsonschema", br#"{"type":"object"}"#)?;
    let mut topics = Vec::new();
    for &(rate, count) in RATES {
        for i in 0..count {
            let name = format!("/bench/{rate}hz/{i}");
            let channel = writer.add_channel(schema, &name, "json", &BTreeMap::new())?;
            let n = topics.len() as u64;
            let quiet_from = START_NS + (20 + n * 8) * 1_000_000_000;
            let quiet_to = quiet_from + (1 + n % 3) * 1_000_000_000;
            topics.push((channel, u64::from(rate), quiet_from, quiet_to));
        }
    }
    // Every message's time, merged, so the file is written in log-time order.
    let mut all: Vec<(u64, u16)> = Vec::new();
    for &(channel, rate, quiet_from, quiet_to) in &topics {
        let period = 1_000_000_000 / rate;
        let mut t = START_NS;
        while t < START_NS + SECONDS * 1_000_000_000 {
            if !(quiet_from..quiet_to).contains(&t) {
                all.push((t, channel));
            }
            t += period;
        }
    }
    all.sort_unstable();
    let data = br#"{"v":1.0}"#;
    for (sequence, &(t, channel)) in all.iter().enumerate() {
        writer.write_to_known_channel(
            &mcap::records::MessageHeader {
                channel_id: channel,
                sequence: u32::try_from(sequence)?,
                log_time: t,
                publish_time: t,
            },
            data,
        )?;
    }
    writer.finish()?;
    Ok(all.len() as u64)
}
