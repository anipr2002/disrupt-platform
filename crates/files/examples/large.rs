//! Measures what a large MCAP file costs to open and to read from by its index, against
//! reading it through in order:
//!
//! ```sh
//! scripts/agents/slot.sh heavy -- cargo run --release -p disrupt-files --example large -- <folder> [gigabytes] [one]
//! ```
//!
//! Writes `<folder>/large.mcap` the first time, about `gigabytes` (default 3) on disk: a
//! robot's recording of a camera, a lidar, an IMU, transforms, odometry and thirty slow
//! diagnostics topics, in zstd chunks of the `mcap` crate's default size, of bytes that
//! compress about two to one. Then times, each the median of five
//! runs with the file in the page cache: listing its topics, reading one small topic over
//! ten seconds and over the whole file, the camera over one second, the latest message on
//! every topic halfway through; the `mcap` crate's linear reader going through the whole
//! file for one topic, as a reader with no index must; and opening a copy (an APFS clone)
//! whose summary is cut off. Reads decompress chunks on every core, reading ahead by the
//! default budget; with `one` after the size, they read one chunk at a time on the calling
//! thread instead, and the rest is left out. To compare the memory each way holds, run the
//! built example under `/usr/bin/time -l` once each way, after the file is written. Delete
//! the folder afterwards: the file is gigabytes.

use std::collections::BTreeMap;
use std::error::Error;
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek};
use std::path::Path;
use std::time::{Duration, Instant};

use disrupt_files::{READ_AHEAD, Recording, Topics};
use mcap::records::MessageHeader;
use mcap::sans_io::{SummaryReadEvent, SummaryReader};
use mcap::{Compression, WriteOptions, Writer};

const T0: u64 = 1_700_000_000_000_000_000;
const SECOND: u64 = 1_000_000_000;
/// Everything is logged on a clock of this many ticks a second, the IMU's rate.
const TICKS: u64 = 400;
const RUNS: usize = 5;

struct Topic {
    name: String,
    hz: u64,
    bytes: usize,
}

fn topics() -> Vec<Topic> {
    let mut topics = vec![
        Topic {
            name: "/camera/image_raw".into(),
            hz: 20,
            bytes: 1_200_000,
        },
        Topic {
            name: "/lidar/points".into(),
            hz: 10,
            bytes: 230_000,
        },
        Topic {
            name: "/imu".into(),
            hz: 400,
            bytes: 120,
        },
        Topic {
            name: "/tf".into(),
            hz: 100,
            bytes: 200,
        },
        Topic {
            name: "/odom".into(),
            hz: 50,
            bytes: 700,
        },
    ];
    for i in 0..30 {
        topics.push(Topic {
            name: format!("/diagnostics/{i:02}"),
            hz: 1,
            bytes: 500,
        });
    }
    topics
}

/// Bytes that zstd compresses about two to one, with work to do on both halves: runs of
/// sixteen bytes alternate between noise and a pattern that repeats.
fn fill(buf: &mut [u8], seed: &mut u64) {
    for (i, byte) in buf.iter_mut().enumerate() {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *byte = if (i / 16) % 2 == 0 {
            *seed as u8
        } else {
            (i % 251) as u8
        };
    }
}

fn write(path: &Path, gigabytes: f64) -> Result<(), Box<dyn Error>> {
    let target = (gigabytes * 1e9) as u64;
    let file = BufWriter::with_capacity(1 << 20, File::create(path)?);
    let mut writer = Writer::with_options(
        file,
        WriteOptions::new()
            .compression(Some(Compression::Zstd))
            .compression_level(1),
    )?;
    let topics = topics();
    let schema = writer.add_schema("Blob", "jsonschema", br#"{"type":"object"}"#)?;
    let mut channels = Vec::new();
    for topic in &topics {
        channels.push(writer.add_channel(schema, &topic.name, "json", &BTreeMap::new())?);
    }
    let mut seed = 0x9e37_79b9_7f4a_7c15;
    let mut buf = vec![0; topics.iter().map(|t| t.bytes).max().unwrap_or(0)];
    let mut tick = 0u64;
    loop {
        for (topic, &channel) in topics.iter().zip(&channels) {
            if !tick.is_multiple_of(TICKS / topic.hz) {
                continue;
            }
            let t = T0 + tick * SECOND / TICKS;
            fill(&mut buf[..topic.bytes], &mut seed);
            writer.write_to_known_channel(
                &MessageHeader {
                    channel_id: channel,
                    sequence: 0,
                    log_time: t,
                    publish_time: t,
                },
                &buf[..topic.bytes],
            )?;
        }
        tick += 1;
        if tick.is_multiple_of(TICKS) && std::fs::metadata(path)?.len() >= target {
            break;
        }
    }
    writer.finish()?;
    Ok(())
}

/// The median time of `RUNS` runs of `f`, and what the last one returned.
fn median<T>(
    mut f: impl FnMut() -> Result<T, Box<dyn Error>>,
) -> Result<(Duration, T), Box<dyn Error>> {
    let mut times = Vec::new();
    let mut last = None;
    for _ in 0..RUNS {
        let started = Instant::now();
        last = Some(f()?);
        times.push(started.elapsed());
    }
    times.sort();
    Ok((times[RUNS / 2], last.ok_or("no runs")?))
}

/// A chunk: the log times of its first and last messages, its stored and plain sizes,
/// and the channels it holds.
struct Span {
    start: u64,
    end: u64,
    stored: u64,
    plain: u64,
    channels: Vec<u16>,
}

/// What the `mcap` crate reads of the file's summary, to say how many chunks a query had
/// to read: its chunks, the channel id of each topic, and the summary section's length.
struct Index {
    chunks: Vec<Span>,
    ids: BTreeMap<String, u16>,
    summary_len: u64,
}

fn read_index(path: &Path) -> Result<Index, Box<dyn Error>> {
    let mut file = File::open(path)?;
    let mut reader = SummaryReader::new();
    while let Some(event) = reader.next_event() {
        match event? {
            SummaryReadEvent::ReadRequest(n) => {
                let read = file.read(reader.insert(n))?;
                reader.notify_read(read);
            }
            SummaryReadEvent::SeekRequest(to) => reader.notify_seeked(file.seek(to)?),
        }
    }
    let summary = reader.finish().ok_or("no summary")?;
    let mut footer = [0; 8];
    file.seek(std::io::SeekFrom::End(-37 + 9))?;
    file.read_exact(&mut footer)?;
    let summary_len = std::fs::metadata(path)?.len() - u64::from_le_bytes(footer);
    let spans = summary
        .chunk_indexes
        .iter()
        .map(|c| Span {
            start: c.message_start_time,
            end: c.message_end_time,
            stored: c.compressed_size,
            plain: c.uncompressed_size,
            channels: c.message_index_offsets.keys().copied().collect(),
        })
        .collect();
    let ids = summary
        .channels
        .values()
        .map(|c| (c.topic.clone(), c.id))
        .collect();
    Ok(Index {
        chunks: spans,
        ids,
        summary_len,
    })
}

fn ms(d: Duration) -> String {
    format!("{:.2} ms", d.as_secs_f64() * 1e3)
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let folder = args
        .next()
        .ok_or("usage: large <folder> [gigabytes] [one]")?;
    let gigabytes: f64 = args.next().map_or(Ok(3.0), |g| g.parse())?;
    let one_at_a_time = args.next().is_some_and(|a| a == "one");
    let read_ahead = if one_at_a_time { 0 } else { READ_AHEAD };
    let path = Path::new(&folder).join("large.mcap");
    if !path.exists() {
        std::fs::create_dir_all(&folder)?;
        let started = Instant::now();
        write(&path, gigabytes)?;
        println!(
            "wrote {} in {:.1} s",
            path.display(),
            started.elapsed().as_secs_f64()
        );
    }
    let size = std::fs::metadata(&path)?.len();
    let Index {
        chunks,
        ids,
        summary_len,
    } = read_index(&path)?;

    let (open, recording) = median(|| Ok(Recording::open(&path)?))?;
    let summary = recording.summary();
    let time = summary.time.clone().ok_or("no messages")?;
    let length = (time.end() - time.start()) as f64 / 1e9;
    println!(
        "file: {:.2} GB ({:.2} GB of chunks decompressed), {} chunks, {} topics, {} messages over {length:.0} s, summary {:.0} kB",
        size as f64 / 1e9,
        chunks.iter().map(|c| c.plain).sum::<u64>() as f64 / 1e9,
        chunks.len(),
        summary.topics().len(),
        summary.message_count.unwrap_or(0),
        summary_len as f64 / 1e3,
    );
    println!("open, listing topics, counts and time range: {}", ms(open));
    println!(
        "reading {}",
        if one_at_a_time {
            "one chunk at a time".to_owned()
        } else {
            format!("ahead on every core, by up to {} MiB", read_ahead >> 20)
        }
    );

    let middle = time.start() + (time.end() - time.start()) / 2;
    let reads = [
        ("/imu", middle, middle + 10 * SECOND, "/imu over 10 s"),
        (
            "/imu",
            *time.start(),
            *time.end(),
            "/imu over the whole file",
        ),
        (
            "/camera/image_raw",
            middle,
            middle + SECOND,
            "/camera/image_raw over 1 s",
        ),
        (
            "/diagnostics/07",
            *time.start(),
            *time.end(),
            "/diagnostics/07 over the whole file",
        ),
    ];
    for (topic, from, to, what) in reads {
        let topics = Topics::only([topic]);
        let (took, (count, bytes)) = median(|| {
            let mut count = 0u64;
            let mut bytes = 0u64;
            for message in recording
                .messages(&topics, from..=to)
                .read_ahead(read_ahead)
            {
                count += 1;
                bytes += message?.data.len() as u64;
            }
            Ok((count, bytes))
        })?;
        let id = ids.get(topic).ok_or("no such topic")?;
        let touched: Vec<_> = chunks
            .iter()
            .filter(|c| c.start <= to && c.end >= from && c.channels.contains(id))
            .collect();
        println!(
            "{what}: {count} messages, {:.1} MB, in {} (chunks read: {} of {}, {:.0} MB stored, {:.0} MB decompressed)",
            bytes as f64 / 1e6,
            ms(took),
            touched.len(),
            chunks.len(),
            touched.iter().map(|c| c.stored).sum::<u64>() as f64 / 1e6,
            touched.iter().map(|c| c.plain).sum::<u64>() as f64 / 1e6,
        );
    }

    if one_at_a_time {
        return Ok(());
    }
    let (took, latest) = median(|| Ok(recording.latest(&Topics::All, middle)?))?;
    println!(
        "latest on every topic halfway through: {} messages in {}",
        latest.len(),
        ms(took)
    );

    let started = Instant::now();
    let mut count = 0u64;
    for message in
        mcap::io::MessageReader::new(BufReader::with_capacity(1 << 20, File::open(&path)?))
    {
        if message?.channel.topic == "/imu" {
            count += 1;
        }
    }
    println!(
        "the mcap crate's linear reader, /imu over the whole file: {count} messages in {}",
        ms(started.elapsed())
    );

    let cut = Path::new(&folder).join("cut.mcap");
    let _ = std::fs::remove_file(&cut);
    let cloned = std::process::Command::new("cp")
        .args(["-c"])
        .arg(&path)
        .arg(&cut)
        .status()?;
    if !cloned.success() {
        return Err("could not clone the file".into());
    }
    std::fs::OpenOptions::new()
        .write(true)
        .open(&cut)?
        .set_len(size - 100)?;
    let started = Instant::now();
    let opened = Recording::open(&cut)?;
    let took = started.elapsed();
    let through = &opened.summary().read_through;
    println!(
        "open with its summary cut off: {} ({:.1} GB/s), {:?}",
        ms(took),
        size as f64 / 1e9 / took.as_secs_f64(),
        through
            .iter()
            .map(|r| r.why.to_string())
            .collect::<Vec<_>>()
    );
    std::fs::remove_file(&cut)?;
    Ok(())
}
