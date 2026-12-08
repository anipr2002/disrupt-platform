//! Events: stretches of a recording's time with properties, as Foxglove's events are (a
//! start, an end and a map of strings; a moment is an event whose end is its start).
//!
//! A recording's events come from two places here, and a third in the data link:
//!
//! - **The recording itself**: MCAP metadata records that say when ([`in_metadata`]).
//!   MCAP has no record for events, so a record is read as one when it carries a start:
//!   `start_ns` in nanoseconds since the epoch, or `start_time` in seconds (decimals to
//!   the nanosecond); and an end the same way (`end_ns`, `end_time`), or a length
//!   (`duration_ns`, `duration` in seconds), or neither for a moment. The rest of the
//!   record is its properties, with the record's name as `name` unless it has one. These
//!   cannot be changed: the file is not written to.
//! - **Made here** ([`EventBook`]): kept beside the recording, not inside it, since a
//!   finished MCAP file cannot be added to without rewriting all of it (as with episodes,
//!   `docs/learnings.md`, 2026-11-17). One small JSON file per recording in the app's
//!   data folder, named by what the recording holds ([`recording_key`]), so a file
//!   moved or renamed keeps its events, until the platform (F6) holds them.
//! - The data link adds the episodes marked on the machine a recording the app made was
//!   of (`disrupt_recorder`).
//!
//! The event types ([`crate::event_types`]) are kept in the same folder, in `types.json`,
//! for every recording. An event made or changed here whose `type` names one is checked
//! against it.
//!
//! ```json
//! {"recording": {"files": ["run.mcap"], "start_ns": 1763400000000000000,
//!                "end_ns": 1763400020000000000},
//!  "next_id": 3,
//!  "events": [{"id": "2", "start_ns": 1763400004000000000,
//!              "end_ns": 1763400006500000000, "metadata": {"name": "slip"}}]}
//! ```

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};

use crate::event_types::{self, EventType, TYPE_KEY};

/// The most events kept for one recording.
pub const MOST_EVENTS: usize = 10_000;
/// The most properties one event has.
pub const MOST_PROPERTIES: usize = 64;
/// The longest a property's name may be, in characters.
pub const LONGEST_KEY: usize = 200;
/// The longest a property's value may be, in characters.
pub const LONGEST_VALUE: usize = 4_000;

/// Where an event came from, which says whether it can be changed here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventFrom {
    /// A metadata record in the recording: read only.
    Recording,
    /// Made here and kept beside the recording: can be changed and deleted.
    Kept,
    /// An episode marked on the machine the recording is of: changed where episodes are.
    Episode,
}

impl EventFrom {
    /// Its name on the wire.
    pub fn name(self) -> &'static str {
        match self {
            Self::Recording => "recording",
            Self::Kept => "kept",
            Self::Episode => "episode",
        }
    }
}

/// A stretch of a recording's time, with properties.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// Unique among the recording's events: `recording:<n>`, `kept:<n>`, `episode:<n>`.
    pub id: String,
    /// When it starts, in nanoseconds since the epoch.
    pub start_ns: u64,
    /// When it ends: its start, for a moment.
    pub end_ns: u64,
    /// Its properties, by name.
    pub metadata: BTreeMap<String, String>,
    /// Where it came from.
    pub from: EventFrom,
    /// The slot of the recording compared it belongs to (`B`, …), its times placed on
    /// the first's clock and its id behind `B/`; `None` for the first recording's. Only
    /// the first's can be changed.
    pub slot: Option<String>,
}

impl Event {
    /// The event as it is among recordings compared: in `slot`, moved by `shift_ns`.
    pub fn placed(mut self, slot: &str, shift_ns: i64) -> Self {
        self.id = format!("{slot}/{}", self.id);
        self.start_ns = self.start_ns.saturating_add_signed(shift_ns);
        self.end_ns = self.end_ns.saturating_add_signed(shift_ns);
        self.slot = Some(slot.to_owned());
        self
    }
}

/// Why an event could not be read, made, changed or deleted.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum EventError {
    /// This app was started without a folder to keep events in.
    #[error("this app keeps no events: it was started without a folder for them")]
    Off,
    /// No event of the recording has that id.
    #[error("the recording has no event `{0}`")]
    Unknown(String),
    /// The event came from somewhere it cannot be changed from.
    #[error("{0}")]
    Fixed(String),
    /// It ends before it starts.
    #[error("an event cannot end before it starts")]
    Backwards,
    /// A property breaks a limit, as said.
    #[error("{0}")]
    Property(String),
    /// The recording already has as many events as are kept.
    #[error("a recording keeps at most {MOST_EVENTS} events")]
    TooMany,
    /// The events file could not be read or written.
    #[error("{0}")]
    File(String),
    /// An event type could not be kept, or an event does not give what its type asks.
    #[error("{0}")]
    Type(String),
}

/// The events a recording carries in its metadata records, in the order it holds them.
pub fn in_metadata(records: &[disrupt_files::Metadata]) -> Vec<Event> {
    records
        .iter()
        .enumerate()
        .filter_map(|(i, record)| {
            let fields = &record.metadata;
            let start = time_of(fields, "start_ns", "start_time")?;
            let end = time_of(fields, "end_ns", "end_time")
                .or_else(|| {
                    let length = time_of(fields, "duration_ns", "duration")?;
                    start.checked_add(length)
                })
                .unwrap_or(start)
                .max(start);
            let mut metadata: BTreeMap<String, String> = fields
                .iter()
                .filter(|(key, _)| !TIME_KEYS.contains(&key.as_str()))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            if !record.name.is_empty() {
                metadata
                    .entry("name".to_owned())
                    .or_insert_with(|| record.name.clone());
            }
            Some(Event {
                id: format!("recording:{i}"),
                start_ns: start,
                end_ns: end,
                metadata,
                from: EventFrom::Recording,
                slot: None,
            })
        })
        .collect()
}

/// The keys of a metadata record that say when, which are not shown as properties.
const TIME_KEYS: [&str; 6] = [
    "start_ns",
    "start_time",
    "end_ns",
    "end_time",
    "duration_ns",
    "duration",
];

/// A time in nanoseconds from `ns` (a whole number) or `seconds` (decimals to the
/// nanosecond), whichever the record has.
fn time_of(fields: &BTreeMap<String, String>, ns: &str, seconds: &str) -> Option<u64> {
    if let Some(text) = fields.get(ns) {
        return text.trim().parse().ok();
    }
    nanoseconds(fields.get(seconds)?.trim())
}

/// Seconds written in decimal, such as `1763400000.25`, as nanoseconds, exactly.
fn nanoseconds(text: &str) -> Option<u64> {
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    if fraction.len() > 9 || !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let whole: u64 = if whole.is_empty() {
        0
    } else {
        whole.parse().ok()?
    };
    let fraction: u64 = format!("{fraction:0<9}").parse().ok()?;
    whole.checked_mul(1_000_000_000)?.checked_add(fraction)
}

/// What a recording is called by its events: a hash of what its files hold (their time
/// and every topic's count), so a file moved or renamed keeps its events, copies of one
/// recording share them, and two different recordings never do. Compared with another,
/// it is still called the same. The files' names are written inside, for a person
/// looking through the folder.
pub fn recording_key(recordings: &[&disrupt_files::Recording]) -> String {
    let summaries = recordings.iter().map(|r| r.summary());
    let start = summaries
        .clone()
        .filter_map(|s| s.time.as_ref().map(|t| *t.start()))
        .min();
    let end = summaries
        .clone()
        .filter_map(|s| s.time.as_ref().map(|t| *t.end()))
        .max();
    let mut counts: BTreeMap<&str, u64> = BTreeMap::new();
    for summary in summaries {
        for channel in &summary.channels {
            if let Some(count) = channel.message_count {
                *counts.entry(channel.channel.topic.as_str()).or_default() += count;
            }
        }
    }
    let mut hash = Fnv::default();
    if let (Some(start), Some(end)) = (start, end) {
        hash.add(&start.to_le_bytes());
        hash.add(&end.to_le_bytes());
    }
    for (topic, count) in counts {
        hash.add(topic.as_bytes());
        hash.add(&[0]);
        hash.add(&count.to_le_bytes());
    }
    format!("{:016x}", hash.0)
}

/// FNV-1a, 64 bits: the same on every computer and every build, as a file's name must be.
struct Fnv(u64);

impl Default for Fnv {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Fnv {
    fn add(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 ^= u64::from(byte);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// What a recording's events file says of the recording, for a person reading it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct About {
    /// The files' names, as they were when the first event was made.
    pub files: Vec<String>,
    /// When it starts and ends.
    pub start_ns: u64,
    /// When it ends.
    pub end_ns: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Kept {
    recording: About,
    next_id: u64,
    events: Vec<KeptEvent>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct KeptEvent {
    id: String,
    start_ns: u64,
    end_ns: u64,
    #[serde(default)]
    metadata: BTreeMap<String, String>,
}

impl KeptEvent {
    fn event(&self) -> Event {
        Event {
            id: format!("kept:{}", self.id),
            start_ns: self.start_ns,
            end_ns: self.end_ns,
            metadata: self.metadata.clone(),
            from: EventFrom::Kept,
            slot: None,
        }
    }
}

/// The events made in this app, one small JSON file per recording in a folder of their
/// own. Each file is read and written whole, under one lock.
#[derive(Debug, Default)]
pub struct EventBook {
    folder: Option<PathBuf>,
    lock: Mutex<()>,
}

fn lock(mutex: &Mutex<()>) -> MutexGuard<'_, ()> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl EventBook {
    /// Keeps events in `folder`, made when the first is.
    pub fn at(folder: &Path) -> Self {
        Self {
            folder: Some(folder.to_owned()),
            lock: Mutex::new(()),
        }
    }

    /// Keeps none.
    pub fn off() -> Self {
        Self::default()
    }

    /// Whether events can be made here.
    pub fn keeps(&self) -> bool {
        self.folder.is_some()
    }

    fn types_path(&self) -> Result<PathBuf, EventError> {
        let folder = self.folder.as_ref().ok_or(EventError::Off)?;
        Ok(folder.join(format!("{TYPES_KEY}.json")))
    }

    fn read_types(&self) -> Result<Vec<EventType>, EventError> {
        if !self.keeps() {
            return Ok(Vec::new());
        }
        let path = self.types_path()?;
        match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice::<KeptTypes>(&bytes)
                .map(|kept| kept.types)
                .map_err(|error| {
                    EventError::File(format!("{} cannot be read: {error}", path.display()))
                }),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(EventError::File(format!(
                "{} cannot be read: {error}",
                path.display()
            ))),
        }
    }

    /// The event types, in the order they were made. None when this app keeps none.
    /// Blocks.
    pub fn types(&self) -> Result<Vec<EventType>, EventError> {
        let _held = lock(&self.lock);
        self.read_types()
    }

    /// Makes a type (`was` none), or changes the one named `was`, and gives every type.
    /// A type renamed takes its events made here with it, in every recording's file.
    /// Blocks.
    pub fn save_type(
        &self,
        was: Option<&str>,
        changed: EventType,
    ) -> Result<Vec<EventType>, EventError> {
        let _held = lock(&self.lock);
        let types = self.read_types()?;
        let next = event_types::with_type(&types, was, changed).map_err(EventError::Type)?;
        write_json(
            &self.types_path()?,
            &KeptTypes {
                types: next.clone(),
            },
        )?;
        if let Some(was) = was {
            let at = types.iter().position(|t| t.name == was);
            if let Some(now) = at.and_then(|i| next.get(i)).filter(|t| t.name != was) {
                self.rename_type(was, &now.name)?;
            }
        }
        Ok(next)
    }

    /// Lets go of the type named `name`, and gives every type left. Its events keep their
    /// `type` and properties, as events of no type kept here. Blocks.
    pub fn delete_type(&self, name: &str) -> Result<Vec<EventType>, EventError> {
        let _held = lock(&self.lock);
        let mut types = self.read_types()?;
        let before = types.len();
        types.retain(|t| t.name != name);
        if types.len() == before {
            return Err(EventError::Type(format!("there is no type named `{name}`")));
        }
        write_json(
            &self.types_path()?,
            &KeptTypes {
                types: types.clone(),
            },
        )?;
        Ok(types)
    }

    /// Every event made here of the type `was` made of the type `name` instead, in each
    /// recording's file; a file that cannot be read is left as it is.
    fn rename_type(&self, was: &str, name: &str) -> Result<(), EventError> {
        let Some(folder) = &self.folder else {
            return Ok(());
        };
        let Ok(files) = std::fs::read_dir(folder) else {
            return Ok(());
        };
        for file in files.flatten() {
            let path = file.path();
            let Some(key) = path
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_suffix(".json"))
                .filter(|n| *n != TYPES_KEY)
            else {
                continue;
            };
            let Ok(mut kept) = self.read(key) else {
                continue;
            };
            let mut changed = false;
            for event in &mut kept.events {
                if event.metadata.get(TYPE_KEY).map(|t| t.trim()) == Some(was) {
                    event.metadata.insert(TYPE_KEY.to_owned(), name.to_owned());
                    changed = true;
                }
            }
            if changed {
                self.write(key, &kept)?;
            }
        }
        Ok(())
    }

    fn path(&self, key: &str) -> Result<PathBuf, EventError> {
        let folder = self.folder.as_ref().ok_or(EventError::Off)?;
        Ok(folder.join(format!("{key}.json")))
    }

    fn read(&self, key: &str) -> Result<Kept, EventError> {
        let path = self.path(key)?;
        match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|error| {
                EventError::File(format!("{} cannot be read: {error}", path.display()))
            }),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Kept::default()),
            Err(error) => Err(EventError::File(format!(
                "{} cannot be read: {error}",
                path.display()
            ))),
        }
    }

    fn write(&self, key: &str, kept: &Kept) -> Result<(), EventError> {
        write_json(&self.path(key)?, kept)
    }

    /// The events made for the recording `key`, by when they start. None when this app
    /// keeps none. Blocks.
    pub fn kept(&self, key: &str) -> Result<Vec<Event>, EventError> {
        if !self.keeps() {
            return Ok(Vec::new());
        }
        let _held = lock(&self.lock);
        let mut events: Vec<Event> = self
            .read(key)?
            .events
            .iter()
            .map(KeptEvent::event)
            .collect();
        events.sort_by_key(|event| (event.start_ns, event.end_ns));
        Ok(events)
    }

    /// Makes an event of the recording `key` (`id` none), or changes the one made here
    /// with `id`, from `start_ns` to `end_ns` with `metadata`, and says what it is now.
    /// Blocks.
    pub fn save(
        &self,
        key: &str,
        about: &About,
        id: Option<&str>,
        start_ns: u64,
        end_ns: u64,
        metadata: BTreeMap<String, String>,
    ) -> Result<Event, EventError> {
        if end_ns < start_ns {
            return Err(EventError::Backwards);
        }
        let metadata = checked(metadata)?;
        let _held = lock(&self.lock);
        let types = self.read_types()?;
        if let Some(typed) = event_types::type_of(&types, &metadata) {
            typed.check_event(&metadata).map_err(EventError::Type)?;
        }
        let mut kept = self.read(key)?;
        kept.recording = about.clone();
        let event = match id {
            None => {
                if kept.events.len() >= MOST_EVENTS {
                    return Err(EventError::TooMany);
                }
                kept.next_id = kept.next_id.max(1);
                let made = KeptEvent {
                    id: kept.next_id.to_string(),
                    start_ns,
                    end_ns,
                    metadata,
                };
                kept.next_id += 1;
                kept.events.push(made.clone());
                made
            }
            Some(id) => {
                let own = own_id(id)?;
                let found = kept
                    .events
                    .iter_mut()
                    .find(|event| event.id == own)
                    .ok_or_else(|| EventError::Unknown(id.to_owned()))?;
                found.start_ns = start_ns;
                found.end_ns = end_ns;
                found.metadata = metadata;
                found.clone()
            }
        };
        self.write(key, &kept)?;
        Ok(event.event())
    }

    /// Deletes the event made here with `id`. Blocks.
    pub fn delete(&self, key: &str, id: &str) -> Result<(), EventError> {
        let own = own_id(id)?;
        let _held = lock(&self.lock);
        let mut kept = self.read(key)?;
        let before = kept.events.len();
        kept.events.retain(|event| event.id != own);
        if kept.events.len() == before {
            return Err(EventError::Unknown(id.to_owned()));
        }
        self.write(key, &kept)
    }
}

/// What the types file is called, without `.json`: not a recording's key, which is hex.
const TYPES_KEY: &str = "types";

#[derive(Debug, Default, Serialize, Deserialize)]
struct KeptTypes {
    types: Vec<EventType>,
}

/// Writes `value` to `path` as JSON, beside it first and then moved over it, so a crash
/// leaves the old file or the new.
fn write_json(path: &Path, value: &impl Serialize) -> Result<(), EventError> {
    let failed = |error: &dyn std::fmt::Display| {
        EventError::File(format!("{} cannot be written: {error}", path.display()))
    };
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|e| failed(&e))?;
    }
    let text = serde_json::to_vec_pretty(value).map_err(|e| failed(&e))?;
    let fresh = path.with_extension("json.new");
    std::fs::write(&fresh, text).map_err(|e| failed(&e))?;
    std::fs::rename(&fresh, path).map_err(|e| failed(&e))
}

/// The number of an event made here, from its id; others cannot be changed here.
fn own_id(id: &str) -> Result<&str, EventError> {
    if let Some(own) = id.strip_prefix("kept:") {
        return Ok(own);
    }
    Err(EventError::Fixed(if id.contains('/') {
        "an event of the recording compared cannot be changed here; open it alone".into()
    } else if id.starts_with("recording:") {
        "an event the recording carries cannot be changed: the file is not written to".into()
    } else if id.starts_with("episode:") {
        "an episode is changed where episodes are, not here".into()
    } else {
        format!("the recording has no event `{id}`")
    }))
}

/// Properties as they are kept: names trimmed, none empty or repeated, within limits.
fn checked(metadata: BTreeMap<String, String>) -> Result<BTreeMap<String, String>, EventError> {
    if metadata.len() > MOST_PROPERTIES {
        return Err(EventError::Property(format!(
            "an event has at most {MOST_PROPERTIES} properties"
        )));
    }
    let mut kept = BTreeMap::new();
    for (key, value) in metadata {
        let key = key.trim().to_owned();
        if key.is_empty() {
            return Err(EventError::Property("a property needs a name".into()));
        }
        if key.chars().count() > LONGEST_KEY {
            return Err(EventError::Property(format!(
                "a property's name is at most {LONGEST_KEY} characters"
            )));
        }
        if value.chars().count() > LONGEST_VALUE {
            return Err(EventError::Property(format!(
                "`{key}` is longer than the {LONGEST_VALUE} characters a value may be"
            )));
        }
        if kept.insert(key.clone(), value).is_some() {
            return Err(EventError::Property(format!("`{key}` is given twice")));
        }
    }
    Ok(kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(name: &str, pairs: &[(&str, &str)]) -> disrupt_files::Metadata {
        disrupt_files::Metadata {
            name: name.to_owned(),
            metadata: pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        }
    }

    fn props(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn a_metadata_record_with_a_start_and_end_in_nanoseconds_should_be_an_event() {
        let events = in_metadata(&[record(
            "grasp",
            &[
                ("start_ns", "1763400004000000001"),
                ("end_ns", "1763400006500000000"),
                ("arm", "left"),
            ],
        )]);

        assert_eq!(
            events,
            [Event {
                id: "recording:0".into(),
                start_ns: 1_763_400_004_000_000_001,
                end_ns: 1_763_400_006_500_000_000,
                metadata: props(&[("arm", "left"), ("name", "grasp")]),
                from: EventFrom::Recording,
                slot: None,
            }]
        );
    }

    #[test]
    fn a_metadata_record_in_seconds_with_a_length_should_be_read_to_the_nanosecond() {
        let events = in_metadata(&[record(
            "event",
            &[
                ("start_time", "1763400004.25"),
                ("duration", "1.000000001"),
                ("name", "slip"),
            ],
        )]);

        assert_eq!(events[0].start_ns, 1_763_400_004_250_000_000);
        assert_eq!(events[0].end_ns, 1_763_400_005_250_000_001);
        assert_eq!(events[0].metadata, props(&[("name", "slip")]));
    }

    #[test]
    fn a_metadata_record_with_only_a_start_should_be_a_moment() {
        let events = in_metadata(&[record("", &[("start_ns", "40"), ("end_ns", "10")])]);

        assert_eq!((events[0].start_ns, events[0].end_ns), (40, 40));
        assert!(events[0].metadata.is_empty());
    }

    #[test]
    fn a_metadata_record_that_says_no_time_should_not_be_an_event() {
        let events = in_metadata(&[
            record("disrupt", &[("machine", "bench:8080"), ("started_ns", "5")]),
            record("event", &[("start_time", "1.2345678901")]),
            record("event", &[("start_ns", "soon")]),
            record("event", &[("start_ns", "7")]),
        ]);

        assert_eq!(events.len(), 1);
        assert_eq!(events[0].id, "recording:3");
    }

    /// A recording of `/a` and `/b`, `count` messages of `/a` from `start_ms`.
    fn written(folder: &Path, name: &str, start_ms: u64, count: u64) -> disrupt_files::Recording {
        let file = folder.join(name);
        crate::testing::write_mcap_topics(
            &file,
            &[
                (
                    "/a",
                    (0..count)
                        .map(|i| ((start_ms + i) * 1_000_000, 0.0))
                        .collect(),
                ),
                ("/b", vec![(start_ms * 1_000_000, 1.0)]),
            ],
        );
        disrupt_files::Recording::open(&file).expect("opens")
    }

    #[test]
    fn a_recordings_key_should_follow_what_it_holds_not_where_it_is() {
        let folder = tempfile::tempdir().expect("a folder");
        let one = written(folder.path(), "one.mcap", 5, 10);
        let moved = written(folder.path(), "renamed.mcap", 5, 10);
        let longer = written(folder.path(), "longer.mcap", 5, 11);
        let later = written(folder.path(), "later.mcap", 6, 10);

        let key = recording_key(&[&one]);

        assert_eq!(key.len(), 16);
        assert!(key.bytes().all(|b| b.is_ascii_hexdigit()), "{key}");
        assert_eq!(key, recording_key(&[&moved]));
        assert_ne!(key, recording_key(&[&longer]));
        assert_ne!(key, recording_key(&[&later]));
        assert_ne!(key, recording_key(&[&one, &later]));
    }

    #[test]
    fn an_event_of_a_recording_compared_should_be_in_its_slot_on_the_firsts_clock() {
        let event = in_metadata(&[record("lift", &[("start_ns", "100"), ("end_ns", "150")])])
            .remove(0)
            .placed("B", -40);

        assert_eq!(event.id, "B/recording:0");
        assert_eq!((event.start_ns, event.end_ns), (60, 110));
        assert_eq!(event.slot.as_deref(), Some("B"));
    }

    fn about() -> About {
        About {
            files: vec!["run.mcap".into()],
            start_ns: 0,
            end_ns: 100,
        }
    }

    #[test]
    fn events_made_should_be_kept_in_the_folder_and_read_back_in_order() {
        let folder = tempfile::tempdir().expect("a folder");
        let book = EventBook::at(&folder.path().join("events"));

        let later = book
            .save("run-1", &about(), None, 50, 60, props(&[("name", "b")]))
            .expect("made");
        let earlier = book
            .save("run-1", &about(), None, 10, 10, props(&[("name", "a")]))
            .expect("made");

        assert_eq!(
            (later.id.as_str(), earlier.id.as_str()),
            ("kept:1", "kept:2")
        );
        let again = EventBook::at(&folder.path().join("events"));
        assert_eq!(again.kept("run-1").expect("read"), [earlier, later]);
        assert_eq!(again.kept("run-2").expect("read"), []);
    }

    #[test]
    fn an_event_made_here_should_be_changed_and_deleted_by_its_id() {
        let folder = tempfile::tempdir().expect("a folder");
        let book = EventBook::at(folder.path());
        let made = book
            .save("k", &about(), None, 10, 20, props(&[("name", "a")]))
            .expect("made");

        let changed = book
            .save(
                "k",
                &about(),
                Some(&made.id),
                12,
                30,
                props(&[("name", "slip ")]),
            )
            .expect("changed");
        assert_eq!((changed.start_ns, changed.end_ns), (12, 30));
        assert_eq!(book.kept("k").expect("read"), [changed]);

        book.delete("k", &made.id).expect("deleted");
        assert_eq!(book.kept("k").expect("read"), []);
        assert_eq!(
            book.delete("k", &made.id),
            Err(EventError::Unknown(made.id.clone()))
        );
        // Deleted, its number is not given again.
        let next = book
            .save("k", &about(), None, 1, 2, BTreeMap::new())
            .expect("made");
        assert_eq!(next.id, "kept:2");
    }

    #[test]
    fn events_from_elsewhere_should_be_refused_saying_where_they_are_changed() {
        let folder = tempfile::tempdir().expect("a folder");
        let book = EventBook::at(folder.path());

        let from_file = book.delete("k", "recording:0");
        let episode = book.save("k", &about(), Some("episode:3"), 1, 2, BTreeMap::new());

        assert!(
            matches!(&from_file, Err(EventError::Fixed(why)) if why.contains("not written to")),
            "{from_file:?}"
        );
        assert!(
            matches!(&episode, Err(EventError::Fixed(why)) if why.contains("where episodes are")),
            "{episode:?}"
        );
    }

    #[test]
    fn an_event_should_be_refused_when_it_ends_before_it_starts_or_breaks_a_limit() {
        let folder = tempfile::tempdir().expect("a folder");
        let book = EventBook::at(folder.path());

        assert_eq!(
            book.save("k", &about(), None, 5, 4, BTreeMap::new()),
            Err(EventError::Backwards)
        );
        assert!(matches!(
            book.save("k", &about(), None, 1, 2, props(&[(" ", "x")])),
            Err(EventError::Property(_))
        ));
        assert!(matches!(
            book.save("k", &about(), None, 1, 2, props(&[("a", "x"), ("a ", "y")])),
            Err(EventError::Property(why)) if why.contains("twice")
        ));
        let long = "x".repeat(LONGEST_VALUE + 1);
        assert!(matches!(
            book.save("k", &about(), None, 1, 2, props(&[("note", &long)])),
            Err(EventError::Property(_))
        ));
    }

    #[test]
    fn a_book_that_keeps_nothing_should_list_none_and_refuse_to_make_one() {
        let book = EventBook::off();

        assert_eq!(book.kept("k").expect("read"), []);
        assert_eq!(
            book.save("k", &about(), None, 1, 2, BTreeMap::new()),
            Err(EventError::Off)
        );
    }

    fn slip_type(name: &str) -> EventType {
        use crate::event_types::{PropertyDef, PropertyKind};
        EventType {
            name: name.into(),
            color: 1,
            properties: vec![PropertyDef {
                key: "surface".into(),
                kind: PropertyKind::Select,
                required: true,
                options: vec!["tile".into(), "carpet".into()],
            }],
        }
    }

    #[test]
    fn types_should_be_kept_in_the_folder_in_the_order_made() {
        let folder = tempfile::tempdir().expect("a folder");
        let book = EventBook::at(folder.path());
        assert_eq!(book.types().expect("read"), []);

        book.save_type(None, slip_type("slip")).expect("made");
        book.save_type(None, slip_type("fall")).expect("made");

        let again = EventBook::at(folder.path());
        let names: Vec<String> = again
            .types()
            .expect("read")
            .into_iter()
            .map(|t| t.name)
            .collect();
        assert_eq!(names, ["slip", "fall"]);
    }

    #[test]
    fn an_event_of_a_type_should_be_refused_until_it_gives_what_the_type_asks() {
        let folder = tempfile::tempdir().expect("a folder");
        let book = EventBook::at(folder.path());
        book.save_type(None, slip_type("slip")).expect("made");

        let missing = book.save("k", &about(), None, 1, 2, props(&[("type", "slip")]));
        assert_eq!(
            missing,
            Err(EventError::Type(
                "`surface` is required by the type `slip`".into()
            ))
        );
        let made = book.save(
            "k",
            &about(),
            None,
            1,
            2,
            props(&[("type", "slip"), ("surface", "tile")]),
        );
        assert!(made.is_ok(), "{made:?}");
        // A type no longer kept asks nothing.
        let untyped = book.save("k", &about(), None, 1, 2, props(&[("type", "trip")]));
        assert!(untyped.is_ok(), "{untyped:?}");
    }

    #[test]
    fn a_type_renamed_should_take_its_events_made_here_with_it() {
        let folder = tempfile::tempdir().expect("a folder");
        let book = EventBook::at(folder.path());
        book.save_type(None, slip_type("slip")).expect("made");
        let typed = props(&[("type", "slip"), ("surface", "tile")]);
        book.save("run-a", &about(), None, 1, 2, typed.clone())
            .expect("made");
        book.save("run-b", &about(), None, 3, 4, typed)
            .expect("made");
        book.save("run-b", &about(), None, 5, 6, props(&[("type", "fall")]))
            .expect("made");

        book.save_type(Some("slip"), slip_type("skid"))
            .expect("renamed");

        let type_in = |key: &str| -> Vec<String> {
            book.kept(key)
                .expect("read")
                .into_iter()
                .map(|e| e.metadata.get("type").cloned().unwrap_or_default())
                .collect()
        };
        assert_eq!(type_in("run-a"), ["skid"]);
        assert_eq!(type_in("run-b"), ["skid", "fall"]);
    }

    #[test]
    fn a_type_let_go_should_leave_its_events_as_they_were() {
        let folder = tempfile::tempdir().expect("a folder");
        let book = EventBook::at(folder.path());
        book.save_type(None, slip_type("slip")).expect("made");
        book.save(
            "k",
            &about(),
            None,
            1,
            2,
            props(&[("type", "slip"), ("surface", "tile")]),
        )
        .expect("made");

        assert_eq!(book.delete_type("slip").expect("deleted"), []);
        assert_eq!(book.kept("k").expect("read")[0].metadata["type"], "slip");
        assert_eq!(
            book.delete_type("slip"),
            Err(EventError::Type("there is no type named `slip`".into()))
        );
    }

    #[test]
    fn a_book_that_keeps_nothing_should_list_no_types_and_refuse_to_make_one() {
        let book = EventBook::off();

        assert_eq!(book.types().expect("read"), []);
        assert_eq!(
            book.save_type(None, slip_type("slip")),
            Err(EventError::Off)
        );
    }
}
