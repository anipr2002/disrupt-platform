//! Fetching Cisco's library, from a server on loopback that serves what each test needs:
//! the reasons a fetch fails are said, and nothing is kept unless its hash is Cisco's.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use disrupt_video_export::CodecError;
use disrupt_video_export::cisco::{Build, ensure_from, kept_path};

/// Serves one answer of `status` with `body` to every request, on a thread of its own;
/// gives the server's address.
fn serve(status: &'static str, body: Vec<u8>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut request = [0u8; 4096];
            let _ = stream.read(&mut request);
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        }
    });
    address
}

fn bz2(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    bzip2::read::BzEncoder::new(bytes, bzip2::Compression::default())
        .read_to_end(&mut out)
        .unwrap();
    out
}

/// A build whose library is `library`: its hash, its name.
fn build_of(library: &[u8]) -> Build {
    use sha2::Digest;
    let hash: String = sha2::Sha256::digest(library)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Build {
        file: "libopenh264-test.dylib",
        sha256: Box::leak(hash.into_boxed_str()),
    }
}

fn left_in(folder: &Path) -> usize {
    std::fs::read_dir(folder).map(|d| d.count()).unwrap_or(0)
}

#[test]
fn ensure_should_keep_a_library_whose_hash_is_the_one_published() {
    let library = b"a library".to_vec();
    let build = build_of(&library);
    let server = serve("200 OK", bz2(&library));
    let folder = tempfile::tempdir().unwrap();
    let kept = ensure_from(&server, build, folder.path(), &AtomicBool::new(false)).unwrap();
    assert_eq!(
        (kept.clone(), std::fs::read(&kept).unwrap()),
        (kept_path(folder.path(), &build), library)
    );
}

#[test]
fn ensure_should_not_fetch_again_once_the_library_is_kept() {
    let library = b"a library".to_vec();
    let build = build_of(&library);
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(kept_path(folder.path(), &build), &library).unwrap();
    // Nothing listens there.
    let kept = ensure_from(
        "http://127.0.0.1:9",
        build,
        folder.path(),
        &AtomicBool::new(false),
    );
    assert!(kept.is_ok());
}

#[test]
fn ensure_should_refuse_and_keep_nothing_when_the_hash_is_not_the_one_published() {
    let build = build_of(b"what Cisco published");
    let server = serve("200 OK", bz2(b"something else"));
    let folder = tempfile::tempdir().unwrap();
    let refused = ensure_from(&server, build, folder.path(), &AtomicBool::new(false));
    assert!(
        matches!(refused, Err(CodecError::Hash { .. })),
        "{refused:?}"
    );
    assert_eq!(left_in(folder.path()), 0);
}

#[test]
fn ensure_should_say_what_the_server_answered_when_it_has_no_library() {
    let build = build_of(b"x");
    let server = serve("404 Not Found", Vec::new());
    let folder = tempfile::tempdir().unwrap();
    let refused = ensure_from(&server, build, folder.path(), &AtomicBool::new(false));
    match refused {
        Err(error @ CodecError::Fetch { .. }) => assert!(error.to_string().contains("404")),
        other => panic!("{other:?}"),
    }
}

#[test]
fn ensure_should_say_it_cannot_reach_a_server_that_does_not_answer() {
    let build = build_of(b"x");
    let folder = tempfile::tempdir().unwrap();
    let refused = ensure_from(
        "http://127.0.0.1:9",
        build,
        folder.path(),
        &AtomicBool::new(false),
    );
    assert!(
        matches!(refused, Err(CodecError::Fetch { .. })),
        "{refused:?}"
    );
}

#[test]
fn ensure_should_refuse_what_is_not_bzip2() {
    let build = build_of(b"x");
    let server = serve("200 OK", b"<html>not a library</html>".to_vec());
    let folder = tempfile::tempdir().unwrap();
    let refused = ensure_from(&server, build, folder.path(), &AtomicBool::new(false));
    assert!(
        matches!(refused, Err(CodecError::Fetch { .. })),
        "{refused:?}"
    );
}

#[test]
fn ensure_should_stop_when_cancelled() {
    let build = build_of(b"x");
    let server = serve("200 OK", bz2(b"x"));
    let folder = tempfile::tempdir().unwrap();
    let refused = ensure_from(&server, build, folder.path(), &AtomicBool::new(true));
    assert!(matches!(refused, Err(CodecError::Cancelled)), "{refused:?}");
    assert_eq!(left_in(folder.path()), 0);
}

#[test]
fn load_should_refuse_a_library_whose_hash_cisco_did_not_publish() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("libopenh264-2.6.0-mac-arm64.dylib");
    std::fs::write(&path, b"not Cisco's").unwrap();
    let refused = disrupt_video_export::cisco::load(&path);
    assert!(matches!(refused, Err(CodecError::Load { .. })));
}
