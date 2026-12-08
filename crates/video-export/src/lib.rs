//! Video export: frames of a dashboard, as RGBA pixels, encoded to a video file.
//!
//! # Where the frames come from
//!
//! The window draws them (`apps/desktop/src/lib/video-export/`); this crate only
//! encodes. Each frame is drawn at one moment of the range, exactly, not recorded off
//! the screen:
//!
//! 1. **Stepping.** Playback is paused and stepped from moment to moment
//!    (`disrupt_live`'s `step`): every message logged up to the frame's moment is handed
//!    to the panels' processors, with no restart in between, as playing would hand them,
//!    and the step is answered only once every processor has taken them. Stepping
//!    rather than seeking keeps what panels gather over time (a log's lines, a plot
//!    played back from a user script) as playing shows it.
//! 2. **Settling.** Each panel then asks its processor again and draws. A frame is taken
//!    once every panel with something to ask has asked since the step and been answered
//!    and drawn, and nothing is still being asked: a barrier over the panels' own
//!    questions (`settle.ts`), so no panel needs to know it is being filmed.
//! 3. **Composing.** The dashboard's element is painted into one canvas at the export's
//!    size (`paint.ts`, with WebGL canvases drawn again just before, `redraw.ts`): each canvas (2D and WebGL alike) copied at its place, and
//!    the DOM around and inside the panels (titles, text, borders, backgrounds) painted
//!    from its computed styles. WebKit's own snapshot of the page was ruled out: Tauri
//!    gives no portable one, WKWebView's `takeSnapshot` and WebKitGTK's `get_snapshot`
//!    are reached only through `unsafe` the workspace forbids, and neither exists in
//!    the browser the end-to-end tests drive. Painting in the window works the same on
//!    macOS and Linux and in every test.
//! 4. **Encoding.** The pixels go to the engine over the data link, binary, a frame at a
//!    time, each answered once encoded, so the window never runs ahead of the encoder;
//!    here they are encoded on the export's own thread.
//!
//! # How fast
//!
//! Measured 2026-12-08 on the owner's M-series laptop, a 10 s range of a dashboard of a
//! Plot, an Image and a 3D panel (`e2e/live-video-export.spec.ts` with
//! `BENCH_VIDEO=1`; WebKit as the end-to-end tests drive it, the engine a debug build):
//!
//! | | MP4, 2058 × 1080, 30 fps | GIF, 640 × 336, 15 fps |
//! |---|---|---|
//! | frames | 301 in 68.7 s: 4.4 a second | 151 in 21.1 s: 7.1 a second |
//! | a frame, median (p95) | 174 ms (391) | 111 ms (321) |
//! | stepping | 1 ms (4) | 1 ms (2) |
//! | settling | 82 ms (297) | 87 ms (298) |
//! | painting | 19 ms (23) | 5 ms (6) |
//! | sending and encoding | 69 ms (94) | 18 ms (21) |
//! | file | 311 kB | 1.86 MB |
//!
//! Encoding alone (`examples/encode_bench.rs`, release): 16.7 ms a 1080p H.264 frame,
//! 12.3 ms a 640 × 340 GIF frame with a palette per frame (15.6 dithered), 1.3 ms with
//! one palette for the file; 55, 15.6, 44 and 3.9 ms in a debug build. So settling,
//! the panels asking and drawing again, sets the pace, not the encoder. Before
//! settling waited only for the video's own panels and for slow pollers at most
//! 250 ms, it took a second a frame.
//!
//! # On Linux
//!
//! Nothing here is macOS's own: the frames are painted in the page, which WebKitGTK
//! does as WebKit does, and Cisco publishes Linux builds for x86-64 and arm64. Not yet
//! tried there: loading Cisco's library from the data folder, and the speed.
//!
//! # What is written
//!
//! - **MP4**: H.264 through Cisco's own OpenH264 library ([`cisco`]), fetched once into
//!   the app's data folder and checked against the hash Cisco published, in an MP4 with
//!   its index first, every frame one tick of a timescale equal to the frame rate.
//!   Sizes must be even (4:2:0).
//! - **GIF**: through the `gif` crate, with a palette per frame or one for the file, and
//!   dithering ([`gif`](crate::Palette)). Nothing is fetched.
//!
//! Either is written to a hidden partial file beside the destination, renamed over it
//! only once whole and synced; dropping an [`Export`] unfinished (a cancel, a failure)
//! removes it, so nothing half written is ever left at the destination.

pub mod cisco;
mod gif;
mod h264;
mod mp4;

use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub use cisco::CodecError;
pub use gif::{MOST_GIF_FPS, Palette};

/// The file a video is written as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// H.264 in MP4.
    Mp4,
    /// An animated GIF.
    Gif,
}

/// The smallest side of a frame, in pixels.
pub const LEAST_SIDE: u32 = 16;
/// The largest side of a frame: UHD's width, the most OpenH264 encodes.
pub const MOST_SIDE: u32 = 3840;
/// The most the shorter side of an MP4's frame may be: UHD's height.
pub const MOST_SHORT_SIDE: u32 = 2160;
/// The most frames a second.
pub const MOST_FPS: u32 = 60;

/// What a video is made of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// Its file format.
    pub format: Format,
    /// Each frame's width, in pixels.
    pub width: u32,
    /// Each frame's height, in pixels.
    pub height: u32,
    /// Frames a second.
    pub fps: u32,
    /// A GIF's colours; ignored for MP4.
    pub palette: Palette,
    /// Whether a GIF's colours are dithered; ignored for MP4.
    pub dither: bool,
}

impl Settings {
    /// Says what is wrong with these settings, if anything.
    pub fn check(&self) -> Result<(), ExportError> {
        let wrong = |why: String| Err(ExportError::Settings(why));
        for (side, name) in [(self.width, "width"), (self.height, "height")] {
            if !(LEAST_SIDE..=MOST_SIDE).contains(&side) {
                return wrong(format!(
                    "the {name} must be from {LEAST_SIDE} to {MOST_SIDE} pixels, not {side}"
                ));
            }
            if self.format == Format::Mp4 && side % 2 != 0 {
                return wrong(format!("an MP4's {name} must be even, not {side}"));
            }
        }
        if self.format == Format::Mp4 && self.width.min(self.height) > MOST_SHORT_SIDE {
            return wrong(format!(
                "an MP4 is at most {MOST_SIDE} × {MOST_SHORT_SIDE} pixels, not {} × {}",
                self.width, self.height
            ));
        }
        let most = match self.format {
            Format::Mp4 => MOST_FPS,
            Format::Gif => MOST_GIF_FPS,
        };
        if !(1..=most).contains(&self.fps) {
            return wrong(format!(
                "the frame rate must be from 1 to {most} a second, not {}",
                self.fps
            ));
        }
        Ok(())
    }

    /// The bytes one frame of RGBA pixels takes.
    pub fn frame_bytes(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }
}

/// Why a video could not be written.
#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    /// The settings cannot make a video.
    #[error("{0}")]
    Settings(String),
    /// A file is already where the video would go.
    #[error("{} already exists: choose another name, or replace it", .0.display())]
    Exists(PathBuf),
    /// Writing the file failed.
    #[error("{} could not be written: {why}", .path.display())]
    Write {
        /// The destination.
        path: PathBuf,
        /// Why, as the system said.
        why: String,
    },
    /// The H.264 encoder is missing or would not start.
    #[error(transparent)]
    Codec(#[from] CodecError),
    /// Encoding a frame failed.
    #[error("frame {frame} could not be encoded: {why}")]
    Encode {
        /// The frame, counted from 0.
        frame: u64,
        /// Why, as the encoder said.
        why: String,
    },
    /// A frame of the wrong size was given.
    #[error("a frame must be {expected} bytes of RGBA, not {got}")]
    FrameSize {
        /// What the settings make a frame.
        expected: usize,
        /// What was given.
        got: usize,
    },
    /// The video has no frames.
    #[error("a video needs at least one frame")]
    Empty,
}

/// A video written whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// Where it is.
    pub path: PathBuf,
    /// Its frames.
    pub frames: u64,
    /// Its size on disk.
    pub file_bytes: u64,
}

/// A file being written, removed when dropped unless it was kept.
struct Partial {
    path: PathBuf,
    kept: bool,
}

impl Drop for Partial {
    fn drop(&mut self) {
        if !self.kept {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// The hidden file written in place of `path` until it is whole, with `what` naming its
/// part: beside it, so the rename does not cross file systems.
fn hidden_beside(path: &Path, what: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = path
        .file_name()
        .map_or_else(|| "video".into(), |name| name.to_string_lossy());
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    path.with_file_name(format!(".{name}.{}-{n}.{what}", std::process::id()))
}

enum Encoding {
    Mp4 {
        h264: Box<h264::H264>,
        track: mp4::Track,
        /// The encoded frames, before the index is known.
        samples: BufWriter<File>,
        scratch: Partial,
    },
    Gif(Box<gif::GifWriter<BufWriter<File>>>),
}

/// A video being written, a frame at a time. Dropped before [`Export::finish`], it
/// leaves nothing behind.
pub struct Export {
    path: PathBuf,
    settings: Settings,
    partial: Partial,
    encoding: Encoding,
    frames: u64,
}

impl std::fmt::Debug for Export {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Export")
            .field("path", &self.path)
            .field("settings", &self.settings)
            .field("frames", &self.frames)
            .finish_non_exhaustive()
    }
}

impl Export {
    /// Starts a video at `path` made as `settings` says. `replace` lets it go over a
    /// file already there once it is whole. An MP4 needs Cisco's library, loaded from
    /// `codec` ([`cisco::ensure`] gives it).
    pub fn create(
        path: &Path,
        settings: &Settings,
        replace: bool,
        codec: Option<&Path>,
    ) -> Result<Self, ExportError> {
        settings.check()?;
        if !replace && path.exists() {
            return Err(ExportError::Exists(path.to_owned()));
        }
        let failed = |e: std::io::Error| ExportError::Write {
            path: path.to_owned(),
            why: e.to_string(),
        };
        let partial = Partial {
            path: hidden_beside(path, "partial"),
            kept: false,
        };
        let file = File::create_new(&partial.path).map_err(failed)?;
        let encoding = match settings.format {
            Format::Mp4 => {
                let library = codec.ok_or_else(|| {
                    ExportError::Settings("an MP4 needs Cisco's H.264 library".into())
                })?;
                let api = cisco::load(library)?;
                let h264 = h264::H264::new(api, settings.width, settings.height, settings.fps)
                    .map_err(|why| ExportError::Encode { frame: 0, why })?;
                let scratch = Partial {
                    path: hidden_beside(path, "frames"),
                    kept: false,
                };
                let samples = BufWriter::new(File::create_new(&scratch.path).map_err(failed)?);
                drop(file);
                Encoding::Mp4 {
                    h264: Box::new(h264),
                    track: mp4::Track {
                        width: settings.width,
                        height: settings.height,
                        fps: settings.fps,
                        ..mp4::Track::default()
                    },
                    samples,
                    scratch,
                }
            }
            Format::Gif => Encoding::Gif(Box::new(gif::GifWriter::new(
                BufWriter::new(file),
                settings.width as u16,
                settings.height as u16,
                settings.fps,
                settings.palette,
                settings.dither,
            ))),
        };
        Ok(Self {
            path: path.to_owned(),
            settings: settings.clone(),
            partial,
            encoding,
            frames: 0,
        })
    }

    /// The settings it is written with.
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Frames written so far.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Adds a frame: `rgba` is its pixels, four bytes each, row after row.
    pub fn push(&mut self, rgba: &[u8]) -> Result<(), ExportError> {
        let expected = self.settings.frame_bytes();
        if rgba.len() != expected {
            return Err(ExportError::FrameSize {
                expected,
                got: rgba.len(),
            });
        }
        let frame = self.frames;
        let encode = |why: String| ExportError::Encode { frame, why };
        match &mut self.encoding {
            Encoding::Mp4 {
                h264,
                track,
                samples,
                ..
            } => {
                let nals = h264.encode(rgba).map_err(encode)?;
                track.push(nals, samples).map_err(|e| ExportError::Write {
                    path: self.path.clone(),
                    why: e.to_string(),
                })?;
            }
            Encoding::Gif(writer) => writer.push(rgba).map_err(encode)?,
        }
        self.frames += 1;
        Ok(())
    }

    /// Ends the video: written whole, synced and renamed into place.
    pub fn finish(self) -> Result<Written, ExportError> {
        let Self {
            path,
            mut partial,
            encoding,
            frames,
            ..
        } = self;
        if frames == 0 {
            return Err(ExportError::Empty);
        }
        let failed = |e: std::io::Error| ExportError::Write {
            path: path.clone(),
            why: e.to_string(),
        };
        let file = match encoding {
            Encoding::Mp4 {
                track,
                samples,
                scratch,
                ..
            } => {
                let mut samples = samples.into_inner().map_err(|e| failed(e.into_error()))?;
                let mut out = BufWriter::new(
                    std::fs::OpenOptions::new()
                        .write(true)
                        .truncate(true)
                        .open(&partial.path)
                        .map_err(failed)?,
                );
                track.finish(&mut samples, &mut out).map_err(failed)?;
                drop(scratch);
                out.into_inner().map_err(|e| failed(e.into_error()))?
            }
            Encoding::Gif(writer) => {
                let out = writer.finish().map_err(|why| ExportError::Write {
                    path: path.clone(),
                    why,
                })?;
                out.into_inner().map_err(|e| failed(e.into_error()))?
            }
        };
        file.sync_all().map_err(failed)?;
        let file_bytes = file.metadata().map_err(failed)?.len();
        drop(file);
        std::fs::rename(&partial.path, &path).map_err(failed)?;
        partial.kept = true;
        Ok(Written {
            path,
            frames,
            file_bytes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn check_should_refuse_an_odd_mp4_size_but_not_an_odd_gif() {
        let mp4 = settings(Format::Mp4, 641, 360, 30).check();
        let gif = settings(Format::Gif, 641, 360, 30).check();
        assert!(matches!(mp4, Err(ExportError::Settings(_))) && gif.is_ok());
    }

    #[test]
    fn check_should_refuse_a_gif_faster_than_browsers_play_one() {
        let refused = settings(Format::Gif, 320, 240, 60).check();
        let allowed = settings(Format::Mp4, 320, 240, 60).check();
        assert!(matches!(refused, Err(ExportError::Settings(_))) && allowed.is_ok());
    }

    #[test]
    fn check_should_refuse_sides_out_of_bounds() {
        for (format, w, h) in [
            (Format::Gif, 8, 240),
            (Format::Gif, 320, 5000),
            (Format::Mp4, 2400, 2400),
        ] {
            assert!(settings(format, w, h, 10).check().is_err(), "{w}×{h}");
        }
    }

    #[test]
    fn create_should_refuse_a_file_already_there_unless_asked_to_replace_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("taken.gif");
        std::fs::write(&path, b"kept").unwrap();
        let gif = settings(Format::Gif, 16, 16, 10);
        let refused = Export::create(&path, &gif, false, None);
        assert!(matches!(refused, Err(ExportError::Exists(_))));
        let mut export = Export::create(&path, &gif, true, None).unwrap();
        export.push(&[0; 16 * 16 * 4]).unwrap();
        export.finish().unwrap();
        assert_ne!(std::fs::read(&path).unwrap(), b"kept");
    }

    #[test]
    fn dropping_an_unfinished_export_should_leave_nothing_in_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cancelled.gif");
        let mut export =
            Export::create(&path, &settings(Format::Gif, 16, 16, 10), false, None).unwrap();
        export.push(&[0; 16 * 16 * 4]).unwrap();
        drop(export);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn push_should_refuse_a_frame_of_the_wrong_size() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wrong.gif");
        let mut export =
            Export::create(&path, &settings(Format::Gif, 16, 16, 10), false, None).unwrap();
        let refused = export.push(&[0; 10]);
        assert!(matches!(
            refused,
            Err(ExportError::FrameSize {
                expected: 1024,
                got: 10
            })
        ));
    }

    #[test]
    fn finish_should_refuse_a_video_of_no_frames_and_leave_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("empty.gif");
        let export =
            Export::create(&path, &settings(Format::Gif, 16, 16, 10), false, None).unwrap();
        assert!(matches!(export.finish(), Err(ExportError::Empty)));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn create_should_refuse_an_mp4_without_cisco_s_library() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("no-codec.mp4");
        let refused = Export::create(&path, &settings(Format::Mp4, 16, 16, 10), false, None);
        assert!(matches!(refused, Err(ExportError::Settings(_))));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
