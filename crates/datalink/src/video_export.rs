//! Video export on the data link (see `disrupt_video_export`): the window steps playback
//! of the recording open to each frame's moment, draws the dashboard, and sends the
//! frame's pixels here, where they are encoded on a thread of the export's own.
//!
//! An export belongs to the connection that started it: only that window draws its
//! frames, so when the connection ends the export is cancelled and nothing is left at
//! its destination.
//!
//! A frame travels from the window as a binary message laid out so, little endian;
//! written by `apps/desktop/src/lib/video-export/frames.ts`, so change both together,
//! and the magic number when the layout changes:
//!
//! | Offset | Size | What |
//! |---|---|---|
//! | 0 | 4 | magic, `DVF1` |
//! | 4 | 4 | an id the reply carries |
//! | 8 | 4 | the frame, counted from 0 |
//! | 12 | the rest | its RGBA pixels, row after row, `width × height × 4` bytes |

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use disrupt_live::Sources;
use disrupt_video_export::{Export, ExportError, Format, Palette, Settings, cisco};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedSender;

use crate::protocol::Reply;

/// The first four bytes of a frame from the window: `DVF1`.
pub(crate) const FRAME_MAGIC: [u8; 4] = *b"DVF1";

/// The longest a step may take: every processor taking a frame's messages.
const STEP_TIMEOUT: Duration = Duration::from_secs(20);
/// Frames that may wait for the encoder; the window waits for each to be taken.
const QUEUED_FRAMES: usize = 2;

/// Every request of this module, by `type`.
const TYPES: [&str; 5] = [
    "video_export",
    "video_export_step",
    "video_export_finish",
    "video_export_cancel",
    "video_export_state",
];

/// Where Cisco's H.264 library is kept: a folder of the app's data, or none, in which
/// case MP4 cannot be exported and the window is told why.
#[derive(Debug, Clone, Default)]
pub struct Codecs {
    folder: Option<PathBuf>,
}

impl Codecs {
    /// Kept in `folder`, made when first needed.
    pub fn at(folder: &Path) -> Self {
        Self {
            folder: Some(folder.to_owned()),
        }
    }

    /// Kept nowhere: MP4 is refused, GIF still works.
    pub fn off() -> Self {
        Self::default()
    }
}

/// One request about video export.
#[derive(Debug, Deserialize, PartialEq)]
#[serde(tag = "type")]
pub(crate) enum Request {
    /// Starts one.
    #[serde(rename = "video_export")]
    Start {
        id: u32,
        path: String,
        format: String,
        width: u32,
        height: u32,
        fps: u32,
        /// Frames the window will send, for saying how far it has gone.
        frames: u64,
        #[serde(default)]
        replace: bool,
        #[serde(default)]
        palette: Option<String>,
        #[serde(default)]
        dither: bool,
    },
    /// Steps playback to a frame's moment.
    #[serde(rename = "video_export_step")]
    Step { id: u32, at_ns: String },
    /// Ends the video once every frame sent is encoded.
    #[serde(rename = "video_export_finish")]
    Finish { id: u32 },
    /// Cancels it, leaving nothing at its destination.
    #[serde(rename = "video_export_cancel")]
    Cancel { id: u32 },
    /// Says how it stands.
    #[serde(rename = "video_export_state")]
    State { id: u32 },
}

/// The request in `text`, if it is one of this module's: `None` for any other.
pub(crate) fn parse(text: &str) -> Option<Result<Request, Reply>> {
    #[derive(Deserialize)]
    struct Tag<'a> {
        #[serde(rename = "type", borrow)]
        kind: Cow<'a, str>,
        #[serde(default)]
        id: Option<u32>,
    }
    let tag: Tag<'_> = serde_json::from_str(text).ok()?;
    if !TYPES.contains(&tag.kind.as_ref()) {
        return None;
    }
    Some(serde_json::from_str(text).map_err(|e| error(tag.id, &format!("malformed request: {e}"))))
}

fn error(id: Option<u32>, message: &str) -> Reply {
    Reply::Text(json!({"type": "error", "id": id, "message": message}).to_string())
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How an export stands.
#[derive(Debug, Clone, PartialEq)]
enum State {
    Idle,
    /// Fetching Cisco's library, or making the file.
    Preparing {
        path: PathBuf,
        fetching: bool,
    },
    /// Taking frames.
    Writing {
        path: PathBuf,
        frames: u64,
        total: u64,
    },
    Done {
        path: PathBuf,
        frames: u64,
        file_bytes: u64,
        took_ms: u64,
    },
    Failed {
        path: PathBuf,
        problem: String,
    },
    Cancelled,
}

impl State {
    fn json(&self) -> Value {
        match self {
            Self::Idle => json!({"state": "idle"}),
            Self::Preparing { path, fetching } => {
                json!({"state": "preparing", "path": path, "fetching": fetching})
            }
            Self::Writing {
                path,
                frames,
                total,
            } => json!({"state": "writing", "path": path, "frames": frames, "total": total}),
            Self::Done {
                path,
                frames,
                file_bytes,
                took_ms,
            } => json!({
                "state": "done",
                "path": path,
                "frames": frames,
                "file_bytes": file_bytes,
                "took_ms": took_ms,
            }),
            Self::Failed { path, problem } => {
                json!({"state": "failed", "path": path, "problem": problem})
            }
            Self::Cancelled => json!({"state": "cancelled"}),
        }
    }

    fn running(&self) -> bool {
        matches!(self, Self::Preparing { .. } | Self::Writing { .. })
    }
}

/// What the encoder's thread is given, in order.
enum Job {
    Frame {
        id: u32,
        index: u64,
        pixels: Vec<u8>,
    },
    Finish {
        id: u32,
    },
}

/// The export under way on one connection.
struct Running {
    jobs: SyncSender<Job>,
    cancel: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<()>,
}

/// One connection's video export: none, one under way, or how the last one ended.
pub(crate) struct Session {
    codecs: Arc<Codecs>,
    state: Arc<Mutex<State>>,
    running: Mutex<Option<Running>>,
    /// Where replies to frames and finishing go, out of order.
    replies: UnboundedSender<Reply>,
}

impl Session {
    pub(crate) fn new(codecs: Arc<Codecs>, replies: UnboundedSender<Reply>) -> Self {
        Self {
            codecs,
            state: Arc::new(Mutex::new(State::Idle)),
            running: Mutex::new(None),
            replies,
        }
    }

    fn reply(&self, id: u32) -> Reply {
        reply(id, &lock(&self.state))
    }

    /// Takes a frame sent as binary, if it is one; the reply comes once it is encoded.
    /// `None` when the message is not a frame at all.
    pub(crate) fn frame(&self, bytes: &[u8]) -> Option<Option<Reply>> {
        let (head, pixels) = bytes.split_at_checked(12)?;
        if head[..4] != FRAME_MAGIC {
            return None;
        }
        let word =
            |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        let (id, index) = (word(4), u64::from(word(8)));
        let Some(jobs) = lock(&self.running).as_ref().map(|r| r.jobs.clone()) else {
            return Some(Some(error(Some(id), "no video is being exported")));
        };
        let job = Job::Frame {
            id,
            index,
            pixels: pixels.to_vec(),
        };
        // Waits while the encoder has frames enough; the window waits for each reply.
        Some(match jobs.send(job) {
            Ok(()) => None,
            Err(_) => Some(self.reply(id)),
        })
    }

    /// Answers `request`, blocking: call it where blocking is allowed.
    pub(crate) fn answer(&self, sources: &Sources, request: Request) -> Option<Reply> {
        match request {
            Request::Start {
                id,
                path,
                format,
                width,
                height,
                fps,
                frames,
                replace,
                palette,
                dither,
            } => Some(self.start(
                id,
                Start {
                    path: PathBuf::from(path),
                    format,
                    width,
                    height,
                    fps,
                    frames,
                    replace,
                    palette,
                    dither,
                },
            )),
            Request::Step { id, at_ns } => {
                let Ok(at_ns) = at_ns.parse::<u64>() else {
                    return Some(error(Some(id), "at_ns must be a whole number in a string"));
                };
                Some(match sources.step(at_ns, STEP_TIMEOUT) {
                    Ok(Some(playback)) => Reply::Text(
                        json!({
                            "type": "video_export_stepped",
                            "id": id,
                            "playback": crate::source::playback_json(&playback),
                            "epoch": sources.status().epoch,
                        })
                        .to_string(),
                    ),
                    Ok(None) => error(
                        Some(id),
                        "the panels took longer than 20 s to take the messages up to this frame",
                    ),
                    Err(e) => error(Some(id), &e.to_string()),
                })
            }
            Request::Finish { id } => {
                let running = lock(&self.running);
                match running.as_ref() {
                    Some(running) if running.jobs.send(Job::Finish { id }).is_ok() => None,
                    _ => Some(self.reply(id)),
                }
            }
            Request::Cancel { id } => {
                self.cancel();
                Some(self.reply(id))
            }
            Request::State { id } => Some(self.reply(id)),
        }
    }

    fn start(&self, id: u32, start: Start) -> Reply {
        let mut running = lock(&self.running);
        if lock(&self.state).running() {
            return error(Some(id), "a video is already being exported");
        }
        if let Some(done) = running.take() {
            let _ = done.thread.join();
        }
        let settings = match start.settings() {
            Ok(settings) => settings,
            Err(problem) => return error(Some(id), &problem),
        };
        if let Err(problem) = settings.check() {
            return error(Some(id), &problem.to_string());
        }
        if !start.replace && start.path.exists() {
            return error(
                Some(id),
                &ExportError::Exists(start.path.clone()).to_string(),
            );
        }
        let fetching = settings.format == Format::Mp4
            && self
                .codecs
                .folder
                .as_deref()
                .is_some_and(|folder| !cisco::is_kept(folder));
        *lock(&self.state) = State::Preparing {
            path: start.path.clone(),
            fetching,
        };
        let (jobs, taken) = sync_channel(QUEUED_FRAMES);
        let cancel = Arc::new(AtomicBool::new(false));
        let work = Work {
            start,
            settings,
            codecs: Arc::clone(&self.codecs),
            state: Arc::clone(&self.state),
            cancel: Arc::clone(&cancel),
            replies: self.replies.clone(),
        };
        let spawned = std::thread::Builder::new()
            .name("disrupt-video-export".into())
            .spawn(move || work.run(&taken));
        match spawned {
            Ok(thread) => {
                *running = Some(Running {
                    jobs,
                    cancel,
                    thread,
                });
                self.reply(id)
            }
            Err(e) => {
                *lock(&self.state) = State::Idle;
                error(Some(id), &format!("the export could not start: {e}"))
            }
        }
    }

    /// Stops the export under way, if one is, and waits until its thread has left
    /// nothing at the destination. Blocks.
    pub(crate) fn cancel(&self) {
        let Some(running) = lock(&self.running).take() else {
            return;
        };
        running.cancel.store(true, Ordering::Relaxed);
        drop(running.jobs);
        let _ = running.thread.join();
        let mut state = lock(&self.state);
        if state.running() || matches!(*state, State::Cancelled) {
            *state = State::Cancelled;
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn reply(id: u32, state: &State) -> Reply {
    Reply::Text(json!({"type": "video_export", "id": id, "export": state.json()}).to_string())
}

/// What the window asked for.
struct Start {
    path: PathBuf,
    format: String,
    width: u32,
    height: u32,
    fps: u32,
    frames: u64,
    replace: bool,
    palette: Option<String>,
    dither: bool,
}

impl Start {
    fn settings(&self) -> Result<Settings, String> {
        let format = match self.format.as_str() {
            "mp4" => Format::Mp4,
            "gif" => Format::Gif,
            other => return Err(format!("`{other}` is not a format: `mp4` or `gif`")),
        };
        // A palette per frame unless one for the file is asked for: a dashboard's
        // colours change over a range (a camera's picture, a plot's new line), and a
        // palette made from the first frame has none of those that come later.
        let palette = match self.palette.as_deref() {
            None | Some("per_frame") => Palette::PerFrame,
            Some("global") => Palette::Global,
            Some(other) => {
                return Err(format!(
                    "`{other}` is not a palette: `global` or `per_frame`"
                ));
            }
        };
        if self.frames == 0 {
            return Err("a video needs at least one frame".into());
        }
        Ok(Settings {
            format,
            width: self.width,
            height: self.height,
            fps: self.fps,
            palette,
            dither: self.dither,
        })
    }
}

/// The export's own thread.
struct Work {
    start: Start,
    settings: Settings,
    codecs: Arc<Codecs>,
    state: Arc<Mutex<State>>,
    cancel: Arc<AtomicBool>,
    replies: UnboundedSender<Reply>,
}

impl Work {
    fn run(self, taken: &Receiver<Job>) {
        let path = self.start.path.clone();
        let failed = |problem: String| {
            *lock(&self.state) = State::Failed {
                path: path.clone(),
                problem,
            };
        };
        let began = Instant::now();
        let library = match self.settings.format {
            Format::Gif => None,
            Format::Mp4 => {
                let Some(folder) = self.codecs.folder.as_deref() else {
                    return failed(
                        "MP4 needs Cisco's H.264 library, and this app has no data folder to keep it in; export a GIF instead".into(),
                    );
                };
                match cisco::ensure(folder, &self.cancel) {
                    Ok(library) => Some(library),
                    Err(cisco::CodecError::Cancelled) => return,
                    Err(e) => return failed(e.to_string()),
                }
            }
        };
        let mut export = match Export::create(
            &path,
            &self.settings,
            self.start.replace,
            library.as_deref(),
        ) {
            Ok(export) => export,
            Err(e) => return failed(e.to_string()),
        };
        let total = self.start.frames;
        *lock(&self.state) = State::Writing {
            path: path.clone(),
            frames: 0,
            total,
        };
        while let Ok(job) = taken.recv() {
            if self.cancel.load(Ordering::Relaxed) {
                return;
            }
            match job {
                Job::Frame { id, index, pixels } => {
                    let pushed = if index == export.frames() {
                        export.push(&pixels).map_err(|e| e.to_string())
                    } else {
                        Err(format!(
                            "frame {index} came when frame {} was due",
                            export.frames()
                        ))
                    };
                    if let Err(problem) = pushed {
                        failed(problem);
                        self.send(Reply::Text(
                            json!({"type": "video_export_frame", "id": id, "export": lock(&self.state).json()})
                                .to_string(),
                        ));
                        return;
                    }
                    let state = State::Writing {
                        path: path.clone(),
                        frames: export.frames(),
                        total,
                    };
                    self.send(Reply::Text(
                        json!({"type": "video_export_frame", "id": id, "export": state.json()})
                            .to_string(),
                    ));
                    *lock(&self.state) = state;
                }
                Job::Finish { id } => {
                    let state = match export.finish() {
                        Ok(written) => State::Done {
                            path: written.path,
                            frames: written.frames,
                            file_bytes: written.file_bytes,
                            took_ms: began.elapsed().as_millis() as u64,
                        },
                        Err(e) => State::Failed {
                            path: path.clone(),
                            problem: e.to_string(),
                        },
                    };
                    self.send(reply(id, &state));
                    *lock(&self.state) = state;
                    return;
                }
            }
        }
    }

    fn send(&self, reply: Reply) {
        // Fails only once the window has gone, which leaves no one to tell.
        let _ = self.replies.send(reply);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_should_take_its_own_requests_and_leave_the_rest() {
        let ours = parse(r#"{"type":"video_export_step","id":3,"at_ns":"12"}"#);
        assert_eq!(
            ours.map(|r| r.ok()),
            Some(Some(Request::Step {
                id: 3,
                at_ns: "12".into()
            }))
        );
        assert!(parse(r#"{"type":"source_export","id":3}"#).is_none());
    }

    #[test]
    fn settings_should_refuse_an_unknown_format_or_palette() {
        let start = |format: &str, palette: Option<&str>| Start {
            path: PathBuf::from("/tmp/x"),
            format: format.into(),
            width: 64,
            height: 64,
            fps: 10,
            frames: 1,
            replace: false,
            palette: palette.map(str::to_owned),
            dither: false,
        };
        assert!(start("webm", None).settings().is_err());
        assert!(start("gif", Some("adaptive")).settings().is_err());
        assert_eq!(
            start("gif", Some("per_frame"))
                .settings()
                .map(|s| s.palette),
            Ok(Palette::PerFrame)
        );
    }

    #[test]
    fn frame_should_leave_a_binary_message_that_is_not_a_frame() {
        let (replies, _) = tokio::sync::mpsc::unbounded_channel();
        let session = Session::new(Arc::new(Codecs::off()), replies);
        assert!(session.frame(b"DPA1\0\0\0\0\0\0\0\0").is_none());
        assert!(session.frame(b"DVF1").is_none());
        assert!(matches!(
            session.frame(b"DVF1\x01\0\0\0\0\0\0\0rgba"),
            Some(Some(_))
        ));
    }
}
