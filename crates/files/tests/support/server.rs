//! An HTTP server for tests, on this computer's loopback, that serves one file and
//! honours `Range`, and can be told to be slow, to ignore ranges, or to fail. Asked for
//! several ranges at once, it sends the whole file, as S3 does, unless told to answer
//! them as `multipart/byteranges`, as nginx does, or with only the first.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How the server behaves.
#[derive(Debug, Clone, Default)]
pub struct Behaviour {
    /// How long it waits before answering each request.
    pub delay: Duration,
    /// Whether it sends whole files and ignores `Range`.
    pub whole: bool,
    /// A status it answers every request with instead, with no body.
    pub status: Option<u16>,
    /// The most bytes it sends of any range, sending less than asked for beyond it.
    pub most: Option<u64>,
    /// Whether it answers several ranges at once as `multipart/byteranges`.
    pub multi: bool,
    /// Whether it answers several ranges at once with only the first.
    pub first: bool,
    /// A token every request must carry as `Authorization: Bearer`, answered `401`
    /// without it, as the data platform's server under sign-in does.
    pub token: Option<String>,
    /// Where it sends every request it lets in, answering `307` with this `Location`, as
    /// the data platform's server sends reads on to its bucket.
    pub redirect: Option<String>,
}

/// A request the server answered: the range asked for, if it asked for one, and every
/// range asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Served {
    pub range: Option<(u64, u64)>,
    pub ranges: Vec<(u64, u64)>,
    /// The `Authorization` header it carried, if any.
    pub authorization: Option<String>,
}

impl Served {
    /// How many bytes it asked for.
    pub fn asked(&self) -> u64 {
        self.ranges
            .iter()
            .map(|(first, last)| last - first + 1)
            .sum()
    }
}

/// A running server. It stops when the test process ends.
pub struct Server {
    pub url: String,
    shared: Shared,
}

/// What every connection shares.
#[derive(Clone)]
struct Shared {
    file: Arc<Mutex<Vec<u8>>>,
    served: Arc<Mutex<Vec<Served>>>,
    /// The requests it fails with `500`, by their number from 0.
    fail: Arc<Mutex<Vec<usize>>>,
    behaviour: Behaviour,
}

impl Server {
    /// Serves `bytes` at `/file`, behaving as `behaviour` says.
    pub fn start(bytes: Vec<u8>, behaviour: Behaviour) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let url = format!("http://{}/file", listener.local_addr().expect("an address"));
        let shared = Shared {
            file: Arc::new(Mutex::new(bytes)),
            served: Arc::new(Mutex::new(Vec::new())),
            fail: Arc::new(Mutex::new(Vec::new())),
            behaviour,
        };
        let accepting = shared.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let shared = accepting.clone();
                std::thread::spawn(move || connection(stream, &shared));
            }
        });
        Self { url, shared }
    }

    /// Every request answered so far, in order.
    pub fn served(&self) -> Vec<Served> {
        self.shared.served.lock().expect("unpoisoned").clone()
    }

    /// Serves `bytes` from now on, as if the file were written again.
    pub fn replace(&self, bytes: Vec<u8>) {
        *self.shared.file.lock().expect("unpoisoned") = bytes;
    }

    /// Fails the next request it is sent with `500`.
    pub fn fail_next(&self) {
        let next = self.shared.served.lock().expect("unpoisoned").len();
        self.shared.fail.lock().expect("unpoisoned").push(next);
    }
}

/// What separates the parts of an answer of several ranges.
const BOUNDARY: &str = "3d6b6a416f9b5";

/// The `ranges` of `bytes` as the body of a `multipart/byteranges` answer.
fn parts(bytes: &[u8], ranges: &[(u64, u64)]) -> Vec<u8> {
    let mut body = b"a preamble, which is ignored".to_vec();
    for &(first, last) in ranges {
        let last = last.min(bytes.len() as u64 - 1);
        body.extend(
            format!(
                "\r\n--{BOUNDARY}\r\nContent-Type: application/octet-stream\r\nContent-Range: bytes {first}-{last}/{}\r\n\r\n",
                bytes.len()
            )
            .into_bytes(),
        );
        body.extend(&bytes[first as usize..=last as usize]);
    }
    body.extend(format!("\r\n--{BOUNDARY}--\r\n").into_bytes());
    body
}

/// Answers the requests that come on one connection, one after another, until it closes.
fn connection(stream: TcpStream, shared: &Shared) {
    let mut reader = BufReader::new(stream.try_clone().expect("a second handle"));
    let mut writer = stream;
    loop {
        let mut ranges: Vec<(u64, u64)> = Vec::new();
        let mut authorization = None;
        let mut lines = 0;
        loop {
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => return,
                Ok(_) => {}
            }
            if line == "\r\n" {
                break;
            }
            lines += 1;
            if let Some((name, value)) = line.split_once(':')
                && name.eq_ignore_ascii_case("authorization")
            {
                authorization = Some(value.trim().to_owned());
            }
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                for one in value.trim().split(',') {
                    let (first, last) = one.split_once('-').expect("a range");
                    ranges.push((
                        first.parse::<u64>().expect("a start"),
                        last.parse::<u64>().expect("an end"),
                    ));
                }
            }
        }
        assert!(lines > 0, "a request with no request line");
        std::thread::sleep(shared.behaviour.delay);
        let mut range = match ranges[..] {
            [one] => Some(one),
            _ => None,
        };
        let number = {
            let mut served = shared.served.lock().expect("unpoisoned");
            served.push(Served {
                range,
                ranges: ranges.clone(),
                authorization: authorization.clone(),
            });
            served.len() - 1
        };
        let failed = shared.fail.lock().expect("unpoisoned").contains(&number);
        let refused = shared
            .behaviour
            .token
            .as_ref()
            .is_some_and(|token| authorization.as_deref() != Some(&format!("Bearer {token}")));
        if refused {
            let head = "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Bearer\r\nContent-Length: 0\r\n\r\n";
            if writer
                .write_all(head.as_bytes())
                .and_then(|()| writer.flush())
                .is_err()
            {
                return;
            }
            continue;
        }
        if let Some(location) = &shared.behaviour.redirect {
            let head = format!(
                "HTTP/1.1 307 Temporary Redirect\r\nLocation: {location}\r\nContent-Length: 0\r\n\r\n"
            );
            if writer
                .write_all(head.as_bytes())
                .and_then(|()| writer.flush())
                .is_err()
            {
                return;
            }
            continue;
        }
        let status = shared.behaviour.status.or(failed.then_some(500));
        let bytes = shared.file.lock().expect("unpoisoned").clone();
        let len = bytes.len() as u64;
        if ranges.len() > 1 && shared.behaviour.first {
            range = Some(ranges[0]);
        }
        let multipart;
        let (head, body): (String, &[u8]) = match (status, range) {
            (None, None) if ranges.len() > 1 && shared.behaviour.multi => {
                multipart = parts(&bytes, &ranges);
                (
                    format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Type: multipart/byteranges; boundary={BOUNDARY}\r\nContent-Length: {}\r\n",
                        multipart.len()
                    ),
                    &multipart[..],
                )
            }
            (Some(status), _) => (
                format!("HTTP/1.1 {status} Nope\r\nContent-Length: 0\r\n"),
                &[],
            ),
            (None, Some((first, last))) if !shared.behaviour.whole => {
                if first >= len {
                    (
                        format!(
                            "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{len}\r\nContent-Length: 0\r\n"
                        ),
                        &[],
                    )
                } else {
                    let last = last.min(len - 1).min(
                        shared
                            .behaviour
                            .most
                            .map_or(u64::MAX, |most| first + most - 1),
                    );
                    (
                        format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {first}-{last}/{len}\r\nContent-Length: {}\r\n",
                            last - first + 1
                        ),
                        &bytes[first as usize..=last as usize],
                    )
                }
            }
            _ => (
                format!("HTTP/1.1 200 OK\r\nContent-Length: {len}\r\n"),
                &bytes[..],
            ),
        };
        let wrote = writer
            .write_all(head.as_bytes())
            .and_then(|()| writer.write_all(b"\r\n"))
            .and_then(|()| writer.write_all(body))
            .and_then(|()| writer.flush());
        if wrote.is_err() {
            return;
        }
    }
}
