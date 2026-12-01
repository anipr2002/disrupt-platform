//! How long a recording takes to show its first tracks when opened from a platform
//! server, against the same file opened from disk: what the timeline needs first (the
//! summary, then every message's time) and the first second of one topic, each the median
//! of five runs, with the bytes the server sent for it counted by a proxy in between.
//!
//! ```text
//! cargo run -p disrupt-platform-server --example open_bench -- <folder> [gigabytes]
//! ```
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
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use disrupt_files::{Http, Recording, Topics};
use disrupt_platform_api::{Client, UploadRequest};
use disrupt_platform_server::{Config, start};

const T0: u64 = 1_764_000_000_000_000_000;
const RUNS: usize = 5;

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

/// A TCP proxy on loopback to `target` that counts the bytes sent back through it.
fn counting_proxy(target: SocketAddr) -> (SocketAddr, Arc<AtomicU64>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("proxy");
    let address = listener.local_addr().expect("address");
    let count = Arc::new(AtomicU64::new(0));
    let counted = Arc::clone(&count);
    std::thread::spawn(move || {
        for client in listener.incoming().flatten() {
            let Ok(upstream) = TcpStream::connect(target) else {
                continue;
            };
            let (mut c_read, mut u_write) = (
                client.try_clone().expect("clone"),
                upstream.try_clone().expect("clone"),
            );
            std::thread::spawn(move || {
                let _ = std::io::copy(&mut c_read, &mut u_write);
            });
            let (mut u_read, mut c_write) = (upstream, client);
            let counted = Arc::clone(&counted);
            std::thread::spawn(move || {
                let mut buffer = vec![0u8; 1 << 16];
                while let Ok(n) = u_read.read(&mut buffer) {
                    if n == 0 || c_write.write_all(&buffer[..n]).is_err() {
                        break;
                    }
                    counted.fetch_add(n as u64, Ordering::Relaxed);
                }
            });
        }
    });
    (address, count)
}

struct Measured {
    open: Duration,
    times: Duration,
    first: Duration,
}

fn measure(open: impl Fn() -> Recording) -> Measured {
    let started = Instant::now();
    let recording = open();
    let opened = started.elapsed();
    let times = recording.times().expect("times");
    let tracked = started.elapsed();
    assert!(times.values().map(Vec::len).sum::<usize>() > 0);
    let begin = Instant::now();
    let second: Vec<_> = recording
        .messages(&Topics::only(["/imu"]), T0..T0 + 1_000_000_000)
        .collect::<Result<_, _>>()
        .expect("messages");
    assert!(!second.is_empty());
    Measured {
        open: opened,
        times: tracked,
        first: begin.elapsed(),
    }
}

fn median(mut values: Vec<Duration>) -> Duration {
    values.sort();
    values[values.len() / 2]
}

fn report(what: &str, runs: &[Measured]) {
    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    println!(
        "{what:<12} open {:>8.1} ms   first tracks (open + every time) {:>8.1} ms   first second of /imu {:>7.1} ms",
        ms(median(runs.iter().map(|m| m.open).collect())),
        ms(median(runs.iter().map(|m| m.times).collect())),
        ms(median(runs.iter().map(|m| m.first).collect())),
    );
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

    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let running = runtime
        .block_on(start(Config {
            listen: "127.0.0.1:0".parse().expect("address"),
            data: folder.join("server"),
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
    let (proxy, served) = counting_proxy(running.address());
    let through_proxy = link.replace(&running.address().to_string(), &proxy.to_string());

    let disk: Vec<Measured> = (0..RUNS)
        .map(|_| measure(|| Recording::open(&file).expect("opened")))
        .collect();
    report("from disk", &disk);
    let mut bytes = Vec::new();
    let server: Vec<Measured> = (0..RUNS)
        .map(|_| {
            let before = served.load(Ordering::Relaxed);
            let measured =
                measure(|| Recording::open_url(&through_proxy, &Http::default()).expect("opened"));
            bytes.push(served.load(Ordering::Relaxed) - before);
            measured
        })
        .collect();
    report("from server", &server);
    bytes.sort_unstable();
    println!(
        "the server sent {:.1} MB for each run ({:.1}% of the file)",
        bytes[bytes.len() / 2] as f64 / 1e6,
        bytes[bytes.len() / 2] as f64 / size as f64 * 100.0
    );
    runtime.block_on(running.stop());
}
