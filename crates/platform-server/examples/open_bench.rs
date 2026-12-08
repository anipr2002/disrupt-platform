//! How long a recording takes to show its first tracks when opened from a platform
//! server, against the same file opened from disk: what the timeline needs first (the
//! summary, then every message's time), then the first second of one topic and of every
//! topic, each the median of five runs, with the bytes the server sent and the requests
//! it was sent counted by a proxy in between. Then the same from the server through a
//! link of 20 Mbps in all, each request 20 ms late, as `disrupt-files`' `remote` example
//! makes one: `BENCH_SLOW_RUNS` runs (1 unless set; 0 leaves it out).
//!
//! ```text
//! cargo run -p disrupt-platform-server --example open_bench -- <folder> [gigabytes]
//! ```
//!
//! With `BENCH_S3_ENDPOINT` (such as `http://127.0.0.1:9000`), `BENCH_S3_BUCKET` and
//! `AWS_ACCESS_KEY_ID` and `AWS_SECRET_ACCESS_KEY`, the server keeps the recording in that
//! S3-compatible bucket instead, each read of the server's link sent on to the store, both
//! reached through the 20 Mbps link: once with the message index object the link names,
//! and once without it, one range a request, as before it was kept.
//!
//! Writes an MCAP file of `gigabytes` (1 unless given) into `<folder>`: a camera of
//! 100 kB pictures that do not compress at 30 Hz and an IMU at 200 Hz, in the `mcap`
//! crate's default chunks, then uploads it to a server it starts on loopback with its
//! data in `<folder>/server`. Delete the folder after.

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "a benchmark")]

use std::collections::BTreeMap;
use std::io::{BufWriter, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use disrupt_files::{Http, Recording, Topics};
use disrupt_platform_api::{Client, UploadRequest};
use disrupt_platform_server::{Bucket, Config, DEFAULT_LINK_LIFETIME, S3, start};

const T0: u64 = 1_764_000_000_000_000_000;
const RUNS: usize = 5;
/// The slow link: 20 Mbps, and how late each request reaches the server.
const BYTES_PER_SECOND: f64 = 20e6 / 8.0;
const LATENCY: Duration = Duration::from_millis(20);

fn write(path: &Path, gigabytes: f64) {
    let file = BufWriter::with_capacity(8 << 20, std::fs::File::create(path).expect("file"));
    let mut writer = mcap::Writer::new(file).expect("writer");
    let camera_schema = writer
        .add_schema("foxglove.CompressedImage", "jsonschema", b"{}")
        .expect("schema");
    let imu_schema = writer
        .add_schema("sensor_msgs/Imu", "jsonschema", b"{}")
        .expect("schema");
    let camera = writer
        .add_channel(
            camera_schema,
            "/camera/image/compressed",
            "json",
            &BTreeMap::new(),
        )
        .expect("channel");
    let imu = writer
        .add_channel(imu_schema, "/imu", "json", &BTreeMap::new())
        .expect("channel");
    let mut picture = vec![0u8; 100_000];
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let target = (gigabytes * 1e9) as u64;
    let mut written = 0u64;
    let mut frame = 0u64;
    while written < target {
        // A picture every 33 ms, and an IMU reading every 5 ms between them.
        let at = T0 + frame * 33_333_333;
        for byte in &mut picture {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            *byte = seed as u8;
        }
        writer
            .write_to_known_channel(
                &mcap::records::MessageHeader {
                    channel_id: camera,
                    sequence: frame as u32,
                    log_time: at,
                    publish_time: at,
                },
                &picture,
            )
            .expect("written");
        for k in 0..7 {
            let t = at + k * 5_000_000;
            let reading = format!(r#"{{"ax":{},"ay":0.0,"az":9.81}}"#, (t as f64 * 1e-9).sin());
            writer
                .write_to_known_channel(
                    &mcap::records::MessageHeader {
                        channel_id: imu,
                        sequence: (frame * 7 + k) as u32,
                        log_time: t,
                        publish_time: t,
                    },
                    reading.as_bytes(),
                )
                .expect("written");
        }
        written += 100_000 + 7 * 40;
        frame += 1;
    }
    writer.finish().expect("finished");
}

/// A link's bandwidth, shared by every connection: when it is next free.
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

/// What went through a proxy.
#[derive(Default)]
struct Counts {
    /// Bytes sent back to the client.
    bytes: AtomicU64,
    /// Requests the client sent: the ends of their headers, since none has a body.
    requests: AtomicU64,
}

impl Counts {
    fn now(&self) -> (u64, u64) {
        (
            self.bytes.load(Ordering::Relaxed),
            self.requests.load(Ordering::Relaxed),
        )
    }
}

/// A TCP proxy on loopback to `target` that counts the requests sent through it and the
/// bytes sent back, through `link` when given, each request [`LATENCY`] late.
fn proxy(target: SocketAddr, link: Option<Arc<Link>>) -> (SocketAddr, Arc<Counts>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("proxy");
    let address = listener.local_addr().expect("address");
    let counts = Arc::new(Counts::default());
    let counted = Arc::clone(&counts);
    std::thread::spawn(move || {
        for client in listener.incoming().flatten() {
            let Ok(upstream) = TcpStream::connect(target) else {
                continue;
            };
            let _ = client.set_nodelay(true);
            let _ = upstream.set_nodelay(true);
            let (mut c_read, mut u_write) = (
                client.try_clone().expect("clone"),
                upstream.try_clone().expect("clone"),
            );
            let (asked, slow) = (Arc::clone(&counted), link.is_some());
            std::thread::spawn(move || {
                let mut buffer = vec![0u8; 1 << 16];
                // The last three bytes of the read before, for headers' ends split
                // across two reads.
                let mut tail: Vec<u8> = Vec::new();
                while let Ok(n) = c_read.read(&mut buffer) {
                    if n == 0 {
                        break;
                    }
                    if slow {
                        std::thread::sleep(LATENCY);
                    }
                    tail.extend_from_slice(&buffer[..n]);
                    let ends = tail.windows(4).filter(|w| w == b"\r\n\r\n").count();
                    asked.requests.fetch_add(ends as u64, Ordering::Relaxed);
                    let keep = tail.len().saturating_sub(3);
                    tail.drain(..keep);
                    if u_write.write_all(&buffer[..n]).is_err() {
                        break;
                    }
                }
            });
            let (mut u_read, mut c_write) = (upstream, client);
            let (sent, link) = (Arc::clone(&counted), link.clone());
            std::thread::spawn(move || {
                let mut buffer = vec![0u8; 16 << 10];
                while let Ok(n) = u_read.read(&mut buffer) {
                    if n == 0 {
                        break;
                    }
                    if let Some(link) = &link {
                        link.send(n);
                    }
                    if c_write.write_all(&buffer[..n]).is_err() {
                        break;
                    }
                    sent.bytes.fetch_add(n as u64, Ordering::Relaxed);
                }
            });
        }
    });
    (address, counts)
}

struct Measured {
    open: Duration,
    times: Duration,
    first: Duration,
    every: Duration,
    /// What the server sent and was sent for the first tracks, and for the reads after.
    tracks: (u64, u64),
    reads: (u64, u64),
}

fn measure(open: impl Fn() -> Recording, counts: Option<&Counts>) -> Measured {
    let now = || counts.map_or((0, 0), Counts::now);
    let before = now();
    let started = Instant::now();
    let recording = open();
    let opened = started.elapsed();
    let times = recording.times().expect("times");
    let tracked = started.elapsed();
    assert!(times.values().map(Vec::len).sum::<usize>() > 0);
    let middle = now();
    let begin = Instant::now();
    let second: Vec<_> = recording
        .messages(&Topics::only(["/imu"]), T0..T0 + 1_000_000_000)
        .collect::<Result<_, _>>()
        .expect("messages");
    assert!(!second.is_empty());
    let first = begin.elapsed();
    let begin = Instant::now();
    let every = recording
        .messages(&Topics::All, T0 + 10_000_000_000..T0 + 11_000_000_000)
        .collect::<Result<Vec<_>, _>>()
        .expect("messages");
    assert!(every.len() > second.len());
    let every_took = begin.elapsed();
    let after = now();
    Measured {
        open: opened,
        times: tracked,
        first,
        every: every_took,
        tracks: (middle.0 - before.0, middle.1 - before.1),
        reads: (after.0 - middle.0, after.1 - middle.1),
    }
}

fn median(mut values: Vec<Duration>) -> Duration {
    values.sort();
    values[values.len() / 2]
}

fn report(what: &str, runs: &[Measured], size: u64) {
    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    println!(
        "{what:<16} open {:>8.1} ms   first tracks (open + every time) {:>9.1} ms   first second of /imu {:>7.1} ms   a second of every topic {:>7.1} ms",
        ms(median(runs.iter().map(|m| m.open).collect())),
        ms(median(runs.iter().map(|m| m.times).collect())),
        ms(median(runs.iter().map(|m| m.first).collect())),
        ms(median(runs.iter().map(|m| m.every).collect())),
    );
    let middle = |mut values: Vec<u64>| {
        values.sort_unstable();
        values[values.len() / 2]
    };
    let tracks = middle(runs.iter().map(|m| m.tracks.0).collect());
    if tracks > 0 {
        println!(
            "{:<16} first tracks: the server sent {:.2} MB ({:.2}% of the file) for {} requests; the reads after: {:.2} MB for {} requests",
            "",
            tracks as f64 / 1e6,
            tracks as f64 / size as f64 * 100.0,
            middle(runs.iter().map(|m| m.tracks.1).collect()),
            middle(runs.iter().map(|m| m.reads.0).collect()) as f64 / 1e6,
            middle(runs.iter().map(|m| m.reads.1).collect()),
        );
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let folder = std::path::PathBuf::from(args.next().expect("a folder"));
    let gigabytes: f64 = args.next().map_or(1.0, |g| g.parse().expect("gigabytes"));
    std::fs::create_dir_all(&folder).expect("folder");
    let file = folder.join("bench.mcap");

    let started = Instant::now();
    write(&file, gigabytes);
    let size = std::fs::metadata(&file).expect("written").len();
    println!(
        "wrote {:.2} GB in {:.1} s",
        size as f64 / 1e9,
        started.elapsed().as_secs_f64()
    );

    if let Ok(endpoint) = std::env::var("BENCH_S3_ENDPOINT") {
        s3(&file, size, &endpoint);
        return;
    }
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let running = runtime
        .block_on(start(Config {
            listen: "127.0.0.1:0".parse().expect("address"),
            data: folder.join("server"),
            bucket: Default::default(),
            auth: None,
            upload_lifetime: disrupt_platform_server::UPLOAD_LIFETIME,
            database: None,
        }))
        .expect("server");
    let client = Client::new(&running.url()).expect("client");
    let started = Instant::now();
    let recording = client
        .upload(
            &file,
            &UploadRequest {
                filename: "bench.mcap".into(),
                device_name: Some("bench".into()),
                ..UploadRequest::default()
            },
        )
        .expect("uploaded");
    let took = started.elapsed().as_secs_f64();
    println!(
        "uploaded and indexed in {took:.2} s ({:.0} MB/s)",
        size as f64 / 1e6 / took
    );
    let indexed = Instant::now();
    let listed = client.recordings(&Default::default()).expect("listed");
    println!(
        "listed {} recording in {:.2} ms",
        listed.len(),
        indexed.elapsed().as_secs_f64() * 1e3
    );
    let link = client.stream_link(&recording.id).expect("a link");
    let (fast, fast_counts) = proxy(running.address(), None);
    let through =
        |proxy: SocketAddr| link.replace(&running.address().to_string(), &proxy.to_string());

    let disk: Vec<Measured> = (0..RUNS)
        .map(|_| measure(|| Recording::open(&file).expect("opened"), None))
        .collect();
    report("from disk", &disk, size);
    let url = through(fast);
    let server: Vec<Measured> = (0..RUNS)
        .map(|_| {
            measure(
                || Recording::open_url(&url, &Http::default()).expect("opened"),
                Some(&fast_counts),
            )
        })
        .collect();
    report("from server", &server, size);
    let slow_runs: usize = std::env::var("BENCH_SLOW_RUNS")
        .ok()
        .map_or(1, |runs| runs.parse().expect("a number of runs"));
    if slow_runs > 0 {
        let link = Arc::new(Link {
            free_at: Mutex::new(Instant::now()),
        });
        let (slow, slow_counts) = proxy(running.address(), Some(link));
        let url = through(slow);
        let server: Vec<Measured> = (0..slow_runs)
            .map(|_| {
                measure(
                    || Recording::open_url(&url, &Http::default()).expect("opened"),
                    Some(&slow_counts),
                )
            })
            .collect();
        report("at 20 Mbps", &server, size);
    }
    runtime.block_on(running.stop());
}

/// The reads straight from an S3-compatible store at `endpoint`, through the 20 Mbps
/// link, with and without the message index object.
fn s3(file: &Path, size: u64, endpoint: &str) {
    let env = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is needed"));
    let store: SocketAddr = endpoint
        .trim_start_matches("http://")
        .parse()
        .expect("BENCH_S3_ENDPOINT as http://ADDRESS:PORT");
    let link = Arc::new(Link {
        free_at: Mutex::new(Instant::now()),
    });
    let (slow, slow_counts) = proxy(store, Some(Arc::clone(&link)));
    let data = tempfile_folder(file);
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let running = runtime
        .block_on(start(Config {
            listen: "127.0.0.1:0".parse().expect("address"),
            auth: None,
            upload_lifetime: disrupt_platform_server::UPLOAD_LIFETIME,
            database: None,
            data: data.clone(),
            bucket: Bucket::S3(S3 {
                bucket: env("BENCH_S3_BUCKET"),
                region: "us-east-1".into(),
                endpoint: Some(endpoint.to_owned()),
                // Links signed for the slow link, which the reads go through.
                public_endpoint: Some(format!("http://{slow}")),
                access_key_id: env("AWS_ACCESS_KEY_ID"),
                secret_access_key: env("AWS_SECRET_ACCESS_KEY"),
                link_lifetime: DEFAULT_LINK_LIFETIME,
            }),
        }))
        .expect("server");
    let client = Client::new(&running.url()).expect("client");
    let started = Instant::now();
    let recording = client
        .upload(
            file,
            &UploadRequest {
                filename: "bench.mcap".into(),
                device_name: Some("bench".into()),
                ..UploadRequest::default()
            },
        )
        .expect("uploaded");
    let took = started.elapsed().as_secs_f64();
    println!(
        "uploaded to the bucket and indexed in {took:.2} s ({:.0} MB/s)",
        size as f64 / 1e6 / took
    );
    // The server is reached over the same slow link as the store, each read of it being
    // sent on to the store.
    let (to_server, _) = proxy(running.address(), Some(link));
    let (at, by) = (running.address().to_string(), to_server.to_string());
    let link = client
        .stream_link(&recording.id)
        .expect("a link")
        .replace(&at, &by)
        .replace(&at.replace(':', "%3A"), &by.replace(':', "%3A"));
    let without = link.split('#').next().unwrap_or(&link).to_owned();
    assert_ne!(link, without, "the link names the message index object");
    let runs: usize = std::env::var("BENCH_SLOW_RUNS")
        .ok()
        .map_or(1, |runs| runs.parse().expect("a number of runs"));
    for (what, url) in [
        ("S3, one range a request", &without),
        ("S3, index object", &link),
    ] {
        let measured: Vec<Measured> = (0..runs.max(1))
            .map(|_| {
                measure(
                    || Recording::open_url(url, &Http::default()).expect("opened"),
                    Some(&slow_counts),
                )
            })
            .collect();
        println!("{what}:");
        report("at 20 Mbps", &measured, size);
    }
    runtime.block_on(running.stop());
    let _ = std::fs::remove_dir_all(data);
}

/// A folder for the server's catalogue beside `file`.
fn tempfile_folder(file: &Path) -> std::path::PathBuf {
    let folder = file.with_extension("server-s3");
    std::fs::create_dir_all(&folder).expect("folder");
    folder
}
