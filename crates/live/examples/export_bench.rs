//! How fast a range of a large recording is exported to a new MCAP file, against simply
//! copying the same share of the file's bytes, which is as fast as an export could be.
//!
//! Writes a recording of about `gigabytes` (1 unless given) as the recorder writes one
//! (zstd chunks of 1 MiB): a camera's pictures at 30 Hz (100 kB, half of it noise), a
//! point cloud at 10 Hz (300 kB, likewise) and twenty small topics at 100 Hz, so it
//! compresses about as a robot's recording does. Then exports a tenth of it from its
//! middle with every topic, and the same tenth with one small topic, and copies a tenth of
//! the file's bytes.
//!
//! ```text
//! scripts/agents/slot.sh heavy -- cargo run --release -p disrupt-live --example export_bench -- <folder> [gigabytes]
//! ```
//!
//! Delete the folder after.

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::Instant;

use disrupt_files::Source;
use disrupt_live::export::{self, Export, Held, Progress};

type Failed = Box<dyn std::error::Error>;

const S: u64 = 1_000_000_000;
const T0: u64 = 1_764_000_000 * S;

fn main() -> Result<(), Failed> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let folder = Path::new(args.first().ok_or("give a folder to write into")?);
    let gigabytes: f64 = args.get(1).map_or(Ok(1.0), |g| g.parse())?;
    std::fs::create_dir_all(folder)?;
    let file = folder.join("large.mcap");

    let started = Instant::now();
    let (seconds, messages) = write(&file, (gigabytes * 1e9) as u64)?;
    let size = std::fs::metadata(&file)?.len();
    println!(
        "wrote {:.2} GB, {messages} messages over {seconds} s, in {:.1} s",
        size as f64 / 1e9,
        started.elapsed().as_secs_f64()
    );

    let opened = Instant::now();
    let source = Source::open([&file])?;
    println!("opened by its index in {:.1} ms", ms(opened));
    let channels = source.recordings()[0]
        .summary()
        .channels
        .iter()
        .map(|c| std::sync::Arc::clone(&c.channel))
        .collect();
    let held = Held {
        source: &source,
        channels,
        records: Vec::new(),
        kept: Vec::new(),
        originals: vec![file.clone()],
    };
    let from = T0 + seconds * S * 45 / 100;
    let to = T0 + seconds * S * 55 / 100;

    for (name, topics) in [
        ("every topic", None),
        ("one small topic", Some(["/small/0".to_owned()].into())),
    ] {
        let to_file = folder.join("copy.mcap");
        let _ = std::fs::remove_file(&to_file);
        let progress = Progress::default();
        let started = Instant::now();
        let done = export::write(
            &held,
            &Export {
                path: to_file.clone(),
                range: from..=to,
                topics,
                replace: true,
            },
            &progress,
        )?;
        let took = started.elapsed().as_secs_f64();
        println!(
            "exported a tenth, {name}: {} messages, {:.1} MB of messages, {:.1} MB file, in {:.3} s: {:.0} MB/s of file written, {:.0} MB/s of messages",
            done.messages,
            done.bytes as f64 / 1e6,
            done.file_bytes as f64 / 1e6,
            took,
            done.file_bytes as f64 / 1e6 / took,
            done.bytes as f64 / 1e6 / took,
        );
    }

    // The floor: a tenth of the file's bytes read and written, as copying chunks would.
    let share = size / 10;
    let started = Instant::now();
    let mut input = std::fs::File::open(&file)?;
    input.seek(SeekFrom::Start(size * 45 / 100))?;
    let mut output = std::fs::File::create(folder.join("bytes.bin"))?;
    let mut buffer = vec![0u8; 8 << 20];
    let mut left = share;
    while left > 0 {
        let n = input.read(&mut buffer[..(left.min(8 << 20)) as usize])?;
        if n == 0 {
            break;
        }
        output.write_all(&buffer[..n])?;
        left -= n as u64;
    }
    output.sync_all()?;
    let took = started.elapsed().as_secs_f64();
    println!(
        "copied a tenth of the file's bytes ({:.1} MB) in {:.3} s: {:.0} MB/s",
        share as f64 / 1e6,
        took,
        share as f64 / 1e6 / took
    );
    Ok(())
}

fn ms(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1e3
}

/// A cheap stream of noise, so the pictures and clouds do not compress to nothing.
struct Noise(u64);

impl Noise {
    fn fill(&mut self, out: &mut [u8]) {
        for chunk in out.chunks_mut(8) {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            let bytes = self.0.to_le_bytes();
            chunk.copy_from_slice(&bytes[..chunk.len()]);
        }
    }
}

/// Writes the recording until it holds about `bytes`; says how many seconds and
/// messages it holds.
fn write(file: &Path, bytes: u64) -> Result<(u64, u64), Failed> {
    let out = std::io::BufWriter::new(std::fs::File::create(file)?);
    let mut writer = mcap::WriteOptions::new()
        .compression(Some(mcap::Compression::Zstd))
        .create(out)?;
    let raw = writer.add_schema("Raw", "jsonschema", br#"{"type":"object"}"#)?;
    let camera = writer.add_channel(raw, "/camera", "json", &BTreeMap::new())?;
    let cloud = writer.add_channel(raw, "/cloud", "json", &BTreeMap::new())?;
    let small: Vec<u16> = (0..20)
        .map(|i| writer.add_channel(raw, &format!("/small/{i}"), "json", &BTreeMap::new()))
        .collect::<Result<_, _>>()?;
    let mut noise = Noise(0x9E37_79B9_7F4A_7C15);
    let mut picture = vec![0u8; 100_000];
    let mut points = vec![0u8; 300_000];
    let mut messages = 0u64;
    let mut written = 0u64;
    let mut second = 0u64;
    while written < bytes {
        for tick in 0..100u64 {
            let t = T0 + second * S + tick * S / 100;
            let mut put = |channel_id: u16, data: &[u8]| -> Result<(), Failed> {
                writer.write_to_known_channel(
                    &mcap::records::MessageHeader {
                        channel_id,
                        sequence: 0,
                        log_time: t,
                        publish_time: t,
                    },
                    data,
                )?;
                Ok(())
            };
            if tick % 3 == 0 && tick < 90 {
                noise.fill(&mut picture[..50_000]);
                put(camera, &picture)?;
                messages += 1;
            }
            if tick % 10 == 0 {
                noise.fill(&mut points[..150_000]);
                put(cloud, &points)?;
                messages += 1;
            }
            for (i, &channel) in small.iter().enumerate() {
                put(channel, format!(r#"{{"i":{i},"t":{t}}}"#).as_bytes())?;
                messages += 1;
            }
        }
        second += 1;
        // About half of each picture and cloud is noise, which zstd cannot shrink.
        written += 30 * 50_000 + 10 * 150_000 + 20 * 100 * 40;
    }
    writer.finish()?;
    Ok((second, messages))
}
