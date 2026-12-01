//! Measures reading an MCAP file over HTTP on a link limited to 20 Mbps, as F2 asks:
//!
//! ```sh
//! scripts/agents/slot.sh heavy -- cargo run --release -p disrupt-files --example remote -- <folder>
//! ```
//!
//! Writes `<folder>/remote.mcap` the first time: a minute of a robot that needs about
//! 12 Mbps to play at 1× (a compressed camera of 50 kB at 20 Hz, a lidar of 100 kB at
//! 5 Hz, an IMU at 400 Hz), in zstd chunks of bytes that do not compress. Serves it from
//! this computer's loopback at 20 Mbps in all, shared by every connection, each answer
//! 20 ms late as over a real link, and times: opening it; ten seconds of every topic
//! through one reader; the same ten seconds of each topic through a reader of its own,
//! all at once, as a player with a reader per topic does; the latest message on every
//! topic halfway through; and every message's time, as a timeline's first tracks need,
//! from this server, which answers several ranges in one request as nginx does, and
//! from one that sends the whole file when asked for several, as S3 does. Delete the
//! folder afterwards.

use std::collections::BTreeMap;
use std::error::Error;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use disrupt_files::{Http, Recording, Topics};
use mcap::records::MessageHeader;
use mcap::{Compression, WriteOptions, Writer};

const T0: u64 = 1_700_000_000_000_000_000;
const SECOND: u64 = 1_000_000_000;
/// The link: 20 Mbps, and how late each answer starts.
const BYTES_PER_SECOND: f64 = 20e6 / 8.0;
const LATENCY: Duration = Duration::from_millis(20);
const TOPICS: [(&str, u64, usize); 3] = [
    ("/camera/compressed", 20, 50_000),
    ("/lidar/points", 5, 100_000),
    ("/imu", 400, 120),
];

fn write(path: &Path) -> Result<(), Box<dyn Error>> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut writer = Writer::with_options(
        file,
        WriteOptions::new()
            .compression(Some(Compression::Zstd))
            .compression_level(1),
    )?;
    let schema = writer.add_schema("Blob", "jsonschema", b"{}")?;
    let mut channels = Vec::new();
    for (name, _, _) in TOPICS {
        channels.push(writer.add_channel(schema, name, "json", &BTreeMap::new())?);
    }
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    for tick in 0..60 * 400u64 {
        for ((_, hz, bytes), &channel) in TOPICS.iter().zip(&channels) {
            if !tick.is_multiple_of(400 / hz) {
                continue;
            }
            let data: Vec<u8> = (0..*bytes)
                .map(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    seed as u8
                })
                .collect();
            let time = T0 + tick * SECOND / 400;
            writer.write_to_known_channel(
                &MessageHeader {
                    channel_id: channel,
                    sequence: 0,
                    log_time: time,
                    publish_time: time,
                },
                &data,
            )?;
        }
    }
    writer.finish()?;
    Ok(())
}

/// The link's bandwidth, shared by every connection: when it is next free.
struct Link {
    free_at: Mutex<Instant>,
}

impl Link {
    /// Waits until `bytes` have had their turn on the link.
    fn send(&self, bytes: usize) {
        let done = {
            let mut free_at = self.free_at.lock().unwrap_or_else(|e| e.into_inner());
            let start = (*free_at).max(Instant::now());
            *free_at = start + Duration::from_secs_f64(bytes as f64 / BYTES_PER_SECOND);
            *free_at
        };
        std::thread::sleep(done.saturating_duration_since(Instant::now()));
    }
}

/// How many bytes the server has sent, and for how many requests.
type Sent = Arc<Mutex<(u64, u64)>>;

/// Serves `bytes` with `Range` over the link, each answer late by [`LATENCY`], several
/// ranges in one request as `multipart/byteranges` when `multi`, and otherwise by
/// sending the whole file; returns its URL and a count of what it sent.
fn serve(bytes: Arc<Vec<u8>>, multi: bool) -> Result<(String, Sent), Box<dyn Error>> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}/remote.mcap", listener.local_addr()?);
    let link = Arc::new(Link {
        free_at: Mutex::new(Instant::now()),
    });
    let sent = Arc::new(Mutex::new((0u64, 0u64)));
    let counted = sent.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (bytes, link, sent) = (bytes.clone(), link.clone(), counted.clone());
            std::thread::spawn(move || {
                let _ = connection(stream, &bytes, &link, &sent, multi);
            });
        }
    });
    Ok((url, sent))
}

fn connection(
    stream: TcpStream,
    bytes: &[u8],
    link: &Link,
    sent: &Mutex<(u64, u64)>,
    multi: bool,
) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut writer = stream;
    let len = bytes.len();
    loop {
        let mut ranges: Vec<(usize, usize)> = Vec::new();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line)? == 0 {
                return Ok(());
            }
            if line == "\r\n" {
                break;
            }
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                ranges = value
                    .trim()
                    .split(',')
                    .filter_map(|one| {
                        let (a, b) = one.split_once('-')?;
                        Some((a.parse().ok()?, b.parse::<usize>().ok()?.min(len - 1)))
                    })
                    .collect();
            }
        }
        std::thread::sleep(LATENCY);
        let mut body = Vec::new();
        let head = match ranges[..] {
            [(first, last)] => {
                body.extend_from_slice(&bytes[first..=last]);
                format!("206 Partial Content\r\nContent-Range: bytes {first}-{last}/{len}")
            }
            [_, _, ..] if multi => {
                for &(first, last) in &ranges {
                    body.extend(
                        format!(
                            "\r\n--B0UNDARY\r\nContent-Range: bytes {first}-{last}/{len}\r\n\r\n"
                        )
                        .into_bytes(),
                    );
                    body.extend_from_slice(&bytes[first..=last]);
                }
                body.extend(b"\r\n--B0UNDARY--\r\n");
                "206 Partial Content\r\nContent-Type: multipart/byteranges; boundary=B0UNDARY"
                    .into()
            }
            _ => {
                body.extend_from_slice(bytes);
                "200 OK".into()
            }
        };
        write!(
            writer,
            "HTTP/1.1 {head}\r\nContent-Length: {}\r\n\r\n",
            body.len()
        )?;
        {
            let mut sent = sent.lock().unwrap_or_else(|e| e.into_inner());
            sent.1 += 1;
        }
        for piece in body.chunks(16 << 10) {
            link.send(piece.len());
            writer.write_all(piece)?;
            sent.lock().unwrap_or_else(|e| e.into_inner()).0 += piece.len() as u64;
        }
        writer.flush()?;
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let folder = std::env::args().nth(1).ok_or("usage: remote <folder>")?;
    let path = Path::new(&folder).join("remote.mcap");
    if !path.exists() {
        std::fs::create_dir_all(&folder)?;
        write(&path)?;
    }
    let bytes = Arc::new(std::fs::read(&path)?);
    let per_second = bytes.len() as f64 / 60.0;
    println!(
        "file: {:.1} MB, a minute that needs {:.1} Mbps to play at 1x; link 20 Mbps, {} ms late",
        bytes.len() as f64 / 1e6,
        per_second * 8.0 / 1e6,
        LATENCY.as_millis()
    );
    let (url, sent) = serve(bytes.clone(), true)?;
    let reset = || *sent.lock().unwrap_or_else(|e| e.into_inner()) = (0, 0);
    let sent_mb = || sent.lock().unwrap_or_else(|e| e.into_inner()).0 as f64 / 1e6;

    let started = Instant::now();
    let recording = Arc::new(Recording::open_url(&url, &Http::default())?);
    println!(
        "open: {:.0} ms, {:.2} MB fetched",
        started.elapsed().as_secs_f64() * 1e3,
        sent_mb()
    );

    let (from, to) = (T0 + 20 * SECOND, T0 + 30 * SECOND);
    reset();
    let started = Instant::now();
    let mut count = 0;
    for message in recording.messages(&Topics::All, from..to) {
        message?;
        count += 1;
    }
    let took = started.elapsed().as_secs_f64();
    println!(
        "10 s of every topic through one reader: {count} messages in {took:.2} s, {:.1}x real time, {:.1} MB fetched at {:.1} Mbps",
        10.0 / took,
        sent_mb(),
        sent_mb() * 8.0 / took
    );

    // A fresh recording, so its cache holds nothing yet.
    let recording = Arc::new(Recording::open_url(&url, &Http::default())?);
    reset();
    let started = Instant::now();
    let readers: Vec<_> = TOPICS
        .iter()
        .map(|(topic, _, _)| {
            let recording = recording.clone();
            let topic = *topic;
            std::thread::spawn(move || {
                recording
                    .messages(&Topics::only([topic]), from..to)
                    .filter(Result::is_ok)
                    .count()
            })
        })
        .collect();
    let count: usize = readers.into_iter().map(|r| r.join().unwrap_or(0)).sum();
    let took = started.elapsed().as_secs_f64();
    println!(
        "10 s of each topic through a reader of its own, at once: {count} messages in {took:.2} s, {:.1}x real time, {:.1} MB fetched",
        10.0 / took,
        sent_mb()
    );

    reset();
    let started = Instant::now();
    let latest = recording.latest(&Topics::All, T0 + 45 * SECOND)?;
    println!(
        "latest on every topic at 45 s: {} messages in {:.0} ms, {:.1} MB fetched",
        latest.len(),
        started.elapsed().as_secs_f64() * 1e3,
        sent_mb()
    );

    let (s3, s3_sent) = serve(bytes, false)?;
    for (what, url, sent) in [
        ("a server that answers several ranges at once", &url, &sent),
        (
            "a server that sends the whole file for several",
            &s3,
            &s3_sent,
        ),
    ] {
        let recording = Recording::open_url(url, &Http::default())?;
        *sent.lock().unwrap_or_else(|e| e.into_inner()) = (0, 0);
        let started = Instant::now();
        let times = recording.times()?;
        let took = started.elapsed();
        let (bytes, requests) = *sent.lock().unwrap_or_else(|e| e.into_inner());
        println!(
            "every message's time from {what}: {} times in {:.0} ms, {:.2} MB sent for {requests} requests",
            times.values().map(Vec::len).sum::<usize>(),
            took.as_secs_f64() * 1e3,
            bytes as f64 / 1e6
        );
    }
    Ok(())
}
