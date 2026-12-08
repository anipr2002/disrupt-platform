//! What encoding costs a frame: a dashboard-like picture (white, hairlines, a plot's
//! line, a camera's picture that changes colour) encoded to a GIF with a palette per
//! frame and one for the file, and to an MP4 at 1080p, timed frame by frame.
//!
//! `cargo run --release -p disrupt-video-export --example encode_bench -- <folder>`: the
//! folder holds Cisco's library (fetched there the first time, which needs the
//! internet) and the videos, written and then removed.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use disrupt_video_export::{Export, Format, Palette, Settings, cisco};

/// Frame `n` of a picture like a dashboard's, `width` × `height` RGBA.
fn frame(n: u32, width: u32, height: u32) -> Vec<u8> {
    let mut rgba = vec![255u8; (width * height * 4) as usize];
    let mut put = |x: u32, y: u32, c: [u8; 3]| {
        if x < width && y < height {
            let at = ((y * width + x) * 4) as usize;
            rgba[at..at + 3].copy_from_slice(&c);
        }
    };
    // Hairlines between three panels.
    for y in 0..height {
        put(width / 3, y, [228, 228, 231]);
        put(2 * width / 3, y, [228, 228, 231]);
    }
    // A plot's line, moving on with each frame.
    for x in 0..width / 3 {
        let phase = (x + n * 4) as f32 / 40.0;
        let y = (height as f32 / 2.0 + phase.sin() * height as f32 / 4.0) as u32;
        for dy in 0..2 {
            put(x, y + dy, [99, 102, 241]);
        }
    }
    // A camera's picture, its colour changing every 30 frames, with some grain.
    let colours = [[239, 68, 68], [34, 197, 94], [59, 130, 246], [245, 158, 11]];
    let colour = colours[((n / 30) % 4) as usize];
    for y in height / 4..3 * height / 4 {
        for x in width / 3 + 8..2 * width / 3 - 8 {
            let grain = ((x * 7 + y * 13 + n) % 9) as u8;
            put(x, y, colour.map(|c: u8| c.saturating_sub(grain)));
        }
    }
    // A 3D view: a grey gradient.
    for y in 0..height {
        for x in 2 * width / 3 + 1..width {
            let g = 200 + (y * 40 / height) as u8;
            put(x, y, [g, g, g]);
        }
    }
    rgba
}

fn run(folder: &Path, name: &str, settings: &Settings, library: Option<&Path>, frames: u32) {
    let path = folder.join(name);
    let pictures: Vec<Vec<u8>> = (0..frames)
        .map(|n| frame(n, settings.width, settings.height))
        .collect();
    let began = Instant::now();
    let mut export = Export::create(&path, settings, true, library).expect("created");
    let mut each = Vec::with_capacity(frames as usize);
    for picture in &pictures {
        let at = Instant::now();
        export.push(picture).expect("pushed");
        each.push(at.elapsed().as_secs_f64() * 1000.0);
    }
    let finishing = Instant::now();
    let written = export.finish().expect("finished");
    let finish_ms = finishing.elapsed().as_secs_f64() * 1000.0;
    let total = began.elapsed().as_secs_f64();
    each.sort_by(f64::total_cmp);
    let median = each[each.len() / 2];
    let p95 = each[(each.len() * 95 / 100).min(each.len() - 1)];
    println!(
        "{name}: {}x{} at {} fps, {frames} frames: {median:.1} ms a frame (p95 {p95:.1}), finish {finish_ms:.0} ms, {:.0} frames/s, {} bytes",
        settings.width,
        settings.height,
        settings.fps,
        f64::from(frames) / total,
        written.file_bytes
    );
    std::fs::remove_file(&path).expect("removed");
}

fn main() {
    let folder = std::env::args().nth(1).expect("a folder");
    let folder = Path::new(&folder);
    std::fs::create_dir_all(folder).expect("made");
    let library = cisco::ensure(folder, &AtomicBool::new(false)).expect("Cisco's library");
    let gif = |palette, dither| Settings {
        format: Format::Gif,
        width: 640,
        height: 340,
        fps: 15,
        palette,
        dither,
    };
    run(
        folder,
        "per-frame.gif",
        &gif(Palette::PerFrame, false),
        None,
        60,
    );
    run(
        folder,
        "per-frame-dither.gif",
        &gif(Palette::PerFrame, true),
        None,
        60,
    );
    run(folder, "global.gif", &gif(Palette::Global, false), None, 60);
    let mp4 = Settings {
        format: Format::Mp4,
        width: 1920,
        height: 1020,
        fps: 30,
        palette: Palette::Global,
        dither: false,
    };
    run(folder, "1080p.mp4", &mp4, Some(&library), 120);
}
