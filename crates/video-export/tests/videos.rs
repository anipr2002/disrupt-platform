//! Videos written here, read back by ffprobe and ffmpeg: frame count, size, rate,
//! duration, and a known colour where it was put. The MP4 tests fetch Cisco's library
//! once into `target/tmp/openh264`, which needs the internet the first time; the GIF
//! tests need nothing.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use disrupt_video_export::{Export, Format, Palette, Settings};
use support::{cisco_library, flat, frame_rgb, middle_mean, near, probe};

/// The colours each frame cycles through: indigo, the app's live colour, then red,
/// green and a grey.
const COLOURS: [[u8; 3]; 4] = [[79, 70, 229], [220, 38, 38], [22, 163, 74], [115, 115, 115]];

fn settings(format: Format, width: u32, height: u32, fps: u32) -> Settings {
    Settings {
        format,
        width,
        height,
        fps,
        palette: Palette::Global,
        dither: false,
    }
}

fn write(
    path: &std::path::Path,
    settings: &Settings,
    frames: u64,
    codec: Option<&std::path::Path>,
) {
    let mut export = Export::create(path, settings, false, codec).expect("created");
    for n in 0..frames {
        let colour = COLOURS[(n as usize / 3) % COLOURS.len()];
        export
            .push(&flat(settings.width, settings.height, colour))
            .expect("pushed");
    }
    let written = export.finish().expect("finished");
    assert_eq!(written.frames, frames);
    assert_eq!(
        written.file_bytes,
        std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
    );
}

#[test]
fn an_mp4_should_play_back_every_frame_at_its_size_rate_and_duration() {
    let library = cisco_library();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("range.mp4");
    write(
        &path,
        &settings(Format::Mp4, 320, 180, 30),
        45,
        Some(&library),
    );
    let probed = probe(&path);
    assert_eq!(
        (
            probed.codec.as_str(),
            probed.width,
            probed.height,
            probed.frames,
            probed.rate.as_str()
        ),
        ("h264", 320, 180, 45, "30/1")
    );
    assert!((probed.duration_s - 1.5).abs() < 0.01, "{probed:?}");
}

#[test]
fn an_mp4_should_keep_each_frame_s_colour_within_a_few_levels() {
    let library = cisco_library();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("colours.mp4");
    write(
        &path,
        &settings(Format::Mp4, 160, 120, 10),
        12,
        Some(&library),
    );
    // Frames 3 to 5 are red and 6 to 8 green.
    for (n, colour) in [(4, COLOURS[1]), (7, COLOURS[2])] {
        let mean = middle_mean(&frame_rgb(&path, n), 160, 120);
        assert!(
            near(mean, colour, 6.0),
            "frame {n}: {mean:?} against {colour:?}"
        );
    }
}

#[test]
fn a_gif_should_play_back_every_frame_at_its_size_and_duration() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("range.gif");
    write(&path, &settings(Format::Gif, 120, 90, 10), 15, None);
    let probed = probe(&path);
    assert_eq!(
        (
            probed.codec.as_str(),
            probed.width,
            probed.height,
            probed.frames
        ),
        ("gif", 120, 90, 15)
    );
    assert!((probed.duration_s - 1.5).abs() < 0.011, "{probed:?}");
}

#[test]
fn a_gif_at_thirty_frames_a_second_should_last_its_length_to_the_hundredth() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("thirty.gif");
    write(&path, &settings(Format::Gif, 32, 32, 30), 60, None);
    let probed = probe(&path);
    assert_eq!(probed.frames, 60);
    assert!((probed.duration_s - 2.0).abs() < 0.011, "{probed:?}");
}

#[test]
fn a_gif_should_keep_each_frame_s_colour_with_either_palette() {
    let dir = tempfile::tempdir().unwrap();
    for (palette, dither) in [(Palette::PerFrame, false), (Palette::PerFrame, true)] {
        let path = dir.path().join(format!("{palette:?}-{dither}.gif"));
        let mut asked = settings(Format::Gif, 64, 48, 10);
        asked.palette = palette;
        asked.dither = dither;
        write(&path, &asked, 9, None);
        for (n, colour) in [(1, COLOURS[0]), (4, COLOURS[1]), (7, COLOURS[2])] {
            let mean = middle_mean(&frame_rgb(&path, n), 64, 48);
            assert!(
                near(mean, colour, 4.0),
                "{palette:?} dither {dither}, frame {n}: {mean:?} against {colour:?}"
            );
        }
    }
}

#[test]
fn a_gif_with_one_palette_should_keep_the_colours_of_its_first_frame() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("global.gif");
    let asked = settings(Format::Gif, 64, 48, 10);
    let mut export = Export::create(&path, &asked, false, None).unwrap();
    // The first frame holds all four colours, in bands; the rest are each one of them.
    let mut first = Vec::new();
    for y in 0..48 {
        for _ in 0..64 {
            let c = COLOURS[y / 12];
            first.extend_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    export.push(&first).unwrap();
    for colour in COLOURS {
        export.push(&flat(64, 48, colour)).unwrap();
    }
    export.finish().unwrap();
    for (n, colour) in COLOURS.iter().enumerate() {
        let mean = middle_mean(&frame_rgb(&path, n as u64 + 1), 64, 48);
        assert!(
            near(mean, *colour, 4.0),
            "frame {}: {mean:?} against {colour:?}",
            n + 1
        );
    }
}
