//! Recordings played back as the source: MCAP files, ROS 1 bags, ROS 2 bags in SQLite and
//! PX4 ULog files (`disrupt_files`), on this computer or at an `http://` or `https://`
//! URL, one or several merged into one by log time.
//!
//! Playback follows Foxglove's. A clock runs at a speed from 0.01× to 5× ([`SPEEDS`]),
//! and a thread of its own hands the processors every message of a wanted topic once
//! the clock reaches its log time, in log-time order. Pausing stops the clock; a seek
//! moves it, restarts the processors and gives them each wanted topic's latest message
//! at or before the new time, so latched data such as `/tf_static` or a map shows at
//! once; opening does the same at the recording's start. At the end, playback loops to
//! the start when looping is on, and otherwise pauses there. A topic wanted while paused
//! or playing is given its latest message at once in the same way.
//!
//! A range (a stretch chosen on the timeline) holds playback to it, as an editor plays
//! from its in point to its out point: playing from outside it starts at its start, and
//! at its end playback pauses, or loops to its start when looping is on. Seeking
//! anywhere is still allowed.
//!
//! Reading blocks, and is done only on the player's thread and on the panels' own; what
//! is read ahead is bounded by bytes (`disrupt_files::READ_AHEAD`). The topic list gives
//! each topic's rate over the whole recording, from the counts the files hold, since
//! nothing has to be subscribed to know it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use disrupt_files::{Channel, Http, Placing, Recording, Source, Topics};

use crate::problems::{Kind as ProblemKind, Level, Problem};
use crate::processor::{Message, Why};
use crate::source::{Compared, Feed, Recorded};
use crate::sources::{Kind, State, Status, TopicInfo, lock, now_ns};
use crate::topic::{SchemaRef, Topic};

/// The speeds playback offers, as Foxglove's playback bar does.
pub const SPEEDS: [f64; 11] = [0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 0.8, 1.0, 2.0, 3.0, 5.0];
/// Messages handed to the processors in one go, at most.
const MOST_AT_ONCE: usize = 4096;
/// The longest the player sleeps before looking at the clock again while playing.
const MOST_SLEEP: Duration = Duration::from_millis(50);

/// Where playback of the files stands.
#[derive(Debug, Clone, PartialEq)]
pub struct Playback {
    /// The log time of the recording's first message, in nanoseconds.
    pub start_ns: u64,
    /// The log time of its last message.
    pub end_ns: u64,
    /// The time the clock shows now: every message logged by then has been handed on.
    pub at_ns: u64,
    /// Whether the clock is running.
    pub playing: bool,
    /// How fast the clock runs against real time.
    pub speed: f64,
    /// Whether playback starts again at the start when it reaches the end.
    pub looping: bool,
    /// The stretch playback is held to, when one is chosen: its start and end, within
    /// the recording, the start before the end.
    pub range_ns: Option<(u64, u64)>,
}

/// A change to playback; what is left out stays as it is. A seek comes first, then the
/// rest, so `{seek, playing: true}` plays from the time sought.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlaybackChange {
    /// Runs or stops the clock. Playing at the end starts again from the start.
    pub playing: Option<bool>,
    /// Moves the clock to this log time, kept within the recording.
    pub seek_ns: Option<u64>,
    /// Runs the clock at this speed, kept within 0.01× and 5×.
    pub speed: Option<f64>,
    /// Loops at the end, or not.
    pub looping: Option<bool>,
    /// Holds playback to a stretch (`Some(Some((start, end)))`, in either order, kept
    /// within the recording), or lets it go (`Some(None)`). A stretch of no length lets
    /// it go too.
    pub range_ns: Option<Option<(u64, u64)>>,
}

/// A recording to compare with the first, as asked for: its files, and how far to slide
/// it from starting when the first does.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Compare {
    /// Its files, opened as [`open_recorded`] opens the first's.
    pub paths: Vec<String>,
    /// How far later it is placed than starting with the first, in nanoseconds.
    pub offset_ns: i64,
}

/// Opens each of `paths` (a file, a ROS 2 bag's folder, or an `http://`, `https://` or
/// `file://` URL) as one source. Blocks.
#[cfg(test)]
pub(crate) fn open_recorded(paths: &[String]) -> Result<Recorded, String> {
    open_compared(paths, &[])
}

/// Opens `paths` as [`open_recorded`] does, with each of `others` compared with it: in a
/// slot of its own (B, C, …), its topics behind `//B`, its start placed on the first's
/// and slid by its offset. Blocks.
pub(crate) fn open_compared(paths: &[String], others: &[Compare]) -> Result<Recorded, String> {
    let first = open_group(paths)?;
    let start_of = |group: &[Recording]| {
        let starts = group
            .iter()
            .filter_map(|r| r.summary().time.as_ref().map(|t| *t.start()));
        let ends = group
            .iter()
            .filter_map(|r| r.summary().time.as_ref().map(|t| *t.end()));
        (starts.min().unwrap_or(0), ends.max().unwrap_or(0))
    };
    let (first_start, _) = start_of(&first);
    let mut groups = vec![(first, Placing::default())];
    let mut compared = Vec::new();
    for (i, other) in others.iter().enumerate() {
        if other.paths.is_empty() {
            return Err("Choose at least one file to compare".into());
        }
        let group = open_group(&other.paths)?;
        let (start_ns, end_ns) = start_of(&group);
        let shift = (i128::from(first_start) - i128::from(start_ns) + i128::from(other.offset_ns))
            .clamp(i128::from(i64::MIN), i128::from(i64::MAX));
        let shift_ns = i64::try_from(shift).unwrap_or(0);
        let slot = char::from(b'B' + u8::try_from(i.min(24)).unwrap_or(24)).to_string();
        let prefix = format!("//{slot}");
        compared.push(Compared {
            slot,
            prefix: prefix.clone(),
            paths: other.paths.clone(),
            offset_ns: other.offset_ns,
            shift_ns,
            start_ns,
            end_ns,
        });
        groups.push((group, Placing { prefix, shift_ns }));
    }
    let files = Source::compared(groups);
    let summary = files.summary();
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    for channel in &summary.channels {
        if let Some(count) = channel.message_count {
            *counts.entry(channel.channel.topic.clone()).or_default() += count;
        }
    }
    Ok(Recorded {
        time: summary.time.clone(),
        counts,
        files,
        compared,
    })
}

/// The recordings at `paths`, opened.
fn open_group(paths: &[String]) -> Result<Vec<Recording>, String> {
    let mut recordings = Vec::new();
    for path in paths {
        let path = path.trim();
        if path.starts_with("http://") || path.starts_with("https://") {
            recordings
                .push(Recording::open_url(path, &Http::default()).map_err(|e| e.to_string())?);
            continue;
        }
        let local = PathBuf::from(path.strip_prefix("file://").unwrap_or(path));
        if local.is_dir() {
            let inside = bag_folder(&local)?;
            for file in inside {
                recordings.push(Recording::open(&file).map_err(|e| e.to_string())?);
            }
        } else {
            recordings.push(Recording::open(&local).map_err(|e| e.to_string())?);
        }
    }
    Ok(recordings)
}

/// The recordings in a ROS 2 bag's folder: its `.db3` and `.mcap` files, by name.
fn bag_folder(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = std::fs::read_dir(folder)
        .map_err(|error| format!("could not read {}: {error}", folder.display()))?;
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e == "db3" || e == "mcap")
        })
        .collect();
    files.sort();
    if files.is_empty() {
        return Err(format!(
            "{} holds no .db3 or .mcap file to open",
            folder.display()
        ));
    }
    Ok(files)
}

/// How a channel is told apart when its pointer is not the one the summary gave.
type ChannelKey = (String, String, String, String);

fn key_of(channel: &Channel) -> ChannelKey {
    let (name, encoding) = channel
        .schema
        .as_ref()
        .map_or((String::new(), String::new()), |schema| {
            (schema.name.clone(), schema.encoding.clone())
        });
    (
        channel.topic.clone(),
        channel.message_encoding.clone(),
        name,
        encoding,
    )
}

/// One topic for each channel of the recordings: the same channel in two files, or a
/// topic recorded on two channels with the same type, shares one.
struct Cards {
    /// Each topic by name: the first channel's, which the topic list shows.
    topics: BTreeMap<Arc<str>, Arc<Topic>>,
    /// Each channel's topic, by what tells channels apart.
    by_key: HashMap<ChannelKey, Arc<Topic>>,
    /// Each channel's topic, by the channel's address, the quick way.
    by_pointer: Mutex<HashMap<usize, Arc<Topic>>>,
    /// Topics recorded on channels of more than one type.
    mixed: BTreeSet<String>,
}

impl Cards {
    fn of(recorded: &Recorded) -> Self {
        let summary = recorded.files.summary();
        let mut topics: BTreeMap<Arc<str>, Arc<Topic>> = BTreeMap::new();
        let mut by_key: HashMap<ChannelKey, Arc<Topic>> = HashMap::new();
        let mut by_pointer = HashMap::new();
        let mut mixed = BTreeSet::new();
        for listed in &summary.channels {
            let channel = &listed.channel;
            let key = key_of(channel);
            let topic = by_key
                .entry(key)
                .or_insert_with(|| {
                    Arc::new(match &listed.unreadable {
                        Some(why) => Topic::unreadable(&channel.topic, why.to_string()),
                        None => Topic::new(
                            &channel.topic,
                            &channel.message_encoding,
                            channel.schema.as_ref().map(|schema| SchemaRef {
                                name: &schema.name,
                                encoding: &schema.encoding,
                                data: &schema.data,
                            }),
                        ),
                    })
                })
                .clone();
            by_pointer.insert(Arc::as_ptr(channel) as usize, Arc::clone(&topic));
            match topics.get(channel.topic.as_str()) {
                Some(first) if !Arc::ptr_eq(first, &topic) => {
                    mixed.insert(channel.topic.clone());
                }
                Some(_) => {}
                None => {
                    topics.insert(Arc::clone(&topic.name), topic);
                }
            }
        }
        Self {
            topics,
            by_key,
            by_pointer: Mutex::new(by_pointer),
            mixed,
        }
    }

    /// The topic of a message on `channel`.
    fn topic(&self, channel: &Arc<Channel>) -> Arc<Topic> {
        let pointer = Arc::as_ptr(channel) as usize;
        if let Some(topic) = lock(&self.by_pointer).get(&pointer) {
            return Arc::clone(topic);
        }
        let topic = self
            .by_key
            .get(&key_of(channel))
            .cloned()
            .unwrap_or_else(|| {
                Arc::new(Topic::new(
                    &channel.topic,
                    &channel.message_encoding,
                    channel.schema.as_ref().map(|schema| SchemaRef {
                        name: &schema.name,
                        encoding: &schema.encoding,
                        data: &schema.data,
                    }),
                ))
            });
        lock(&self.by_pointer).insert(pointer, Arc::clone(&topic));
        topic
    }
}

/// The topics of the recordings, one per name.
#[cfg(test)]
pub(crate) fn topics_of(recorded: &Recorded) -> Vec<Arc<Topic>> {
    Cards::of(recorded).topics.into_values().collect()
}

/// The clock and what the player is asked to do.
#[derive(Debug)]
struct Clock {
    playing: bool,
    speed: f64,
    looping: bool,
    /// The stretch playback is held to.
    range: Option<(u64, u64)>,
    /// Where the clock stood when it last started or stopped, or was moved.
    at_ns: u64,
    /// When it last started, while it runs.
    since: Option<Instant>,
    /// A seek to make, before anything else.
    seek: Option<u64>,
    /// A step to make while paused: every message up to this time handed on, with no
    /// restart, as playing to it would ([`Files::stepper`]).
    step: Option<u64>,
    /// Steps made since the files were opened, so one waiting for its own knows it.
    steps_done: u64,
    /// The topics panels want changed.
    wanted_changed: bool,
    stop: bool,
    /// Why reading the files last failed.
    failed: Option<String>,
}

impl Clock {
    /// The time the clock shows now, kept within the recording.
    fn now(&self, end_ns: u64) -> u64 {
        match self.since {
            Some(since) if self.playing => {
                let run = since.elapsed().as_secs_f64() * self.speed * 1e9;
                // Rounded down, so a message is never handed on before its time.
                let run = if run.is_finite() && run > 0.0 {
                    run as u64
                } else {
                    0
                };
                self.at_ns.saturating_add(run).min(end_ns)
            }
            _ => self.at_ns,
        }
    }

    /// Where playing stops, or loops from: the range's end while the clock stands
    /// before it, otherwise the recording's.
    fn stop_at(&self, end_ns: u64) -> u64 {
        match self.range {
            Some((_, to)) if self.at_ns <= to => to,
            _ => end_ns,
        }
    }

    /// The time the clock shows now, kept within the range it plays.
    fn shown(&self, end_ns: u64) -> u64 {
        self.now(self.stop_at(end_ns))
    }

    /// Stops or starts the clock where it is.
    fn set_playing(&mut self, playing: bool, end_ns: u64) {
        self.at_ns = self.shown(end_ns);
        self.playing = playing;
        self.since = playing.then(Instant::now);
    }
}

struct Shared {
    start_ns: u64,
    end_ns: u64,
    clock: Mutex<Clock>,
    wake: Condvar,
    /// Woken each time a step is done.
    stepped: Condvar,
}

impl Shared {
    fn playback(&self, clock: &Clock) -> Playback {
        Playback {
            start_ns: self.start_ns,
            end_ns: self.end_ns,
            at_ns: clock.shown(self.end_ns),
            playing: clock.playing,
            speed: clock.speed,
            looping: clock.looping,
            range_ns: clock.range,
        }
    }
}

/// How far the player has gone and how far behind the clock it ran, for measuring.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlayerStats {
    /// Messages handed to the processors.
    pub delivered: u64,
    /// The furthest a message was handed on after the clock reached it, in nanoseconds
    /// of the recording's time.
    pub most_behind_ns: u64,
}

/// Recordings open as the source, and the thread that plays them back.
pub(crate) struct Files {
    paths: Vec<String>,
    name: String,
    recorded: Arc<Recorded>,
    cards: Arc<Cards>,
    feed: Feed,
    shared: Arc<Shared>,
    stats: Arc<Mutex<PlayerStats>>,
    opened_ns: i64,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Files {
    /// Takes up `recorded` as the source, paused at its start, with each wanted topic's
    /// first message handed on, and starts its player.
    pub(crate) fn start(
        paths: Vec<String>,
        recorded: Recorded,
        feed: Feed,
    ) -> std::io::Result<Self> {
        let recorded = Arc::new(recorded);
        let cards = Arc::new(Cards::of(&recorded));
        let (start_ns, end_ns) = recorded
            .time
            .as_ref()
            .map_or((0, 0), |time| (*time.start(), *time.end()));
        // Named apart from the same recording alone or placed elsewhere, so what panels
        // made of it before is not taken for what they make of this.
        let mut name = paths.join(", ");
        for other in &recorded.compared {
            name.push_str(&format!(
                " compared with {} at {:+.9} s",
                other.paths.join(", "),
                other.offset_ns as f64 / 1e9
            ));
        }
        feed.open(
            Some(name.clone()),
            Some(Arc::clone(&recorded)),
            cards.topics.values().cloned().collect(),
        );
        let shared = Arc::new(Shared {
            start_ns,
            end_ns,
            clock: Mutex::new(Clock {
                playing: false,
                speed: 1.0,
                looping: false,
                range: None,
                at_ns: start_ns,
                since: None,
                // Opening shows each wanted topic's first message, as a seek to the start.
                seek: Some(start_ns),
                step: None,
                steps_done: 0,
                wanted_changed: false,
                stop: false,
                failed: None,
            }),
            wake: Condvar::new(),
            stepped: Condvar::new(),
        });
        let stats = Arc::new(Mutex::new(PlayerStats::default()));
        let thread = {
            let player = Player {
                recorded: Arc::clone(&recorded),
                cards: Arc::clone(&cards),
                feed: feed.clone(),
                shared: Arc::clone(&shared),
                stats: Arc::clone(&stats),
            };
            std::thread::Builder::new()
                .name("disrupt-player".into())
                .spawn(move || player.run())?
        };
        Ok(Self {
            paths,
            name,
            recorded,
            cards,
            feed,
            shared,
            stats,
            opened_ns: now_ns(),
            thread: Some(thread),
        })
    }

    pub(crate) fn wanted_changed(&self) {
        lock(&self.shared.clock).wanted_changed = true;
        self.shared.wake.notify_all();
    }

    /// Ends the player and waits for it.
    pub(crate) fn close(mut self) {
        self.stop();
    }

    fn stop(&mut self) {
        lock(&self.shared.clock).stop = true;
        self.shared.wake.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }

    pub(crate) fn status(&self, epoch: u64) -> Status {
        let clock = lock(&self.shared.clock);
        Status {
            kind: Some(Kind::Files),
            state: State::Connected,
            name: Some(self.name.clone()),
            url: None,
            paths: self.paths.clone(),
            problem: clock.failed.clone(),
            server: None,
            since_ns: Some(self.opened_ns),
            topics: self.cards.topics.len(),
            problems: 0,
            epoch,
            playback: Some(self.shared.playback(&clock)),
            compared: self.recorded.compared.clone(),
            attempts: 0,
            retry_ns: None,
        }
    }

    pub(crate) fn topics(&self) -> Vec<TopicInfo> {
        let wanted = self.feed.wanted();
        let seconds = (self.shared.end_ns.saturating_sub(self.shared.start_ns)) as f64 / 1e9;
        self.cards
            .topics
            .values()
            .map(|topic| {
                let count = self.recorded.counts.get(&*topic.name).copied();
                TopicInfo {
                    topic: topic.name.to_string(),
                    schema: topic.schema.clone(),
                    encoding: topic.encoding.clone(),
                    schema_encoding: topic.schema_encoding.clone(),
                    problem: topic.decoder.as_ref().err().cloned(),
                    subscribed: wanted.contains(&*topic.name),
                    rate_hz: count
                        .filter(|&count| count > 1 && seconds > 0.0)
                        .map(|count| (count - 1) as f64 / seconds),
                    messages: count.unwrap_or(0),
                }
            })
            .collect()
    }

    pub(crate) fn problems(&self) -> Vec<Problem> {
        let mut out = Vec::new();
        for read in &self.recorded.files.summary().read_through {
            out.push(Problem {
                level: Level::Warning,
                kind: ProblemKind::File,
                topic: None,
                message: format!(
                    "{} had to be read through to open, which took {:.1} s: {}",
                    read.path.display(),
                    read.took.as_secs_f64(),
                    read.why
                ),
                count: None,
                from_ns: None,
                until_ns: None,
                action: None,
            });
        }
        if let Some(why) = &lock(&self.shared.clock).failed {
            out.push(Problem {
                level: Level::Error,
                kind: ProblemKind::File,
                topic: None,
                message: format!("Playback stopped: {why}"),
                count: None,
                from_ns: None,
                until_ns: None,
                action: None,
            });
        }
        for topic in self.cards.topics.values() {
            if let Err(why) = &topic.decoder {
                out.push(Problem {
                    level: Level::Warning,
                    kind: ProblemKind::Unreadable,
                    topic: Some(topic.name.to_string()),
                    message: format!("`{}` cannot be read: {why}", topic.name),
                    count: None,
                    from_ns: None,
                    until_ns: None,
                    action: None,
                });
            }
        }
        for topic in &self.cards.mixed {
            out.push(Problem {
                level: Level::Warning,
                kind: ProblemKind::Duplicate,
                topic: Some(topic.clone()),
                message: format!(
                    "`{topic}` was recorded with more than one type; the topic list shows the first"
                ),
                count: None,
                from_ns: None,
                until_ns: None,
                action: None,
            });
        }
        out
    }

    /// Changes playback, and says where it stands then.
    pub(crate) fn change(&self, change: PlaybackChange) -> Playback {
        let end = self.shared.end_ns;
        let mut clock = lock(&self.shared.clock);
        if let Some(seek) = change.seek_ns {
            let seek = seek.clamp(self.shared.start_ns, end);
            clock.at_ns = seek;
            if clock.playing {
                clock.since = Some(Instant::now());
            }
            clock.seek = Some(seek);
        }
        if let Some(speed) = change.speed
            && speed.is_finite()
        {
            // The clock carries on from where it is at the new speed.
            let playing = clock.playing;
            clock.set_playing(playing, end);
            clock.speed = speed.clamp(SPEEDS[0], SPEEDS[SPEEDS.len() - 1]);
        }
        if let Some(looping) = change.looping {
            clock.looping = looping;
        }
        if let Some(range) = change.range_ns {
            // The clock carries on from where it stands under the range it had.
            let playing = clock.playing;
            clock.set_playing(playing, end);
            clock.range = range
                .map(|(a, b)| {
                    let within = |t: u64| t.clamp(self.shared.start_ns, end);
                    (within(a.min(b)), within(a.max(b)))
                })
                .filter(|(from, to)| from < to);
        }
        if let Some(playing) = change.playing
            && playing != clock.playing
        {
            if playing && change.seek_ns.is_none() {
                let now = clock.shown(end);
                // Playing at the end starts again from the start; with a range, playing
                // from outside it starts at its start.
                let from = match clock.range {
                    Some((from, to)) => (now < from || now >= to).then_some(from),
                    None => (now >= end).then_some(self.shared.start_ns),
                };
                if let Some(from) = from {
                    clock.at_ns = from;
                    clock.seek = Some(from);
                }
            }
            clock.set_playing(playing, end);
        }
        let playback = self.shared.playback(&clock);
        drop(clock);
        self.shared.wake.notify_all();
        playback
    }

    /// A way to step playback that holds nothing of the source open while it waits.
    pub(crate) fn stepper(&self) -> Stepper {
        Stepper {
            shared: Arc::clone(&self.shared),
            feed: self.feed.clone(),
        }
    }

    /// The recordings open.
    pub(crate) fn recorded(&self) -> &Arc<Recorded> {
        &self.recorded
    }

    /// The paths they were opened from.
    pub(crate) fn paths(&self) -> &[String] {
        &self.paths
    }

    /// How far the player has gone, for measuring.
    pub(crate) fn stats(&self) -> PlayerStats {
        *lock(&self.stats)
    }
}

/// Steps the playback of files open, frame by frame, for exporting what they show
/// exactly (`disrupt_video_export`).
pub(crate) struct Stepper {
    shared: Arc<Shared>,
    feed: Feed,
}

impl Stepper {
    /// Pauses playback and moves it to `at_ns`, kept within the recording, handing every
    /// wanted message logged up to then to the processors, and waits, at most
    /// `timeout`, until each has taken them. Forward, nothing restarts, as if it had
    /// played there; back, it seeks, which restarts them. Says where playback stands
    /// then, or `None` if the wait ran out.
    pub(crate) fn step(&self, at_ns: u64, timeout: Duration) -> Option<Playback> {
        let deadline = Instant::now() + timeout;
        let end = self.shared.end_ns;
        let at_ns = at_ns.clamp(self.shared.start_ns, end);
        let mut clock = lock(&self.shared.clock);
        clock.set_playing(false, end);
        if at_ns < clock.at_ns {
            clock.seek = Some(at_ns);
        }
        clock.at_ns = at_ns;
        clock.step = Some(at_ns);
        let ticket = clock.steps_done + 1;
        self.shared.wake.notify_all();
        while clock.steps_done < ticket && !clock.stop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            clock = self
                .shared
                .stepped
                .wait_timeout(clock, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        let playback = self.shared.playback(&clock);
        drop(clock);
        let left = deadline.saturating_duration_since(Instant::now());
        self.feed.settle(left).then_some(playback)
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The player's thread: reads the wanted topics in log-time order and hands each message
/// on once the clock reaches it.
struct Player {
    recorded: Arc<Recorded>,
    cards: Arc<Cards>,
    feed: Feed,
    shared: Arc<Shared>,
    stats: Arc<Mutex<PlayerStats>>,
}

/// What the player is reading now.
struct Reading {
    topics: BTreeSet<String>,
    messages: std::iter::Peekable<disrupt_files::Merged>,
}

impl Player {
    fn run(self) {
        let end = self.shared.end_ns;
        // Every message logged up to here has been handed on.
        let mut done_ns = self.shared.start_ns;
        let mut reading: Option<Reading> = None;
        loop {
            let mut clock = lock(&self.shared.clock);
            if clock.stop {
                return;
            }
            if let Some(at) = clock.seek.take() {
                clock.wanted_changed = false;
                drop(clock);
                self.feed.restart(Why::Seek, Some(at));
                let wanted = self.feed.wanted();
                self.backfill(&wanted, at);
                done_ns = at;
                reading = self.read_from(wanted, at);
                continue;
            }
            if clock.wanted_changed {
                clock.wanted_changed = false;
                drop(clock);
                let wanted = self.feed.wanted();
                let before = reading
                    .as_ref()
                    .map(|reading| reading.topics.clone())
                    .unwrap_or_default();
                let fresh: BTreeSet<String> = wanted.difference(&before).cloned().collect();
                self.backfill(&fresh, done_ns);
                reading = self.read_from(wanted, done_ns);
                continue;
            }
            if let Some(to) = clock.step.take() {
                drop(clock);
                if to > done_ns {
                    if let Some(reading) = reading.as_mut() {
                        self.hand_on_until(reading, to);
                    }
                    done_ns = to;
                }
                let mut clock = lock(&self.shared.clock);
                clock.steps_done += 1;
                drop(clock);
                self.shared.stepped.notify_all();
                continue;
            }
            if !clock.playing {
                drop(
                    self.shared
                        .wake
                        .wait(clock)
                        .unwrap_or_else(PoisonError::into_inner),
                );
                continue;
            }
            let stop = clock.stop_at(end);
            let now = clock.now(stop);
            let speed = clock.speed;
            drop(clock);

            // Everything logged by the clock's time, in batches.
            let mut batch = Vec::new();
            let mut most_behind = 0;
            let mut next_due: Option<u64> = None;
            let mut failed = None;
            if let Some(reading) = reading.as_mut() {
                while batch.len() < MOST_AT_ONCE {
                    match reading.messages.peek() {
                        None => break,
                        Some(Err(_)) => {
                            if let Some(Err(error)) = reading.messages.next() {
                                failed = Some(error.to_string());
                            }
                            break;
                        }
                        Some(Ok(message)) if message.log_time > now => {
                            next_due = Some(message.log_time);
                            break;
                        }
                        Some(Ok(_)) => {}
                    }
                    if let Some(Ok(message)) = reading.messages.next() {
                        most_behind = most_behind.max(now - message.log_time);
                        batch.push(self.message(message));
                    }
                }
            }
            let full = batch.len() == MOST_AT_ONCE;
            if !batch.is_empty() {
                self.feed.deliver(&batch);
                let mut stats = lock(&self.stats);
                stats.delivered += batch.len() as u64;
                stats.most_behind_ns = stats.most_behind_ns.max(most_behind);
            }
            done_ns = done_ns.max(now);
            if let Some(why) = failed {
                let mut clock = lock(&self.shared.clock);
                clock.failed = Some(why);
                clock.set_playing(false, end);
                continue;
            }
            if full {
                continue;
            }
            let mut clock = lock(&self.shared.clock);
            if clock.seek.is_some() || clock.wanted_changed || clock.stop || !clock.playing {
                continue;
            }
            let stop = clock.stop_at(end);
            if next_due.is_none_or(|due| due > stop) && clock.now(stop) >= stop {
                // The end, or the range's: loop to its start, or stop there.
                if clock.looping {
                    let from = clock.range.map_or(self.shared.start_ns, |(from, _)| from);
                    clock.at_ns = from;
                    clock.since = Some(Instant::now());
                    clock.seek = Some(from);
                } else {
                    clock.at_ns = stop;
                    clock.playing = false;
                    clock.since = None;
                }
                continue;
            }
            // Asleep until the next message is due, or the end; woken by any change.
            let target = next_due.unwrap_or(stop).min(stop);
            let wait_ns = (target.saturating_sub(clock.now(stop))) as f64 / speed;
            let wait =
                Duration::from_secs_f64((wait_ns / 1e9).clamp(0.0, MOST_SLEEP.as_secs_f64()));
            if !wait.is_zero() {
                drop(
                    self.shared
                        .wake
                        .wait_timeout(clock, wait)
                        .unwrap_or_else(PoisonError::into_inner),
                );
            }
        }
    }

    fn message(&self, message: disrupt_files::Message) -> Message {
        Message {
            topic: self.cards.topic(&message.channel),
            log_time: message.log_time,
            received_ns: now_ns(),
            data: message.data,
        }
    }

    /// Hands on every message `reading` has logged up to `to`, in batches.
    fn hand_on_until(&self, reading: &mut Reading, to: u64) {
        loop {
            let mut batch = Vec::new();
            while batch.len() < MOST_AT_ONCE {
                match reading.messages.peek() {
                    Some(Ok(message)) if message.log_time <= to => {}
                    Some(Err(_)) => {
                        if let Some(Err(error)) = reading.messages.next() {
                            lock(&self.shared.clock).failed = Some(error.to_string());
                        }
                        break;
                    }
                    _ => break,
                }
                if let Some(Ok(message)) = reading.messages.next() {
                    batch.push(self.message(message));
                }
            }
            let full = batch.len() == MOST_AT_ONCE;
            if !batch.is_empty() {
                self.feed.deliver(&batch);
                lock(&self.stats).delivered += batch.len() as u64;
            }
            if !full {
                return;
            }
        }
    }

    /// Hands on the latest message of each of `topics` logged at or before `at`.
    fn backfill(&self, topics: &BTreeSet<String>, at: u64) {
        if topics.is_empty() {
            return;
        }
        match self
            .recorded
            .files
            .latest(&Topics::Only(topics.clone()), at)
        {
            Ok(mut latest) => {
                latest.sort_by_key(|message| message.log_time);
                let batch: Vec<Message> = latest.into_iter().map(|m| self.message(m)).collect();
                self.feed.deliver(&batch);
            }
            Err(error) => lock(&self.shared.clock).failed = Some(error.to_string()),
        }
    }

    /// Reads `topics` from just after `done_ns` to the end.
    fn read_from(&self, topics: BTreeSet<String>, done_ns: u64) -> Option<Reading> {
        if topics.is_empty() {
            return None;
        }
        let from = done_ns.saturating_add(1);
        let messages = self
            .recorded
            .files
            .messages(
                &Topics::Only(topics.clone()),
                from..=self.shared.end_ns.max(from),
            )
            .peekable();
        Some(Reading { topics, messages })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::processor::dispatch::Dispatch;
    use crate::processor::{Answer, Asked, Processor, Restart};
    use crate::source::Board;

    /// Writes down what it is given.
    #[derive(Default)]
    struct Diary(Mutex<Vec<String>>);

    impl Processor for Diary {
        fn take(&self, messages: &[Message]) {
            let mut seen = lock(&self.0);
            for message in messages {
                seen.push(format!("{}@{}", message.topic.name, message.log_time));
            }
        }
        fn restart(&self, restart: &Restart) {
            lock(&self.0).push(format!("{} {:?}", restart.why.name(), restart.at_ns));
        }
        fn ask(&self, _: &Asked<'_>) -> Result<Answer, String> {
            Ok(Answer::Json(serde_json::Value::Null))
        }
    }

    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// A recording of `/v` and `/w`, each a message every 10 ms from 1 s for `count`
    /// messages, `/w` 5 ms after `/v`.
    fn recording(folder: &Path, count: u64) -> PathBuf {
        let file = folder.join("two.mcap");
        crate::testing::write_mcap_topics(
            &file,
            &[
                (
                    "/v",
                    (0..count)
                        .map(|i| (1_000_000_000 + i * 10_000_000, i as f64))
                        .collect(),
                ),
                (
                    "/w",
                    (0..count)
                        .map(|i| (1_005_000_000 + i * 10_000_000, -(i as f64)))
                        .collect(),
                ),
            ],
        );
        file
    }

    fn files(file: &Path, wanted: &[&str]) -> (Files, Arc<Diary>) {
        let diary = Arc::new(Diary::default());
        let feed = Feed {
            board: Arc::new(Board::default()),
            dispatch: Arc::new(
                Dispatch::start(vec![("diary", Arc::clone(&diary) as Arc<dyn Processor>)])
                    .expect("starts"),
            ),
        };
        feed.set_wanted(wanted.iter().map(|t| (*t).to_string()).collect());
        let path = file.display().to_string();
        let recorded = open_recorded(std::slice::from_ref(&path)).expect("opens");
        let files = Files::start(vec![path], recorded, feed).expect("starts");
        (files, diary)
    }

    fn seen(diary: &Diary) -> Vec<String> {
        lock(&diary.0).clone()
    }

    #[test]
    fn step_should_hand_on_every_message_up_to_its_time_with_no_restart() {
        let folder = tempfile::tempdir().expect("a folder");
        let (files, diary) = files(&recording(folder.path(), 10), &["/v", "/w"]);
        until("opened", || seen(&diary).len() >= 3);

        let playback = files
            .stepper()
            .step(1_020_000_000, Duration::from_secs(5))
            .expect("stepped");
        // Taken by the processor before the step was answered.
        assert_eq!(
            seen(&diary),
            [
                "opened None",
                "seek Some(1000000000)",
                "/v@1000000000",
                "/w@1005000000",
                "/v@1010000000",
                "/w@1015000000",
                "/v@1020000000",
            ]
        );
        assert_eq!((playback.at_ns, playback.playing), (1_020_000_000, false));
    }

    #[test]
    fn step_should_pause_playback_where_it_steps_to() {
        let folder = tempfile::tempdir().expect("a folder");
        let (files, diary) = files(&recording(folder.path(), 100), &["/v"]);
        until("opened", || seen(&diary).len() >= 3);
        files.change(PlaybackChange {
            playing: Some(true),
            speed: Some(0.01),
            ..PlaybackChange::default()
        });

        let stepped = files
            .stepper()
            .step(1_500_000_000, Duration::from_secs(5))
            .map(|p| (p.at_ns, p.playing));
        std::thread::sleep(Duration::from_millis(50));
        let status = files.status(0).playback.map(|p| (p.at_ns, p.playing));
        assert_eq!(
            (stepped, status),
            (Some((1_500_000_000, false)), Some((1_500_000_000, false)))
        );
    }

    #[test]
    fn step_back_should_seek_and_restart_the_processors() {
        let folder = tempfile::tempdir().expect("a folder");
        let (files, diary) = files(&recording(folder.path(), 10), &["/v"]);
        until("opened", || seen(&diary).len() >= 3);
        let stepper = files.stepper();
        stepper.step(1_050_000_000, Duration::from_secs(5));
        lock(&diary.0).clear();

        stepper.step(1_020_000_000, Duration::from_secs(5));
        assert_eq!(seen(&diary), ["seek Some(1020000000)", "/v@1020000000"]);
    }

    #[test]
    fn opening_should_give_each_wanted_topics_first_message_and_stay_paused() {
        let folder = tempfile::tempdir().expect("a folder");
        let (files, diary) = files(&recording(folder.path(), 10), &["/v"]);

        until("the first message", || seen(&diary).len() >= 3);
        std::thread::sleep(Duration::from_millis(50));

        assert_eq!(
            seen(&diary),
            ["opened None", "seek Some(1000000000)", "/v@1000000000"]
        );
        let playback = files.status(0).playback.expect("playback");
        assert_eq!(
            (
                playback.start_ns,
                playback.end_ns,
                playback.at_ns,
                playback.playing
            ),
            (1_000_000_000, 1_095_000_000, 1_000_000_000, false)
        );
    }

    #[test]
    fn playing_should_hand_on_wanted_messages_in_log_time_order_then_pause_at_the_end() {
        let folder = tempfile::tempdir().expect("a folder");
        let (files, diary) = files(&recording(folder.path(), 10), &["/v", "/w"]);
        // Only /v has a message at the start.
        until("opened", || seen(&diary).len() >= 3);

        files.change(PlaybackChange {
            playing: Some(true),
            speed: Some(5.0),
            ..PlaybackChange::default()
        });
        until("the end", || {
            !files.status(0).playback.expect("playback").playing
        });
        // Handed on before the end, and taken on the processor's own thread.
        let count = |seen: &[String]| seen.iter().filter(|s| s.starts_with('/')).count();
        until("every message", || count(&seen(&diary)) >= 20);

        let seen = seen(&diary);
        let messages: Vec<&String> = seen.iter().filter(|s| s.starts_with('/')).collect();
        // The first of /v at the start, then every message after it, in order.
        assert_eq!(messages.len(), 20, "{seen:?}");
        assert_eq!(messages[0], "/v@1000000000");
        assert_eq!(messages[1], "/w@1005000000");
        assert_eq!(messages[19], "/w@1095000000");
        let times: Vec<u64> = messages
            .iter()
            .map(|s| {
                s.split('@')
                    .nth(1)
                    .expect("a time")
                    .parse()
                    .expect("a number")
            })
            .collect();
        assert!(times.windows(2).all(|w| w[0] <= w[1]), "{times:?}");
        assert_eq!(
            files.status(0).playback.expect("playback").at_ns,
            1_095_000_000
        );
        assert_eq!(files.stats().delivered, 19);
    }

    #[test]
    fn playing_should_keep_to_the_clock_at_its_speed() {
        let folder = tempfile::tempdir().expect("a folder");
        // 0.5 s of recording.
        let (files, diary) = files(&recording(folder.path(), 50), &["/v"]);
        until("opened", || seen(&diary).len() >= 3);
        let started = Instant::now();

        files.change(PlaybackChange {
            playing: Some(true),
            speed: Some(2.0),
            ..PlaybackChange::default()
        });
        until("the end", || {
            !files.status(0).playback.expect("playback").playing
        });

        // 0.49 s of messages at twice real time.
        let took = started.elapsed();
        assert!(took >= Duration::from_millis(230), "{took:?}");
        assert!(took < Duration::from_millis(600), "{took:?}");
    }

    #[test]
    fn seek_should_restart_the_processors_with_each_wanted_topics_latest_message() {
        let folder = tempfile::tempdir().expect("a folder");
        let (files, diary) = files(&recording(folder.path(), 10), &["/v", "/w"]);
        // Only /v has a message at the start.
        until("opened", || seen(&diary).len() >= 3);
        lock(&diary.0).clear();

        let playback = files.change(PlaybackChange {
            seek_ns: Some(1_052_000_000),
            ..PlaybackChange::default()
        });
        until("the seek", || seen(&diary).len() >= 3);
        std::thread::sleep(Duration::from_millis(30));

        assert_eq!(playback.at_ns, 1_052_000_000);
        assert_eq!(
            seen(&diary),
            ["seek Some(1052000000)", "/w@1045000000", "/v@1050000000"]
        );
    }

    #[test]
    fn seek_should_be_kept_within_the_recording() {
        let folder = tempfile::tempdir().expect("a folder");
        let (files, _diary) = files(&recording(folder.path(), 10), &[]);

        let early = files.change(PlaybackChange {
            seek_ns: Some(5),
            ..PlaybackChange::default()
        });
        let late = files.change(PlaybackChange {
            seek_ns: Some(u64::MAX),
            ..PlaybackChange::default()
        });

        assert_eq!((early.at_ns, late.at_ns), (1_000_000_000, 1_095_000_000));
    }

    #[test]
    fn topic_wanted_later_should_be_given_its_latest_message_at_once() {
        let folder = tempfile::tempdir().expect("a folder");
        let (files, diary) = files(&recording(folder.path(), 10), &["/v"]);
        until("opened", || seen(&diary).len() >= 3);
        files.change(PlaybackChange {
            seek_ns: Some(1_052_000_000),
            ..PlaybackChange::default()
        });
        until("the seek", || seen(&diary).len() >= 5);
        lock(&diary.0).clear();

        files
            .feed
            .set_wanted(["/v".to_string(), "/w".to_string()].into());
        files.wanted_changed();
        until("the new topic", || !seen(&diary).is_empty());
        std::thread::sleep(Duration::from_millis(30));

        assert_eq!(seen(&diary), ["/w@1045000000"]);
    }

    #[test]
    fn looping_should_start_again_at_the_start() {
        let folder = tempfile::tempdir().expect("a folder");
        let (files, diary) = files(&recording(folder.path(), 5), &["/v"]);
        until("opened", || seen(&diary).len() >= 3);

        files.change(PlaybackChange {
            playing: Some(true),
            speed: Some(5.0),
            looping: Some(true),
            ..PlaybackChange::default()
        });
        until("a second time round", || {
            seen(&diary)
                .iter()
                .filter(|s| s.as_str() == "seek Some(1000000000)")
                .count()
                >= 2
        });

        assert!(files.status(0).playback.expect("playback").playing);
    }

    #[test]
    fn playing_at_the_end_should_start_again_from_the_start() {
        let folder = tempfile::tempdir().expect("a folder");
        let (files, _diary) = files(&recording(folder.path(), 5), &["/v"]);
        files.change(PlaybackChange {
            seek_ns: Some(u64::MAX),
            ..PlaybackChange::default()
        });

        let playback = files.change(PlaybackChange {
            playing: Some(true),
            ..PlaybackChange::default()
        });

        assert!(playback.playing);
        assert!(playback.at_ns < 1_010_000_000, "{playback:?}");
    }

    #[test]
    fn a_range_should_be_played_from_its_start_and_pause_at_its_end() {
        let folder = tempfile::tempdir().expect("a folder");
        let (files, diary) = files(&recording(folder.path(), 10), &["/v"]);
        until("opened", || seen(&diary).len() >= 3);
        lock(&diary.0).clear();

        let set = files.change(PlaybackChange {
            range_ns: Some(Some((1_062_000_000, 1_032_000_000))),
            ..PlaybackChange::default()
        });
        assert_eq!(set.range_ns, Some((1_032_000_000, 1_062_000_000)));
        let started = files.change(PlaybackChange {
            playing: Some(true),
            speed: Some(5.0),
            ..PlaybackChange::default()
        });
        // From the range's start, the clock already running.
        assert!(
            (1_032_000_000..1_042_000_000).contains(&started.at_ns),
            "{started:?}"
        );
        until("the range's end", || {
            !files.status(0).playback.expect("playback").playing
        });
        std::thread::sleep(Duration::from_millis(30));

        assert_eq!(
            files.status(0).playback.expect("playback").at_ns,
            1_062_000_000
        );
        // The latest before its start, then only what it holds.
        assert_eq!(
            seen(&diary),
            [
                "seek Some(1032000000)",
                "/v@1030000000",
                "/v@1040000000",
                "/v@1050000000",
                "/v@1060000000"
            ]
        );
    }

    #[test]
    fn a_range_should_loop_back_to_its_own_start() {
        let folder = tempfile::tempdir().expect("a folder");
        let (files, diary) = files(&recording(folder.path(), 10), &["/v"]);
        until("opened", || seen(&diary).len() >= 3);

        files.change(PlaybackChange {
            playing: Some(true),
            speed: Some(5.0),
            looping: Some(true),
            range_ns: Some(Some((1_020_000_000, 1_040_000_000))),
            ..PlaybackChange::default()
        });
        until("a second time round", || {
            seen(&diary)
                .iter()
                .filter(|s| s.as_str() == "seek Some(1020000000)")
                .count()
                >= 2
        });

        let seen = seen(&diary);
        assert!(
            !seen.iter().any(|s| s.as_str() == "/v@1050000000"),
            "{seen:?}"
        );
        assert!(files.status(0).playback.expect("playback").playing);
    }

    #[test]
    fn a_range_let_go_should_play_on_to_the_end() {
        let folder = tempfile::tempdir().expect("a folder");
        let (files, _diary) = files(&recording(folder.path(), 10), &["/v"]);
        files.change(PlaybackChange {
            range_ns: Some(Some((1_020_000_000, 1_040_000_000))),
            seek_ns: Some(1_040_000_000),
            ..PlaybackChange::default()
        });

        let cleared = files.change(PlaybackChange {
            range_ns: Some(None),
            playing: Some(true),
            speed: Some(5.0),
            ..PlaybackChange::default()
        });
        until("the end", || {
            !files.status(0).playback.expect("playback").playing
        });

        assert_eq!(cleared.range_ns, None);
        // Played on from where it stood, not from the range's start.
        assert!(
            (1_040_000_000..1_050_000_000).contains(&cleared.at_ns),
            "{cleared:?}"
        );
        assert_eq!(
            files.status(0).playback.expect("playback").at_ns,
            1_095_000_000
        );
    }

    #[test]
    fn a_range_should_be_kept_within_the_recording_and_one_of_no_length_let_go() {
        let folder = tempfile::tempdir().expect("a folder");
        let (files, _diary) = files(&recording(folder.path(), 10), &[]);

        let wide = files.change(PlaybackChange {
            range_ns: Some(Some((5, u64::MAX))),
            ..PlaybackChange::default()
        });
        let none = files.change(PlaybackChange {
            range_ns: Some(Some((1_050_000_000, 1_050_000_000))),
            ..PlaybackChange::default()
        });

        assert_eq!(wide.range_ns, Some((1_000_000_000, 1_095_000_000)));
        assert_eq!(none.range_ns, None);
    }

    #[test]
    fn speed_should_be_kept_within_foxgloves_range() {
        let folder = tempfile::tempdir().expect("a folder");
        let (files, _diary) = files(&recording(folder.path(), 5), &[]);

        let slow = files.change(PlaybackChange {
            speed: Some(0.0001),
            ..PlaybackChange::default()
        });
        assert_eq!(slow.speed, 0.01);
        let fast = files.change(PlaybackChange {
            speed: Some(50.0),
            ..PlaybackChange::default()
        });
        assert_eq!(fast.speed, 5.0);
    }

    #[test]
    fn topics_should_give_each_topics_rate_over_the_recording() {
        let folder = tempfile::tempdir().expect("a folder");
        let (files, _diary) = files(&recording(folder.path(), 10), &["/v"]);

        let topics = files.topics();

        assert_eq!(topics.len(), 2);
        assert_eq!(topics[0].topic, "/v");
        assert_eq!(topics[0].messages, 10);
        assert!(topics[0].subscribed);
        assert!(!topics[1].subscribed);
        // Nine gaps of 10 ms over the 95 ms between the first message and the last.
        let rate = topics[0].rate_hz.expect("a rate");
        assert!((rate - 9.0 / 0.095).abs() < 1e-6, "{rate}");
    }

    #[test]
    fn a_recording_compared_should_start_with_the_first_slid_by_its_offset_its_topics_apart() {
        let folder = tempfile::tempdir().expect("a folder");
        let first = recording(folder.path(), 10);
        let second = folder.path().join("second.mcap");
        crate::testing::write_mcap_topics(
            &second,
            &[(
                "/v",
                (0..5)
                    .map(|i| (7_000_000_000 + i * 10_000_000, 0.0))
                    .collect(),
            )],
        );

        let recorded = open_compared(
            &[first.display().to_string()],
            &[Compare {
                paths: vec![second.display().to_string()],
                offset_ns: 2_000_000,
            }],
        )
        .expect("opens");

        assert_eq!(
            recorded.compared,
            [Compared {
                slot: "B".into(),
                prefix: "//B".into(),
                paths: vec![second.display().to_string()],
                offset_ns: 2_000_000,
                shift_ns: 1_000_000_000 - 7_000_000_000 + 2_000_000,
                start_ns: 7_000_000_000,
                end_ns: 7_040_000_000,
            }]
        );
        assert_eq!(recorded.counts.get("//B/v"), Some(&5));
        assert_eq!(recorded.counts.get("/v"), Some(&10));
        let times = recorded.files.times().expect("times");
        assert_eq!(times["//B/v"][0], 1_002_000_000);
        assert_eq!(recorded.time, Some(1_000_000_000..=1_095_000_000));
        let (files, _diary) = {
            let diary = Arc::new(Diary::default());
            let feed = Feed {
                board: Arc::new(Board::default()),
                dispatch: Arc::new(
                    Dispatch::start(vec![("diary", Arc::clone(&diary) as Arc<dyn Processor>)])
                        .expect("starts"),
                ),
            };
            let files =
                Files::start(vec![first.display().to_string()], recorded, feed).expect("starts");
            (files, diary)
        };
        let status = files.status(0);
        assert_eq!(status.compared.len(), 1);
        assert_eq!(status.paths, [first.display().to_string()]);
    }

    #[test]
    fn opening_a_folder_without_recordings_should_say_so() {
        let folder = tempfile::tempdir().expect("a folder");

        let refused = open_recorded(&[folder.path().display().to_string()]);

        assert!(
            matches!(&refused, Err(why) if why.contains("holds no .db3 or .mcap")),
            "{:?}",
            refused.err()
        );
    }

    #[test]
    fn opening_what_is_not_a_recording_should_say_so() {
        let folder = tempfile::tempdir().expect("a folder");
        let file = folder.path().join("notes.txt");
        std::fs::write(&file, "hello").expect("written");

        let refused = open_recorded(&[file.display().to_string()]);

        assert!(refused.is_err());
    }
}
