//! What the server's tests share: a server started on a free loopback port with a folder
//! of its own, MCAP files written to order, and plain HTTP requests written by hand, so a
//! test says exactly what is sent.

#![allow(dead_code, reason = "each test uses part of this")]
#![allow(clippy::expect_used, reason = "tests")]

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};

use disrupt_platform_api::Client;
use disrupt_platform_server::{Config, Running, start};

/// 2025-11-24T16:00:00Z, in nanoseconds.
pub const T0: u64 = 1_764_000_000_000_000_000;
pub const SECOND: u64 = 1_000_000_000;

/// A server running on a runtime of its own, keeping its data in a folder of its own,
/// stopped when dropped.
pub struct Server {
    runtime: tokio::runtime::Runtime,
    running: Option<Running>,
    pub folder: tempfile::TempDir,
    pub address: SocketAddr,
}

impl Server {
    pub fn start() -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("runtime");
        let folder = tempfile::tempdir().expect("folder");
        let running = runtime
            .block_on(start(Config {
                listen: "127.0.0.1:0".parse().expect("address"),
                data: folder.path().to_owned(),
            }))
            .expect("started");
        let address = running.address();
        Self {
            runtime,
            running: Some(running),
            folder,
            address,
        }
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.address)
    }

    pub fn client(&self) -> Client {
        Client::new(&self.url()).expect("client")
    }

    /// The files in the bucket, by their path in it.
    pub fn bucket(&self) -> Vec<String> {
        let root = self.folder.path().join("bucket");
        let mut found = Vec::new();
        let mut folders = vec![root.clone()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).expect("bucket") {
                let path = entry.expect("entry").path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    found.push(
                        path.strip_prefix(&root)
                            .expect("inside")
                            .display()
                            .to_string(),
                    );
                }
            }
        }
        found.sort();
        found
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(running) = self.running.take() {
            self.runtime.block_on(running.stop());
        }
    }
}

/// An MCAP file of `/pose` (JSON, 100 messages a second for `seconds` from `start`, its
/// tenth on `/imu` instead), in zstd chunks of about `chunk` bytes, with an attachment.
pub fn mcap_file(start: u64, seconds: u64, chunk: u64) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    let mut writer = mcap::Writer::with_options(
        &mut out,
        mcap::WriteOptions::new()
            .chunk_size(Some(chunk))
            .compression(Some(mcap::Compression::Zstd)),
    )
    .expect("writer");
    let pose_schema = writer
        .add_schema("Pose", "jsonschema", br#"{"type":"object"}"#)
        .expect("schema");
    let imu_schema = writer
        .add_schema("Imu", "jsonschema", br#"{"type":"object","title":"imu"}"#)
        .expect("schema");
    let pose = writer
        .add_channel(pose_schema, "/pose", "json", &BTreeMap::new())
        .expect("channel");
    let imu = writer
        .add_channel(imu_schema, "/imu", "json", &BTreeMap::new())
        .expect("channel");
    for i in 0..seconds * 100 {
        let at = start + i * 10_000_000;
        let channel = if i % 10 == 9 { imu } else { pose };
        let data = format!(r#"{{"i":{i},"x":{}}}"#, (i as f64).sin());
        writer
            .write_to_known_channel(
                &mcap::records::MessageHeader {
                    channel_id: channel,
                    sequence: i as u32,
                    log_time: at,
                    publish_time: at,
                },
                data.as_bytes(),
            )
            .expect("written");
    }
    writer
        .attach(&mcap::Attachment {
            log_time: start,
            create_time: start,
            name: "calibration.yaml".into(),
            media_type: "application/yaml".into(),
            data: std::borrow::Cow::Borrowed(b"fx: 500"),
        })
        .expect("attached");
    writer.finish().expect("finished");
    drop(writer);
    out.into_inner()
}

/// An MCAP file of `megabytes` of bytes that do not compress, in chunks of 1 MiB, on
/// one topic: a file whose ranges are as long as asked for.
pub fn incompressible_mcap(megabytes: u64) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    let mut writer = mcap::Writer::with_options(
        &mut out,
        mcap::WriteOptions::new()
            .chunk_size(Some(1 << 20))
            .compression(Some(mcap::Compression::Zstd)),
    )
    .expect("writer");
    let schema = writer
        .add_schema("Blob", "jsonschema", b"{}")
        .expect("schema");
    let channel = writer
        .add_channel(schema, "/blob", "json", &BTreeMap::new())
        .expect("channel");
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    for i in 0..megabytes * 64 {
        let data: Vec<u8> = (0..16 * 1024)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                seed as u8
            })
            .collect();
        writer
            .write_to_known_channel(
                &mcap::records::MessageHeader {
                    channel_id: channel,
                    sequence: 0,
                    log_time: T0 + i * 1_000_000,
                    publish_time: T0 + i * 1_000_000,
                },
                &data,
            )
            .expect("written");
    }
    writer.finish().expect("finished");
    drop(writer);
    out.into_inner()
}

/// `bytes` written to `name` in `folder`.
pub fn file(folder: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = folder.join(name);
    std::fs::write(&path, bytes).expect("written");
    path
}

/// An answer to a request written by hand.
#[derive(Debug)]
pub struct Answer {
    pub status: u16,
    /// Its headers, names in lower case.
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

impl Answer {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).expect("JSON")
    }
}

/// Sends `method path` to `address` with `headers` (a `Host` naming the server is added
/// unless one is given) and `body`, on a connection of its own, and reads the answer.
pub fn request(
    address: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> Answer {
    let mut stream = TcpStream::connect(address).expect("connected");
    let mut head = format!("{method} {path} HTTP/1.1\r\nConnection: close\r\n");
    if !headers.iter().any(|(n, _)| n.eq_ignore_ascii_case("host")) {
        head.push_str(&format!("Host: {address}\r\n"));
    }
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    if !body.is_empty() || method == "POST" || method == "PUT" {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).expect("sent");
    stream.write_all(body).expect("sent");
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).expect("read");
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("a head");
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .expect("a status");
    let headers: BTreeMap<String, String> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(n, v)| (n.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .collect();
    let mut body = raw[split + 4..].to_vec();
    if headers
        .get("transfer-encoding")
        .is_some_and(|v| v.eq_ignore_ascii_case("chunked"))
    {
        body = unchunk(&body);
    }
    Answer {
        status,
        headers,
        body,
    }
}

/// A chunked body, joined.
fn unchunk(mut raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let Some(end) = raw.windows(2).position(|w| w == b"\r\n") else {
            return out;
        };
        let size = usize::from_str_radix(String::from_utf8_lossy(&raw[..end]).trim(), 16)
            .expect("a chunk size");
        if size == 0 {
            return out;
        }
        out.extend_from_slice(&raw[end + 2..end + 2 + size]);
        raw = &raw[end + 2 + size + 2..];
    }
}
