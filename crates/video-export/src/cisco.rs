//! Cisco's own build of OpenH264, fetched once into a folder and checked against the
//! SHA-256 Cisco published for it.
//!
//! Cisco pays the H.264 patent royalties for the binaries it ships, and only for those:
//! the same source compiled by anyone else is not covered (openh264.org, "Usage
//! license"). So the app never builds OpenH264 and never ships it; it fetches Cisco's
//! library for this computer on the first MP4 export, as Firefox does, from
//! `ciscobinary.openh264.org`, and keeps it in the app's data folder.
//!
//! The file is checked twice: here, against the hash pinned below for this computer,
//! before it is written; and by `openh264`'s loader each time it is loaded, against
//! the list of every hash Cisco published for the versions those bindings speak. A file
//! that fails either is never loaded.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use sha2::{Digest, Sha256};

/// The version of OpenH264 fetched: one `openh264`'s bindings were generated for.
pub const VERSION: &str = "2.6.0";

/// Where Cisco serves its builds.
pub const SERVER: &str = "https://ciscobinary.openh264.org";

/// How long fetching may take, at most: the library is about 0.5 MB compressed.
const FETCH_TIMEOUT: Duration = Duration::from_secs(60);
/// The most a compressed library may be: Cisco's are under 1 MB.
const MOST_COMPRESSED: u64 = 16 << 20;

/// Cisco's build of OpenH264 for one kind of computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Build {
    /// The library's file name, as Cisco names it, without `.bz2`.
    pub file: &'static str,
    /// The SHA-256 of the library, uncompressed, as Cisco published it, in hex.
    pub sha256: &'static str,
}

/// Cisco's builds of [`VERSION`] for the computers the app runs on. The hashes are
/// Cisco's, as listed in `openh264-sys2`'s `hashes-2.6.0.txt`, and were checked against
/// the files fetched from [`SERVER`] on 2026-12-08.
const BUILDS: [(&str, &str, Build); 4] = [
    (
        "macos",
        "aarch64",
        Build {
            file: "libopenh264-2.6.0-mac-arm64.dylib",
            sha256: "052e98bfcf7a9167d22f3bbb3f5988ef79065591f36af8b52924b22b13624551",
        },
    ),
    (
        "macos",
        "x86_64",
        Build {
            file: "libopenh264-2.6.0-mac-x64.dylib",
            sha256: "e3dc8bc01fe69363f61fd3c02fd27798537a585eadd38cd808f303d1ee505a19",
        },
    ),
    (
        "linux",
        "x86_64",
        Build {
            file: "libopenh264-2.6.0-linux64.8.so",
            sha256: "2f0cde7c6a6abcf5cae76942894ea42897fa677bce4ed6c91a24dd1b041d5f04",
        },
    ),
    (
        "linux",
        "aarch64",
        Build {
            file: "libopenh264-2.6.0-linux-arm64.8.so",
            sha256: "12e7b33623667cdab0e575170c147b1b36eadb77d0d2aa7ceb5afd3e58902140",
        },
    ),
];

/// Why Cisco's library could not be had or loaded.
#[derive(Debug, thiserror::Error)]
pub enum CodecError {
    /// Cisco ships no build for this computer that the app knows.
    #[error("Cisco ships no H.264 library for {os} on {arch}; export a GIF instead")]
    Unsupported {
        /// The operating system, as Rust names it.
        os: String,
        /// The processor.
        arch: String,
    },
    /// Fetching it failed.
    #[error("Cisco's H.264 library could not be fetched from {url}: {why}")]
    Fetch {
        /// Where it was fetched from.
        url: String,
        /// Why, as the connection or the server said.
        why: String,
    },
    /// What arrived is not what Cisco published.
    #[error(
        "Cisco's H.264 library from {url} is not the file Cisco published (SHA-256 {got}, expected {expected}), so it was not kept"
    )]
    Hash {
        /// Where it was fetched from.
        url: String,
        /// The hash Cisco published.
        expected: String,
        /// The hash of what arrived.
        got: String,
    },
    /// It could not be kept in the folder.
    #[error("Cisco's H.264 library could not be kept in {}: {why}", .folder.display())]
    Keep {
        /// The folder.
        folder: PathBuf,
        /// Why.
        why: String,
    },
    /// It is there but would not load.
    #[error("Cisco's H.264 library at {} would not load: {why}", .path.display())]
    Load {
        /// The library.
        path: PathBuf,
        /// Why, as the loader said.
        why: String,
    },
    /// Fetching was cancelled.
    #[error("cancelled")]
    Cancelled,
}

/// Cisco's build for the computer this runs on.
pub fn this_computer() -> Result<Build, CodecError> {
    build_for(std::env::consts::OS, std::env::consts::ARCH)
}

/// Cisco's build for `os` on `arch`, as Rust names them.
pub fn build_for(os: &str, arch: &str) -> Result<Build, CodecError> {
    BUILDS
        .iter()
        .find(|(o, a, _)| *o == os && *a == arch)
        .map(|(_, _, build)| *build)
        .ok_or_else(|| CodecError::Unsupported {
            os: os.to_owned(),
            arch: arch.to_owned(),
        })
}

/// Where `build` is fetched from on `server`.
pub fn url(server: &str, build: &Build) -> String {
    format!("{}/{}.bz2", server.trim_end_matches('/'), build.file)
}

/// Where `build` is kept in `folder`.
pub fn kept_path(folder: &Path, build: &Build) -> PathBuf {
    folder.join(build.file)
}

/// Whether the library for this computer is already in `folder`, whole.
pub fn is_kept(folder: &Path) -> bool {
    this_computer().is_ok_and(|build| {
        std::fs::read(kept_path(folder, &build)).is_ok_and(|bytes| hex(&bytes) == build.sha256)
    })
}

/// Cisco's library for this computer, in `folder`: fetched from Cisco's server the first
/// time and checked, kept from then on. Gives where it is.
pub fn ensure(folder: &Path, cancel: &AtomicBool) -> Result<PathBuf, CodecError> {
    ensure_from(SERVER, this_computer()?, folder, cancel)
}

/// As [`ensure`], from `server` and for `build`: for tests, which serve their own.
pub fn ensure_from(
    server: &str,
    build: Build,
    folder: &Path,
    cancel: &AtomicBool,
) -> Result<PathBuf, CodecError> {
    let path = kept_path(folder, &build);
    if std::fs::read(&path).is_ok_and(|bytes| hex(&bytes) == build.sha256) {
        return Ok(path);
    }
    let url = url(server, &build);
    let compressed = fetch(&url, cancel)?;
    let mut library = Vec::with_capacity(compressed.len() * 3);
    bzip2::read::BzDecoder::new(compressed.as_slice())
        .read_to_end(&mut library)
        .map_err(|e| CodecError::Fetch {
            url: url.clone(),
            why: format!("it is not bzip2: {e}"),
        })?;
    let got = hex(&library);
    if got != build.sha256 {
        return Err(CodecError::Hash {
            url,
            expected: build.sha256.to_owned(),
            got,
        });
    }
    keep(folder, &path, &library)?;
    Ok(path)
}

/// The body at `url`, read a piece at a time so a cancel is heard.
fn fetch(url: &str, cancel: &AtomicBool) -> Result<Vec<u8>, CodecError> {
    let failed = |why: String| CodecError::Fetch {
        url: url.to_owned(),
        why,
    };
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(FETCH_TIMEOUT))
        .http_status_as_error(false)
        .build()
        .into();
    let response = agent.get(url).call().map_err(|e| failed(e.to_string()))?;
    let status = response.status();
    if !status.is_success() {
        return Err(failed(format!("the server answered {status}")));
    }
    let mut body = response.into_body().into_reader().take(MOST_COMPRESSED + 1);
    let mut out = Vec::new();
    let mut piece = [0u8; 64 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(CodecError::Cancelled);
        }
        let n = body.read(&mut piece).map_err(|e| failed(e.to_string()))?;
        if n == 0 {
            break;
        }
        out.extend_from_slice(&piece[..n]);
    }
    if out.len() as u64 > MOST_COMPRESSED {
        return Err(failed("it is larger than any library Cisco ships".into()));
    }
    Ok(out)
}

/// Writes `bytes` to `path` in `folder` through a hidden file renamed into place, so a
/// library half written is never found there.
fn keep(folder: &Path, path: &Path, bytes: &[u8]) -> Result<(), CodecError> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let failed = |e: std::io::Error| CodecError::Keep {
        folder: folder.to_owned(),
        why: e.to_string(),
    };
    std::fs::create_dir_all(folder).map_err(failed)?;
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let partial = folder.join(format!(".openh264.{}-{n}.partial", std::process::id()));
    let written = std::fs::write(&partial, bytes)
        .and_then(|()| std::fs::File::open(&partial)?.sync_all())
        .and_then(|()| std::fs::rename(&partial, path));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&partial);
        return Err(failed(e));
    }
    Ok(())
}

/// Loads the library at `path`, refusing any file whose hash Cisco did not publish.
pub fn load(path: &Path) -> Result<openh264::OpenH264API, CodecError> {
    openh264::OpenH264API::from_blob_path(path).map_err(|e| CodecError::Load {
        path: path.to_owned(),
        why: e.to_string(),
    })
}

/// `bytes`' SHA-256, in lower-case hex.
fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_for_should_know_macos_and_linux_on_both_processors() {
        for (os, arch) in [
            ("macos", "aarch64"),
            ("macos", "x86_64"),
            ("linux", "x86_64"),
            ("linux", "aarch64"),
        ] {
            let build = build_for(os, arch).map(|b| b.file);
            assert!(
                build.is_ok_and(|file| file.contains(VERSION)),
                "{os} {arch}"
            );
        }
    }

    #[test]
    fn build_for_should_refuse_a_computer_cisco_ships_nothing_for() {
        let refused = build_for("freebsd", "riscv64");
        assert!(matches!(refused, Err(CodecError::Unsupported { .. })));
    }

    #[test]
    fn url_should_name_the_compressed_file_on_the_server() {
        let build = Build {
            file: "libopenh264-2.6.0-mac-arm64.dylib",
            sha256: "",
        };
        assert_eq!(
            url("https://ciscobinary.openh264.org/", &build),
            "https://ciscobinary.openh264.org/libopenh264-2.6.0-mac-arm64.dylib.bz2"
        );
    }

    #[test]
    fn hex_should_be_the_sha256_of_the_bytes() {
        assert_eq!(
            hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
