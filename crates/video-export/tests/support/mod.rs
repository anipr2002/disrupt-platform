//! Reading videos back with ffprobe and ffmpeg, which are on the computers the tests run
//! on (macOS: `brew install ffmpeg`), and Cisco's library fetched once for the tests.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

/// What ffprobe says of a video's first stream.
#[derive(Debug, PartialEq)]
pub struct Probed {
    pub codec: String,
    pub width: u32,
    pub height: u32,
    /// Frames counted by decoding every one.
    pub frames: u64,
    /// The stream's frame rate, as a fraction.
    pub rate: String,
    /// The container's duration, in seconds.
    pub duration_s: f64,
}

/// Probes `path`, decoding every frame to count them.
pub fn probe(path: &Path) -> Probed {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-count_frames",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=codec_name,width,height,nb_read_frames,r_frame_rate:format=duration",
            "-of",
            "default=noprint_wrappers=1",
        ])
        .arg(path)
        .output()
        .expect("ffprobe runs");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let field = |name: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(&format!("{name}=")))
            .unwrap_or_default()
            .to_owned()
    };
    Probed {
        codec: field("codec_name"),
        width: field("width").parse().unwrap_or(0),
        height: field("height").parse().unwrap_or(0),
        frames: field("nb_read_frames").parse().unwrap_or(0),
        rate: field("r_frame_rate"),
        duration_s: field("duration").parse().unwrap_or(0.0),
    }
}

/// Frame `n` of `path` (counted from 0) decoded by ffmpeg to RGB, three bytes a pixel.
pub fn frame_rgb(path: &Path, n: u64) -> Vec<u8> {
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args([
            "-vf",
            &format!("select=eq(n\\,{n})"),
            "-frames:v",
            "1",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-",
        ])
        .output()
        .expect("ffmpeg runs");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

/// Cisco's library for this computer, fetched once into the build folder's scratch
/// space (`target/tmp/openh264`), which needs the internet the first time.
pub fn cisco_library() -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("openh264");
    disrupt_video_export::cisco::ensure(&folder, &AtomicBool::new(false))
        .expect("Cisco's library fetched (needs the internet the first time)")
}

/// A frame `width` × `height` of one colour.
pub fn flat(width: u32, height: u32, rgb: [u8; 3]) -> Vec<u8> {
    std::iter::repeat_n([rgb[0], rgb[1], rgb[2], 255], (width * height) as usize)
        .flatten()
        .collect()
}

/// The mean of each channel of the middle quarter of an RGB picture.
pub fn middle_mean(rgb: &[u8], width: u32, height: u32) -> [f64; 3] {
    let mut sum = [0f64; 3];
    let mut n = 0f64;
    for y in height / 4..height * 3 / 4 {
        for x in width / 4..width * 3 / 4 {
            let at = ((y * width + x) * 3) as usize;
            for c in 0..3 {
                sum[c] += f64::from(rgb[at + c]);
            }
            n += 1.0;
        }
    }
    sum.map(|s| s / n)
}

/// Whether two colours are within `tolerance` in every channel.
pub fn near(a: [f64; 3], b: [u8; 3], tolerance: f64) -> bool {
    (0..3).all(|c| (a[c] - f64::from(b[c])).abs() <= tolerance)
}
