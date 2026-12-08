//! What a panel's Rust side is: a [`Processor`], given every message of the topics its
//! panels want, told when to start over, and asked by its panels for what they draw.
//!
//! This is the contract every panel is built on. It stays the same whatever the source:
//! a live connection (foxglove_bridge, rosbridge) or files played back.
//!
//! - **Messages.** A panel says which topics it wants (`Viewer::want`), and the source
//!   takes those topics and no others. Every message of every topic any panel wants is
//!   handed to every processor, in log-time order (arrival order for a live source), as
//!   its bytes with the [`Topic`] that decodes them ([`Message`]). Each processor has a
//!   thread of its own and is given what arrived since it last looked, in one batch
//!   ([`Processor::take`]): a slow one holds up no other and never the source. One that
//!   falls so far behind that more than [`dispatch::MOST_QUEUED_BYTES`] wait for it has
//!   the newest left out and counted, and says so in Problems.
//! - **Starting over.** A seek, another source, or a connection made again restarts
//!   every processor ([`Processor::restart`]), on its own thread, after the messages
//!   before it and before those after it. Messages still waiting from before are
//!   dropped. After a seek, and when a file is opened, the next messages are each wanted
//!   topic's latest message at or before the new time, as Foxglove gives a panel after a
//!   seek, so latched state such as `/tf_static` or a map still shows. Every restart
//!   counts one more on the source's epoch, which every answer carries.
//! - **Answers.** A panel asks its processor through one request on the data link,
//!   naming the processor and carrying a JSON body (`Viewer::ask`). The processor answers
//!   on a blocking thread ([`Processor::ask`]), with JSON or with bytes for bulk data
//!   such as pixels or points ([`Answer`]); it may wait there, briefly, for a message
//!   that has not come yet.
//!
//! A processor is shared by every panel and every renderer: it keeps what it needs by
//! topic, or by panel ([`Panel`]) where panels differ, and is told when a panel goes
//! ([`Processor::forget`]). It reaches the engine and the source through its
//! [`Context`].
//!
//! # Adding a panel's processor
//!
//! A module here, and one line in [`PROCESSORS`]. Nothing else changes: no request on
//! the data link, no arm in a match. A processor that keeps each wanted topic's newest
//! message count and answers with it:
//!
//! ```
//! use std::collections::HashMap;
//! use std::sync::{Arc, Mutex};
//!
//! use disrupt_live::processor::{Answer, Asked, Context, Message, Processor, Restart};
//!
//! #[derive(Default)]
//! struct Counts(Mutex<HashMap<String, u64>>);
//!
//! impl Processor for Counts {
//!     fn take(&self, messages: &[Message]) {
//!         let mut counts = self.0.lock().unwrap();
//!         for message in messages {
//!             *counts.entry(message.topic.name.to_string()).or_default() += 1;
//!         }
//!     }
//!
//!     fn restart(&self, _: &Restart) {
//!         self.0.lock().unwrap().clear();
//!     }
//!
//!     fn ask(&self, asked: &Asked<'_>) -> Result<Answer, String> {
//!         let topic = asked.body["topic"].as_str().ok_or("say which topic")?;
//!         let count = self.0.lock().unwrap().get(topic).copied().unwrap_or(0);
//!         Ok(Answer::Json(serde_json::json!({ "count": count })))
//!     }
//! }
//!
//! fn make(_: &Context) -> Arc<dyn Processor> {
//!     Arc::new(Counts::default())
//! }
//! # let _ = make;
//! ```
//!
//! and in [`PROCESSORS`], `("counts", counts::make),`. The panel, in TypeScript
//! (`apps/desktop/src/lib/live/panel-data.ts`):
//!
//! ```ts
//! data.want(["/odom"]);
//! const { count } = (await data.ask("counts", { topic: "/odom" })) as { count: number };
//! ```

mod audio;
mod diagnostics;
pub(crate) mod dispatch;
mod frames;
mod graph;
mod image;
mod log;
mod map;
mod performance;
mod plot;
mod raw;
mod scripts;
mod signals;
mod states;
mod three_d;
mod timeline;
mod two_d_plot;
mod values;
mod video;

use std::collections::BTreeSet;
use std::sync::Arc;

use bytes::Bytes;
use disrupt_engine::Engine;
use serde_json::Value as Json;

use crate::problems::Problem;
use crate::source::SourceView;
use crate::topic::Topic;

pub use plot::LOAD_WHOLE_RANGE_MOST;
pub use scripts::TAKE_MAGIC;

/// Makes a processor, once, when the data link starts.
pub type Make = fn(&Context) -> Arc<dyn Processor>;

/// Every processor, by the name panels ask for it by. Adding a panel's processor is one
/// line here.
pub const PROCESSORS: &[(&str, Make)] = &[
    // Raw Messages: a topic's latest message, cut down for the screen.
    ("raw_messages", raw::make),
    // Plot: message paths read into engine signals, and paths checked as they are typed.
    ("plot", plot::make),
    // Image: a topic's latest picture, as pixels at the size the panel shows it.
    ("image", image::make),
    // Frames and readings of the engine's signals, for panels that plot them.
    ("signals", signals::make),
    // 3D: transforms, the robot from its URDF, and scans, clouds and markers placed by them.
    ("three_d", three_d::make),
    // Log: log messages kept as rows, filtered, and only the rows shown sent.
    ("log", log::make),
    // Gauge, Indicator and Table: the latest value at a message path.
    ("values", values::make),
    // State Transitions: each path's changes of value over time.
    ("state_transitions", states::make),
    // Diagnostics: the latest status of each hardware id and name.
    ("diagnostics", diagnostics::make),
    // Transform Tree: every frame with its parent and latest transform.
    ("transform_tree", frames::make),
    // Topic Graph: the live source's nodes, topics and services.
    ("topic_graph", graph::make),
    // Map: GNSS fixes and GeoJSON thinned to the region shown, and map tiles kept on disk.
    ("map", map::make),
    // Image, for compressed video: the frames since the latest keyframe, untouched, for
    // the panel to decode.
    ("video", video::make),
    // The timeline: every topic as a track of where its messages are, and its gaps.
    ("timeline", timeline::make),
    // Audio: raw audio's samples handed on to play, and its waveform per pixel.
    ("audio", audio::make),
    // User scripts: their inputs handed to the page decoded, and the source's types.
    ("user_scripts", scripts::make),
    // Playback Performance: messages and bytes a second reaching the panels, and seeks.
    ("playback_performance", performance::make),
    // 2D Plot: the lines, points and polygons of the latest message at a path.
    ("two_d_plot", two_d_plot::make),
];

/// What a processor reaches: the engine, and the source as it is now.
#[derive(Clone)]
pub struct Context {
    /// Where plotted numbers go, and where frames are drawn from.
    pub engine: Arc<Engine>,
    /// The source as it is now, whichever it is.
    pub source: SourceView,
}

/// One message of a topic a panel wants.
#[derive(Debug, Clone)]
pub struct Message {
    /// Its topic, with the decoder that reads it.
    pub topic: Arc<Topic>,
    /// When it was logged, in nanoseconds: the server's clock for a live source, the
    /// recording's log time for a file.
    pub log_time: u64,
    /// When this app received it, in nanoseconds since 1970; for a file, when it was
    /// handed on.
    pub received_ns: i64,
    /// Its bytes, as the source sent or stored them. A slice of what arrived, never a
    /// copy.
    pub data: Bytes,
}

/// Why processors start over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// Another source was opened, or the source was closed.
    Opened,
    /// A recording was moved to another time, by a seek or by looping to its start.
    Seek,
    /// A live connection was lost and made again: the topics are offered again under new
    /// channels, and nothing arrived in between.
    Reconnected,
}

impl Why {
    /// Its name on the wire.
    pub fn name(self) -> &'static str {
        match self {
            Why::Opened => "opened",
            Why::Seek => "seek",
            Why::Reconnected => "reconnected",
        }
    }
}

/// Starting over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restart {
    /// Why.
    pub why: Why,
    /// For a recording, the time it is at now, in nanoseconds.
    pub at_ns: Option<u64>,
    /// The source's epoch from now on.
    pub epoch: u64,
}

/// One panel, in one renderer.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Panel {
    /// The renderer, one per connection to the data link.
    pub viewer: u64,
    /// The panel's own id, as its renderer names it.
    pub id: Arc<str>,
}

/// A panel's question.
#[derive(Debug)]
pub struct Asked<'a> {
    /// Who asks.
    pub panel: &'a Panel,
    /// What it asks, as the processor defines it.
    pub body: &'a Json,
    /// The topics this panel wants now.
    pub wants: &'a BTreeSet<String>,
}

/// A processor's answer.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    /// Sent as JSON text.
    Json(Json),
    /// Sent as bytes, laid out as the processor and its panel agree, for bulk data such
    /// as pixels or points.
    Binary(Vec<u8>),
}

/// A panel's Rust side.
pub trait Processor: Send + Sync + 'static {
    /// Messages of the topics panels want, in log-time order, on this processor's own
    /// thread.
    fn take(&self, messages: &[Message]);

    /// Starts over, on this processor's own thread, between the messages before and
    /// after.
    fn restart(&self, restart: &Restart) {
        let _ = restart;
    }

    /// Answers a panel, on a blocking thread. May wait, briefly, for messages to come.
    fn ask(&self, asked: &Asked<'_>) -> Result<Answer, String>;

    /// The panel has gone, or wants nothing any more.
    fn forget(&self, panel: &Panel) {
        let _ = panel;
    }

    /// What went wrong with the messages it was given, for Problems.
    fn problems(&self) -> Vec<Problem> {
        Vec::new()
    }
}
