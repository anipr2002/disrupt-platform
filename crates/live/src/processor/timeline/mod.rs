//! The timeline: every topic of the source as a track of where its messages are in time,
//! and where it went quiet, under one playhead.
//!
//! For recordings, every message's log time is read once, the first time the timeline
//! asks, without decoding any (`disrupt_files::Source::times`: an MCAP file's message
//! indexes, other files' blocks), and kept: eight bytes a message. For a live source, the
//! log time of every message this processor is given, which is every message of a topic
//! some panel wants (a topic nothing shows is not taken from the source, so it has no
//! track to draw), for the last [`LIVE_KEPT_NS`] at most and no more than
//! [`LIVE_MOST`] a topic.
//!
//! Where a topic went quiet is what `disrupt_ledger` calls quiet: a silence much longer
//! than the topic's usual period. It is not proof of loss, so it is drawn as a gap, never
//! counted as lost.
//!
//! Two questions:
//!
//! - `{"what": "tracks"}`: the source's topics as tracks, JSON: `{"source": "recording" |
//!   "live" | "none", "from_ns", "to_ns", "took_ms", "tracks": [{"topic", "schema",
//!   "count", "first_ns", "last_ns", "gaps", "taken"}]}`. Times are nanoseconds since the
//!   Unix epoch in strings, since a JavaScript number cannot hold them exactly; `from_ns`
//!   and `to_ns` are `null` while nothing is known. `took_ms` is how long reading the
//!   recording's times took, once.
//! - `{"what": "density", "from_ns", "to_ns", "columns", "topics"}`: how many messages of
//!   each topic fall in each of `columns` equal stretches of `[from_ns, to_ns)`, and its
//!   gaps that reach into that time, and for a log topic the most severe level in each
//!   column ([`logs`]), laid out as `DTL2` ([`encode`]), tracks in the order asked. A
//!   topic the source does not have answers with nothing in it.
//! - `{"what": "log_at", "topic", "from_ns", "to_ns"}`: the log message the pointer
//!   shows over `[from_ns, to_ns)`, the most severe and of those the nearest the middle,
//!   JSON: `{"count", "said": {"log_ns", "stamp_ns", "level", "name", "msg"} | null}`.
//! - `{"what": "film", "topic", "times_ns", "height", "have"}`: a camera's filmstrip,
//!   laid out as `DFS1` ([`film`]).
//!
//! A recording of more than ten million messages has its times summarised rather than
//! kept, in bounded memory ([`coarse`]).
//!
//! Counting a column is two binary searches of the topic's times, so an answer costs the
//! columns times the log of the messages, whatever the zoom: 50 tracks of 2,000 columns
//! over a million messages take about a millisecond.

mod coarse;
mod film;
mod logs;

use logs::{Said, levels_of, pick};

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Instant;

use disrupt_ledger::{Finding, Ledger};
use serde::Deserialize;
use serde_json::{Value as Json, json};

use crate::source::SourceView;

use super::{Answer, Asked, Context, Message, Processor, Restart, Why};

/// How far back a live source's messages are kept: the engine's default history.
pub const LIVE_KEPT_NS: u64 = 600_000_000_000;

/// The most messages of one live topic kept; older ones are let go of first.
pub const LIVE_MOST: usize = 1_000_000;

/// The most columns one answer counts: wider than any screen.
pub const MOST_COLUMNS: usize = 8_192;

/// The most tracks one answer counts.
pub const MOST_TRACKS: usize = 1_024;

/// How far before a summarised camera's first slot its pictures are looked for.
const FILM_LOOK_BACK_NS: u64 = 10_000_000_000;

/// What an answer of counts starts with; changed whenever its layout changes.
pub const MAGIC: &[u8; 4] = b"DTL2";

/// A track's flag: its answer carries the most severe log level in each column.
pub const HAS_LEVELS: u32 = 1;
/// A track's flag: it is a log whose levels are still being read.
pub const READING_LEVELS: u32 = 2;

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn make(context: &Context) -> Arc<dyn Processor> {
    make_with(context, coarse::Limits::default())
}

/// The timeline, summarising recordings past `limits`.
fn make_with(context: &Context, limits: coarse::Limits) -> Arc<dyn Processor> {
    Arc::new(Timeline {
        limits,
        window: Mutex::new(coarse::Window::default()),
        source: context.source.clone(),
        recorded: Mutex::new(None),
        live: Mutex::new(Live::default()),
        logs: logs::Reads::default(),
        film: film::Film::default(),
    })
}

/// A stretch in which a topic went quiet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gap {
    /// When its last message before the silence was logged, in nanoseconds.
    pub from_ns: u64,
    /// When the next one was.
    pub to_ns: u64,
    /// The topic's usual period then.
    pub period_ns: u64,
}

/// Where a topic went quiet in `times`, which are in order, as the ledger finds it.
pub fn gaps_of(times: &[u64]) -> Vec<Gap> {
    let mut ledger = Ledger::new();
    let mut gaps = Vec::new();
    for &time in times {
        for finding in ledger.receive(0, time, 0, None) {
            if let Some(gap) = gap_of(&finding) {
                gaps.push(gap);
            }
        }
    }
    gaps
}

pub(crate) fn gap_of(finding: &Finding) -> Option<Gap> {
    match *finding {
        Finding::Quiet {
            from_ns,
            to_ns,
            period_ns,
            ..
        } => Some(Gap {
            from_ns,
            to_ns,
            period_ns,
        }),
        _ => None,
    }
}

/// Where column `i` of `columns` over `[from, to)` starts.
pub(crate) fn edge(from: u64, to: u64, columns: usize, i: usize) -> u64 {
    let span = u128::from(to.saturating_sub(from));
    let at = span * i as u128 / columns.max(1) as u128;
    from + u64::try_from(at).unwrap_or(u64::MAX)
}

/// How many of `times` (in order) fall in each of `columns` equal stretches of
/// `[from, to)`. `times` is anything indexed in order: a slice, or a ring of them.
pub fn count_columns(
    len: usize,
    at: impl Fn(usize) -> u64,
    from: u64,
    to: u64,
    columns: usize,
) -> Vec<u32> {
    let first = |t: u64| partition(len, &at, t);
    let mut counts = Vec::with_capacity(columns);
    let mut start = first(from);
    for i in 0..columns {
        let end = first(edge(from, to, columns, i + 1));
        counts.push(u32::try_from(end - start).unwrap_or(u32::MAX));
        start = end;
    }
    counts
}

/// The first place in `times` (in order, `len` long) at or after `t`.
pub(crate) fn partition(len: usize, at: &impl Fn(usize) -> u64, t: u64) -> usize {
    let (mut lo, mut hi) = (0, len);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if at(mid) < t {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

/// One track of an answer: its counts per column and its gaps.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Counted {
    /// How many messages fall in each column.
    pub counts: Vec<u32>,
    /// Its gaps that reach into the time asked about.
    pub gaps: Vec<Gap>,
    /// For a log, the most severe level in each column, 0 where none.
    pub levels: Option<Vec<u8>>,
    /// A log whose levels are still being read.
    pub reading: bool,
}

/// An answer of counts, laid out as `DTL2`, little-endian:
///
/// | Bytes | What |
/// |---|---|
/// | 4 | `DTL2` |
/// | 4 | `u32` columns |
/// | 4 | `u32` tracks |
/// | 4 | `u32` zero, kept for later |
/// | 8 | `u64` the time asked from, in nanoseconds |
/// | 8 | `u64` the time asked to |
///
/// then for each track, in the order asked: `u32` its gaps, `u32` its messages in the
/// time asked about, `u32` its flags ([`HAS_LEVELS`], [`READING_LEVELS`]), `u32` zero,
/// `u32` × columns its counts; with levels, `u8` × columns the most severe log level in
/// each (1 debug to 5 fatal, 0 none), padded with zeros to a multiple of four; and for
/// each gap `u64` from, `u64` to and `u64` the usual period, in nanoseconds. Every part
/// starts at a multiple of four bytes.
pub fn encode(from: u64, to: u64, columns: usize, tracks: &[Counted]) -> Vec<u8> {
    let padded = columns.div_ceil(4) * 4;
    let size = 32
        + tracks
            .iter()
            .map(|t| {
                16 + 4 * columns + 24 * t.gaps.len() + if t.levels.is_some() { padded } else { 0 }
            })
            .sum::<usize>();
    let mut out = Vec::with_capacity(size);
    let u32_of = |n: usize| u32::try_from(n).unwrap_or(u32::MAX).to_le_bytes();
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&u32_of(columns));
    out.extend_from_slice(&u32_of(tracks.len()));
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&from.to_le_bytes());
    out.extend_from_slice(&to.to_le_bytes());
    for track in tracks {
        out.extend_from_slice(&u32_of(track.gaps.len()));
        let total: u64 = track.counts.iter().map(|&c| u64::from(c)).sum();
        out.extend_from_slice(&u32::try_from(total).unwrap_or(u32::MAX).to_le_bytes());
        let flags = if track.levels.is_some() {
            HAS_LEVELS
        } else {
            0
        } | if track.reading { READING_LEVELS } else { 0 };
        out.extend_from_slice(&flags.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        for i in 0..columns {
            out.extend_from_slice(&track.counts.get(i).copied().unwrap_or(0).to_le_bytes());
        }
        if let Some(levels) = &track.levels {
            for i in 0..padded {
                out.push(if i < columns {
                    levels.get(i).copied().unwrap_or(0)
                } else {
                    0
                });
            }
        }
        for gap in &track.gaps {
            out.extend_from_slice(&gap.from_ns.to_le_bytes());
            out.extend_from_slice(&gap.to_ns.to_le_bytes());
            out.extend_from_slice(&gap.period_ns.to_le_bytes());
        }
    }
    out
}

/// A recorded topic: every message's log time, in order, or for a topic of a very large
/// recording its counts in stretches; and where it went quiet.
#[derive(Debug, Default)]
pub(crate) struct Track {
    /// Every message's log time, in order; empty when `coarse` counts them instead.
    times: Vec<u64>,
    gaps: Vec<Gap>,
    /// Its messages counted in equal stretches, when its times are not kept.
    coarse: Option<coarse::Coarse>,
    count: u64,
    first: Option<u64>,
    last: Option<u64>,
}

impl Track {
    fn exact(times: Vec<u64>) -> Self {
        Self {
            gaps: gaps_of(&times),
            coarse: None,
            count: times.len() as u64,
            first: times.first().copied(),
            last: times.last().copied(),
            times,
        }
    }
}

/// The tracks of the recordings open, read once.
#[derive(Debug)]
struct Recorded {
    tracks: BTreeMap<String, Track>,
    took_ms: f64,
    /// Whether some tracks are summarised rather than kept whole.
    coarse: bool,
}

/// A live topic's recent messages and gaps.
#[derive(Debug, Default)]
struct LiveTrack {
    id: u64,
    times: VecDeque<u64>,
    gaps: VecDeque<Gap>,
}

#[derive(Default)]
struct Live {
    ledger: Ledger,
    tracks: HashMap<Arc<str>, LiveTrack>,
    /// What each log topic said.
    said: HashMap<Arc<str>, logs::LiveSaid>,
    /// Each camera's pictures, or each video's keyframes, for its filmstrip.
    film: HashMap<Arc<str>, film::LiveFilm>,
}

impl Live {
    fn take(&mut self, message: &Message) {
        let next = self.tracks.len() as u64;
        let track = self
            .tracks
            .entry(Arc::clone(&message.topic.name))
            .or_insert_with(|| LiveTrack {
                id: next,
                ..LiveTrack::default()
            });
        for finding in self.ledger.receive(track.id, message.log_time, 0, None) {
            if let Some(gap) = gap_of(&finding) {
                track.gaps.push_back(gap);
            }
        }
        // Arrival order is nearly log-time order; the few out of place go where they
        // belong, so the times stay in order for counting.
        let place = track.times.partition_point(|&t| t <= message.log_time);
        track.times.insert(place, message.log_time);
        let newest = track.times.back().copied().unwrap_or(0);
        let oldest = newest.saturating_sub(LIVE_KEPT_NS);
        while track.times.len() > LIVE_MOST || track.times.front().is_some_and(|&t| t < oldest) {
            track.times.pop_front();
        }
        while track.gaps.front().is_some_and(|g| g.to_ns < oldest) {
            track.gaps.pop_front();
        }
        if logs::is_log_schema(&message.topic.schema)
            && let Ok(said) = Said::of(&message.topic, &message.data, message.log_time)
        {
            self.said
                .entry(Arc::clone(&message.topic.name))
                .or_default()
                .take(said, oldest);
        }
        if film::is_filmed(&message.topic) {
            let strip = self
                .film
                .entry(Arc::clone(&message.topic.name))
                .or_default();
            strip.take(&message.topic, message.log_time, &message.data);
            strip.forget_before(oldest);
            self.thin_film();
        }
    }

    /// Thins the camera holding most until the cameras hold no more than
    /// [`film::LIVE_KEPT_BYTES`] between them.
    fn thin_film(&mut self) {
        self.thin_film_to(film::LIVE_KEPT_BYTES);
    }

    fn thin_film_to(&mut self, budget: usize) {
        loop {
            let kept: usize = self.film.values().map(film::LiveFilm::bytes).sum();
            if kept <= budget {
                break;
            }
            let most = self.film.values_mut().max_by_key(|strip| strip.bytes());
            // A strip of one picture cannot be thinned: what is over the budget stays.
            if !most.is_some_and(film::LiveFilm::thin)
                || self.film.values().map(film::LiveFilm::bytes).sum::<usize>() == kept
            {
                break;
            }
        }
    }
}

/// The recordings' tracks, read once by whichever question comes first.
type Reading = Arc<OnceLock<Result<Arc<Recorded>, String>>>;

struct Timeline {
    source: SourceView,
    /// The recordings' tracks, by the generation of the source they were read from.
    recorded: Mutex<Option<(u64, Reading)>>,
    live: Mutex<Live>,
    /// The recording's log topics, read for their levels.
    logs: logs::Reads,
    /// Filmstrips' pictures, made and kept.
    film: film::Film,
    /// When a recording's times are summarised.
    limits: coarse::Limits,
    /// The exact times last read for a question finer than a summary.
    window: Mutex<coarse::Window>,
}

#[derive(Deserialize)]
struct Question {
    what: String,
    #[serde(default)]
    from_ns: Option<String>,
    #[serde(default)]
    to_ns: Option<String>,
    #[serde(default)]
    columns: Option<usize>,
    #[serde(default)]
    topics: Vec<String>,
    #[serde(default)]
    topic: Option<String>,
    #[serde(default)]
    times_ns: Vec<String>,
    #[serde(default)]
    height: Option<u32>,
    #[serde(default)]
    have: Vec<String>,
}

fn ns(text: Option<&str>, name: &str) -> Result<u64, String> {
    text.ok_or(format!("say {name}"))?
        .parse()
        .map_err(|_| format!("{name} must be a whole number of nanoseconds in a string"))
}

impl Timeline {
    /// The recordings' tracks, read the first time they are asked for and kept while
    /// the same recordings are open. Asked again while being read, waits for them.
    fn recorded(&self) -> Option<Result<Arc<Recorded>, String>> {
        let recording = self.source.recording()?;
        let generation = self.source.generation();
        let cell = {
            let mut held = lock(&self.recorded);
            match &*held {
                Some((kept, cell)) if *kept == generation => Arc::clone(cell),
                _ => {
                    let cell = Arc::new(OnceLock::new());
                    *held = Some((generation, Arc::clone(&cell)));
                    cell
                }
            }
        };
        Some(
            cell.get_or_init(|| {
                let started = Instant::now();
                let total: u64 = recording.counts.values().sum();
                let coarse = total > self.limits.exact_most && recording.time.is_some();
                let tracks = match (&recording.time, coarse) {
                    (Some(span), true) => coarse::summarise(
                        &recording.files,
                        (*span.start(), *span.end()),
                        &recording.counts,
                        &self.limits,
                    )?,
                    _ => recording
                        .files
                        .times()
                        .map_err(|e| e.to_string())?
                        .into_iter()
                        .map(|(topic, times)| (topic, Track::exact(times)))
                        .collect(),
                };
                Ok(Arc::new(Recorded {
                    tracks,
                    took_ms: started.elapsed().as_secs_f64() * 1e3,
                    coarse,
                }))
            })
            .clone(),
        )
    }

    fn tracks(&self) -> Result<Json, String> {
        let topics = self.source.topics();
        let schema_of = |name: &str| {
            topics
                .iter()
                .find(|t| &*t.name == name)
                .map(|t| t.schema.clone())
                .unwrap_or_default()
        };
        let text = |t: Option<u64>| t.map(|t| t.to_string());
        if let Some(recorded) = self.recorded() {
            let recorded = recorded?;
            let time = self.source.recording().and_then(|r| r.time.clone());
            let mut names: Vec<&str> = topics.iter().map(|t| &*t.name).collect();
            names.extend(recorded.tracks.keys().map(String::as_str));
            names.sort_unstable();
            names.dedup();
            let tracks: Vec<Json> = names
                .into_iter()
                .map(|name| {
                    let track = recorded.tracks.get(name);
                    json!({
                        "topic": name,
                        "schema": schema_of(name),
                        "count": track.map_or(0, |t| t.count),
                        "first_ns": text(track.and_then(|t| t.first)),
                        "last_ns": text(track.and_then(|t| t.last)),
                        "gaps": track.map_or(0, |t| t.gaps.len()),
                        "taken": true,
                    })
                })
                .collect();
            return Ok(json!({
                "source": "recording",
                "from_ns": text(time.as_ref().map(|t| *t.start())),
                "to_ns": text(time.as_ref().map(|t| *t.end())),
                "took_ms": recorded.took_ms,
                "coarse": recorded.coarse,
                "tracks": tracks,
            }));
        }
        if self.source.name().is_none() {
            return Ok(json!({
                "source": "none", "from_ns": null, "to_ns": null, "took_ms": 0, "tracks": [],
            }));
        }
        let wanted = self.source.wanted();
        let live = lock(&self.live);
        let first = live.tracks.values().filter_map(|t| t.times.front()).min();
        let last = live.tracks.values().filter_map(|t| t.times.back()).max();
        let mut names: Vec<&str> = topics.iter().map(|t| &*t.name).collect();
        names.sort_unstable();
        let tracks: Vec<Json> = names
            .into_iter()
            .map(|name| {
                let track = live.tracks.get(name);
                let times = track.map(|t| &t.times);
                json!({
                    "topic": name,
                    "schema": schema_of(name),
                    "count": times.map_or(0, VecDeque::len),
                    "first_ns": text(times.and_then(|t| t.front().copied())),
                    "last_ns": text(times.and_then(|t| t.back().copied())),
                    "gaps": track.map_or(0, |t| t.gaps.len()),
                    "taken": wanted.contains(name),
                })
            })
            .collect();
        Ok(json!({
            "source": "live",
            "from_ns": text(first.copied()),
            "to_ns": text(last.copied()),
            "took_ms": 0,
            "tracks": tracks,
        }))
    }

    fn density(&self, question: &Question) -> Result<Vec<u8>, String> {
        let from = ns(question.from_ns.as_deref(), "from_ns")?;
        let to = ns(question.to_ns.as_deref(), "to_ns")?;
        if to <= from {
            return Err("to_ns must be after from_ns".into());
        }
        let columns = question.columns.ok_or("say how many columns")?;
        if columns == 0 || columns > MOST_COLUMNS {
            return Err(format!("columns must be from 1 to {MOST_COLUMNS}"));
        }
        if question.topics.len() > MOST_TRACKS {
            return Err(format!("ask for at most {MOST_TRACKS} topics at once"));
        }
        let reaches = |g: &Gap| g.to_ns > from && g.from_ns < to;
        let nothing = || Counted {
            counts: vec![0; columns],
            ..Counted::default()
        };
        let topics = self.source.topics();
        let log_topic = |name: &str| {
            topics
                .iter()
                .find(|t| &*t.name == name && logs::is_log_schema(&t.schema))
                .cloned()
        };
        let counted: Vec<Counted> = if let Some(recorded) = self.recorded() {
            let recorded = recorded?;
            let recording = self.source.recording();
            question
                .topics
                .iter()
                .map(|topic| match recorded.tracks.get(topic) {
                    None => Ok(nothing()),
                    Some(track) => {
                        let mut counted = Counted {
                            counts: self.counts_of(
                                &recorded,
                                topic,
                                track,
                                (from, to, columns),
                                &question.topics,
                            )?,
                            gaps: track.gaps.iter().copied().filter(reaches).collect(),
                            ..Counted::default()
                        };
                        if let (Some(log), Some(recording)) = (log_topic(topic), &recording) {
                            match logs::levels(&self.logs, &self.source, &log, recording) {
                                Some(levels) => {
                                    counted.levels = Some(levels_of(
                                        levels.len(),
                                        |i| levels[i],
                                        from,
                                        to,
                                        columns,
                                    ));
                                }
                                None => counted.reading = true,
                            }
                        }
                        Ok(counted)
                    }
                })
                .collect::<Result<_, String>>()?
        } else {
            let live = lock(&self.live);
            question
                .topics
                .iter()
                .map(|topic| match live.tracks.get(topic.as_str()) {
                    None => nothing(),
                    Some(track) => Counted {
                        counts: count_columns(
                            track.times.len(),
                            |i| track.times[i],
                            from,
                            to,
                            columns,
                        ),
                        gaps: track.gaps.iter().copied().filter(reaches).collect(),
                        levels: log_topic(topic).map(|_| {
                            let said = live.said.get(topic.as_str());
                            let said = said.map(|s| &s.said);
                            levels_of(
                                said.map_or(0, VecDeque::len),
                                |i| said.map_or((0, 0), |s| (s[i].log_ns, s[i].level)),
                                from,
                                to,
                                columns,
                            )
                        }),
                        reading: false,
                    },
                })
                .collect()
        };
        Ok(encode(from, to, columns, &counted))
    }

    /// How many of `track`'s messages fall in each column of `(from, to, columns)`: from
    /// its times, or for a summarised topic from its counts in stretches, or, for columns
    /// finer than its stretches, from the exact times of just that time, read with those
    /// of the other topics asked about.
    fn counts_of(
        &self,
        recorded: &Recorded,
        topic: &str,
        track: &Track,
        (from, to, columns): (u64, u64, usize),
        asked: &[String],
    ) -> Result<Vec<u32>, String> {
        let Some(coarse) = &track.coarse else {
            return Ok(count_columns(
                track.times.len(),
                |i| track.times[i],
                from,
                to,
                columns,
            ));
        };
        let finer = (to - from) / columns.max(1) as u64 <= coarse.bucket_ns;
        let recording = self.source.recording();
        match recording {
            Some(recording) if finer && coarse.about(from, to) <= self.limits.window_most => {
                let others: Vec<&str> = asked
                    .iter()
                    .map(String::as_str)
                    .filter(|t| {
                        *t != topic
                            && recorded
                                .tracks
                                .get(*t)
                                .is_some_and(|other| other.coarse.is_some())
                    })
                    .collect();
                let mut window = lock(&self.window);
                let times = window.times(&recording.files, topic, &others, from, to)?;
                Ok(count_columns(times.len(), |i| times[i], from, to, columns))
            }
            _ => Ok(coarse.columns(from, to, columns)),
        }
    }

    fn film(&self, question: &Question) -> Result<Vec<u8>, String> {
        let name = question.topic.as_deref().ok_or("say which topic")?;
        if question.times_ns.len() > film::MOST_SLOTS {
            return Err(format!(
                "ask for at most {} pictures at once",
                film::MOST_SLOTS
            ));
        }
        let height = question.height.ok_or("say how tall the pictures are")?;
        if height == 0 || height > film::MOST_HEIGHT {
            return Err(format!("height must be from 1 to {}", film::MOST_HEIGHT));
        }
        let slots = question
            .times_ns
            .iter()
            .map(|t| ns(Some(t), "times_ns"))
            .collect::<Result<Vec<u64>, String>>()?;
        let have = question
            .have
            .iter()
            .map(|t| ns(Some(t), "have"))
            .collect::<Result<_, String>>()?;
        let topic = self
            .source
            .topics()
            .into_iter()
            .find(|t| &*t.name == name)
            .ok_or_else(|| format!("the source has no topic `{name}`"))?;
        let asked = film::Asked {
            topic: &topic,
            slots: &slots,
            height,
            have: &have,
        };
        let (Some(recorded), Some(recording)) = (self.recorded(), self.source.recording()) else {
            let kept = lock(&self.live).film.get(name).map(film::LiveFilm::copy);
            return self
                .film
                .answer_live(self.source.generation(), kept, &asked);
        };
        let recorded = recorded?;
        let track = recorded.tracks.get(name);
        let read;
        let times = match track {
            Some(track) if track.coarse.is_some() => {
                // A summarised camera: its exact times around the slots, looking back far
                // enough to find the picture before the first.
                let first = slots.iter().copied().min().unwrap_or(0);
                let last = slots.iter().copied().max().unwrap_or(0);
                read = lock(&self.window)
                    .times(
                        &recording.files,
                        name,
                        &[],
                        first.saturating_sub(FILM_LOOK_BACK_NS),
                        last.saturating_add(1),
                    )?
                    .to_vec();
                &read[..]
            }
            Some(track) => &track.times[..],
            None => &[][..],
        };
        self.film.answer(&self.source, &recording, times, &asked)
    }

    fn log_at(&self, question: &Question) -> Result<Json, String> {
        let from = ns(question.from_ns.as_deref(), "from_ns")?;
        let to = ns(question.to_ns.as_deref(), "to_ns")?;
        let name = question.topic.as_deref().ok_or("say which topic")?;
        let topic = self
            .source
            .topics()
            .into_iter()
            .find(|t| &*t.name == name && logs::is_log_schema(&t.schema))
            .ok_or_else(|| format!("`{name}` is not a log topic of the source"))?;
        if let Some(recording) = self.source.recording() {
            let Some(levels) = logs::levels(&self.logs, &self.source, &topic, &recording) else {
                return Ok(json!({"count": 0, "said": null, "reading": true}));
            };
            let Some((at, count)) = pick(levels.len(), |i| levels[i], from, to) else {
                return Ok(json!({"count": 0, "said": null}));
            };
            let (log_ns, level) = levels[at];
            let said = logs::said_at(&recording, &topic, log_ns, level)?;
            return Ok(json!({"count": count, "said": said.map(|s| s.json())}));
        }
        let live = lock(&self.live);
        let Some(said) = live.said.get(name).map(|s| &s.said) else {
            return Ok(json!({"count": 0, "said": null}));
        };
        let found = pick(said.len(), |i| (said[i].log_ns, said[i].level), from, to);
        Ok(match found {
            Some((at, count)) => json!({"count": count, "said": said[at].json()}),
            None => json!({"count": 0, "said": null}),
        })
    }
}

impl Processor for Timeline {
    fn take(&self, messages: &[Message]) {
        // A recording's tracks come from its files, whole, not from what is played.
        if self.source.recording().is_some() {
            return;
        }
        let mut live = lock(&self.live);
        for message in messages {
            live.take(message);
        }
    }

    fn restart(&self, restart: &Restart) {
        // A live connection made again keeps what came before it; the time between shows
        // as nothing. Another source starts from nothing.
        if restart.why == Why::Opened {
            *lock(&self.live) = Live::default();
        }
    }

    fn ask(&self, asked: &Asked<'_>) -> Result<Answer, String> {
        let question: Question = serde_json::from_value(asked.body.clone())
            .map_err(|e| format!("not a question the timeline answers: {e}"))?;
        match question.what.as_str() {
            "tracks" => self.tracks().map(Answer::Json),
            "density" => self.density(&question).map(Answer::Binary),
            "log_at" => self.log_at(&question).map(Answer::Json),
            "film" => self.film(&question).map(Answer::Binary),
            other => Err(format!(
                "the timeline answers \"tracks\", \"density\", \"log_at\" and \"film\", not {other:?}"
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::processor::Panel;
    use crate::processor::dispatch::Dispatch;
    use crate::source::{Board, Feed};
    use crate::testing;

    const MS: u64 = 1_000_000;

    fn ask(timeline: &dyn Processor, body: Json) -> Result<Answer, String> {
        let panel = Panel {
            viewer: 1,
            id: Arc::from("timeline"),
        };
        timeline.ask(&Asked {
            panel: &panel,
            body: &body,
            wants: &BTreeSet::new(),
        })
    }

    fn json_of(timeline: &dyn Processor, body: Json) -> Json {
        match ask(timeline, body) {
            Ok(Answer::Json(json)) => json,
            other => panic!("not JSON: {other:?}"),
        }
    }

    fn binary_of(timeline: &dyn Processor, body: Json) -> Vec<u8> {
        match ask(timeline, body) {
            Ok(Answer::Binary(bytes)) => bytes,
            other => panic!("not bytes: {other:?}"),
        }
    }

    fn feed() -> (Feed, Arc<Board>) {
        let board = Arc::new(Board::default());
        let feed = Feed {
            board: Arc::clone(&board),
            dispatch: Arc::new(Dispatch::start(Vec::new()).expect("starts")),
        };
        (feed, board)
    }

    fn timeline_of(board: Arc<Board>) -> Arc<dyn Processor> {
        make(&Context {
            engine: Arc::new(disrupt_engine::Engine::new(10)),
            source: SourceView::new(board),
        })
    }

    /// A timeline on a recording of `/fast` every 10 ms for a second, quiet from 400 ms
    /// to 700 ms, and `/slow` every 100 ms.
    fn recorded() -> (tempfile::TempDir, Feed, Arc<dyn Processor>) {
        let folder = tempfile::tempdir().expect("a folder");
        let file = folder.path().join("r.mcap");
        let fast: Vec<(u64, f64)> = (0..100u64)
            .map(|i| i * 10 * MS)
            .filter(|t| !(400 * MS + 1..700 * MS).contains(t))
            .map(|t| (t + 1_000 * MS, 0.0))
            .collect();
        let slow: Vec<(u64, f64)> = (0..10u64)
            .map(|i| (1_000 * MS + i * 100 * MS, 0.0))
            .collect();
        testing::write_mcap_topics(&file, &[("/fast", fast), ("/slow", slow)]);
        let (feed, board) = feed();
        let recorded = crate::files::open_recorded(&[file.display().to_string()]).expect("opens");
        let topics = crate::files::topics_of(&recorded);
        feed.open(Some("r.mcap".into()), Some(Arc::new(recorded)), topics);
        (folder, feed, timeline_of(board))
    }

    #[test]
    fn columns_should_count_the_times_in_each_equal_stretch() {
        let times = [0, 5, 9, 10, 19, 20, 35, 40];

        let counts = count_columns(times.len(), |i| times[i], 0, 40, 4);

        // [0,10) [10,20) [20,30) [30,40): the time asked to is not counted.
        assert_eq!(counts, [3, 2, 1, 1]);
    }

    #[test]
    fn columns_should_count_nothing_outside_the_times() {
        let times = [100, 200];

        assert_eq!(count_columns(times.len(), |i| times[i], 0, 50, 5), [0; 5]);
    }

    #[test]
    fn columns_should_split_a_span_that_does_not_divide_evenly_without_losing_any() {
        let times: Vec<u64> = (0..1000).collect();

        let counts = count_columns(times.len(), |i| times[i], 0, 1000, 7);

        assert_eq!(counts.iter().sum::<u32>(), 1000);
        assert!(counts.iter().all(|&c| c == 142 || c == 143), "{counts:?}");
    }

    #[test]
    fn gaps_should_be_where_a_steady_topic_went_quiet() {
        let times: Vec<u64> = (0..100u64)
            .map(|i| i * 10 * MS)
            .filter(|t| !(400 * MS + 1..700 * MS).contains(t))
            .collect();

        assert_eq!(
            gaps_of(&times),
            [Gap {
                from_ns: 400 * MS,
                to_ns: 700 * MS,
                period_ns: 10 * MS
            }]
        );
    }

    #[test]
    fn gaps_should_not_be_found_in_a_steady_topic() {
        let times: Vec<u64> = (0..1000u64).map(|i| i * MS).collect();

        assert!(gaps_of(&times).is_empty());
    }

    #[test]
    fn encode_should_lay_out_the_header_counts_and_gaps() {
        let tracks = [
            Counted {
                counts: vec![1, 2],
                gaps: vec![Gap {
                    from_ns: 5,
                    to_ns: 6,
                    period_ns: 7,
                }],
                ..Counted::default()
            },
            Counted::default(),
        ];

        let bytes = encode(10, 20, 2, &tracks);

        let mut expected = b"DTL2".to_vec();
        for n in [2u32, 2, 0] {
            expected.extend_from_slice(&n.to_le_bytes());
        }
        for n in [10u64, 20] {
            expected.extend_from_slice(&n.to_le_bytes());
        }
        // Gaps, total, flags, zero, then the counts.
        for n in [1u32, 3, 0, 0, 1, 2] {
            expected.extend_from_slice(&n.to_le_bytes());
        }
        for n in [5u64, 6, 7] {
            expected.extend_from_slice(&n.to_le_bytes());
        }
        // A track with no counts given is zeros.
        for n in [0u32, 0, 0, 0, 0, 0] {
            expected.extend_from_slice(&n.to_le_bytes());
        }
        assert_eq!(bytes, expected);
    }

    #[test]
    fn encode_should_put_a_logs_levels_after_its_counts_padded_to_four_bytes() {
        let tracks = [Counted {
            counts: vec![1, 0, 2, 0, 0],
            levels: Some(vec![2, 0, 4, 0, 0]),
            ..Counted::default()
        }];

        let bytes = encode(0, 5, 5, &tracks);

        let mut expected = b"DTL2".to_vec();
        for n in [5u32, 1, 0] {
            expected.extend_from_slice(&n.to_le_bytes());
        }
        for n in [0u64, 5] {
            expected.extend_from_slice(&n.to_le_bytes());
        }
        for n in [0u32, 3, HAS_LEVELS, 0, 1, 0, 2, 0, 0] {
            expected.extend_from_slice(&n.to_le_bytes());
        }
        expected.extend_from_slice(&[2, 0, 4, 0, 0, 0, 0, 0]);
        assert_eq!(bytes, expected);
    }

    /// The bytes `apps/desktop/src/lib/timeline/density.ts` is tested against: four tracks
    /// of five columns, one with two gaps, one a log with its levels and one a log whose
    /// levels are being read, over times past what a JavaScript number holds.
    /// After a deliberate change to the layout, write it again with
    /// `UPDATE_FIXTURES=1 cargo test -p disrupt-live fixture`.
    #[test]
    fn density_should_match_the_fixture_shared_with_the_reader() {
        let from = 1_700_000_000_123_456_789;
        let tracks = [
            Counted {
                counts: vec![0, 3, 70_000, 1, 0],
                gaps: vec![
                    Gap {
                        from_ns: from + 1,
                        to_ns: from + 2_000_000_001,
                        period_ns: 10_000_000,
                    },
                    Gap {
                        from_ns: from + 3,
                        to_ns: from + 4,
                        period_ns: 1,
                    },
                ],
                ..Counted::default()
            },
            Counted {
                counts: vec![9, 9, 9, 9, 9],
                gaps: Vec::new(),
                ..Counted::default()
            },
            Counted {
                counts: vec![1, 0, 4, 0, 2],
                levels: Some(vec![2, 0, 5, 0, 3]),
                ..Counted::default()
            },
            Counted {
                counts: vec![0, 1, 0, 0, 0],
                reading: true,
                ..Counted::default()
            },
        ];

        let bytes = encode(from, from + 5_000_000_000, 5, &tracks);

        testing::fixture("answers/timeline.bin", &bytes);
    }

    #[test]
    fn tracks_of_a_recording_should_list_each_topic_with_its_count_ends_and_gaps() {
        let (_folder, _feed, timeline) = recorded();

        let answer = json_of(&*timeline, json!({"what": "tracks"}));

        assert_eq!(answer["source"], "recording");
        assert_eq!(answer["from_ns"], (1_000 * MS).to_string());
        assert_eq!(answer["to_ns"], (1_990 * MS).to_string());
        let tracks = answer["tracks"].as_array().expect("tracks");
        let brief: Vec<_> = tracks
            .iter()
            .map(|t| {
                (
                    t["topic"].clone(),
                    t["schema"].clone(),
                    t["count"].clone(),
                    t["gaps"].clone(),
                )
            })
            .collect();
        assert_eq!(
            brief,
            [
                (json!("/fast"), json!("pkg/V"), json!(71), json!(1)),
                (json!("/slow"), json!("pkg/V"), json!(10), json!(0)),
            ]
        );
        assert_eq!(tracks[0]["last_ns"], (1_990 * MS).to_string());
    }

    #[test]
    fn density_of_a_recording_should_count_each_topic_in_each_column_with_its_gap() {
        let (_folder, _feed, timeline) = recorded();
        let (from, to) = (1_000 * MS, 2_000 * MS);

        let bytes = binary_of(
            &*timeline,
            json!({
                "what": "density", "from_ns": from.to_string(), "to_ns": to.to_string(),
                "columns": 10, "topics": ["/fast", "/nowhere", "/slow"],
            }),
        );

        let expected = [
            Counted {
                counts: vec![10, 10, 10, 10, 1, 0, 0, 10, 10, 10],
                gaps: vec![Gap {
                    from_ns: 1_400 * MS,
                    to_ns: 1_700 * MS,
                    period_ns: 10 * MS,
                }],
                ..Counted::default()
            },
            Counted {
                counts: vec![0; 10],
                gaps: Vec::new(),
                ..Counted::default()
            },
            Counted {
                counts: vec![1; 10],
                gaps: Vec::new(),
                ..Counted::default()
            },
        ];
        assert_eq!(bytes, encode(from, to, 10, &expected));
    }

    #[test]
    fn density_should_leave_out_gaps_outside_the_time_asked_about() {
        let (_folder, _feed, timeline) = recorded();

        let bytes = binary_of(
            &*timeline,
            json!({
                "what": "density", "from_ns": (1_000 * MS).to_string(),
                "to_ns": (1_300 * MS).to_string(), "columns": 3, "topics": ["/fast"],
            }),
        );

        assert_eq!(
            bytes,
            encode(
                1_000 * MS,
                1_300 * MS,
                3,
                &[Counted {
                    counts: vec![10, 10, 10],
                    gaps: Vec::new(),
                    ..Counted::default()
                }]
            )
        );
    }

    #[test]
    fn density_should_refuse_a_time_that_ends_before_it_starts() {
        let (_folder, _feed, timeline) = recorded();

        let refused = ask(
            &*timeline,
            json!({"what": "density", "from_ns": "10", "to_ns": "5", "columns": 3, "topics": []}),
        );

        assert!(matches!(refused, Err(why) if why.contains("after")));
    }

    #[test]
    fn density_should_refuse_more_columns_than_any_screen() {
        let (_folder, _feed, timeline) = recorded();

        let refused = ask(
            &*timeline,
            json!({"what": "density", "from_ns": "0", "to_ns": "5", "columns": 100_000, "topics": []}),
        );

        assert!(matches!(refused, Err(why) if why.contains("columns")));
    }

    #[test]
    fn a_question_the_timeline_does_not_answer_should_be_refused_by_name() {
        let (_folder, _feed, timeline) = recorded();

        let refused = ask(&*timeline, json!({"what": "events"}));

        assert!(matches!(refused, Err(why) if why.contains("\"events\"")));
    }

    #[test]
    fn a_recording_played_should_not_add_to_its_tracks() {
        let (_folder, _feed, timeline) = recorded();
        let topic = testing::ros1_topic("/fast", "pkg/V", testing::V);

        timeline.take(&[testing::message(&topic, 1_500 * MS, testing::v(0.0))]);
        let answer = json_of(&*timeline, json!({"what": "tracks"}));

        assert_eq!(answer["tracks"][0]["count"], 71);
    }

    /// A timeline on a recording of `/rosout` (ROS 1) saying, a second after it starts,
    /// at 0, 10 and 20 ms: info, an error and a warning; and at 500 ms debug.
    fn logged() -> (tempfile::TempDir, Feed, Arc<dyn Processor>) {
        let folder = tempfile::tempdir().expect("a folder");
        let file = folder.path().join("log.mcap");
        let at = |ms: u64| 1_000 * MS + ms * MS;
        let said = vec![
            (at(0), testing::ros1_log(at(0), 2, "/arm", "moving")),
            (
                at(10),
                testing::ros1_log(at(10), 8, "/arm", "joint 3 over its limit"),
            ),
            (
                at(20),
                testing::ros1_log(at(20), 4, "/camera", "late frame"),
            ),
            (at(500), testing::ros1_log(at(500), 1, "/arm", "tick")),
        ];
        testing::write_mcap_ros1(
            &file,
            &[("/rosout", "rosgraph_msgs/Log", testing::ROS1_LOG, said)],
        );
        let (feed, board) = feed();
        let recorded = crate::files::open_recorded(&[file.display().to_string()]).expect("opens");
        let topics = crate::files::topics_of(&recorded);
        feed.open(Some("log.mcap".into()), Some(Arc::new(recorded)), topics);
        (folder, feed, timeline_of(board))
    }

    /// The density of `/rosout` over its first second in `columns`, asked until its
    /// levels have been read.
    fn read_levels(timeline: &dyn Processor, columns: usize) -> Vec<u8> {
        let question = json!({
            "what": "density", "from_ns": (1_000 * MS).to_string(),
            "to_ns": (2_000 * MS).to_string(), "columns": columns, "topics": ["/rosout"],
        });
        for _ in 0..200 {
            let bytes = binary_of(timeline, question.clone());
            let flags = u32::from_le_bytes(bytes[40..44].try_into().expect("four bytes"));
            if flags & READING_LEVELS == 0 {
                assert_eq!(flags & HAS_LEVELS, HAS_LEVELS);
                let start = 48 + 4 * columns;
                return bytes[start..start + columns].to_vec();
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the log's levels were never read");
    }

    #[test]
    fn a_recorded_logs_density_should_say_it_is_reading_then_carry_its_levels() {
        let (_folder, _feed, timeline) = logged();

        let first = binary_of(
            &*timeline,
            json!({"what": "density", "from_ns": (1_000 * MS).to_string(),
                   "to_ns": (2_000 * MS).to_string(), "columns": 4, "topics": ["/rosout"]}),
        );
        let flags = u32::from_le_bytes(first[40..44].try_into().expect("four bytes"));
        assert_eq!(flags, READING_LEVELS);

        // The error outranks the info and warning beside it; debug alone at 500 ms.
        assert_eq!(read_levels(&*timeline, 4), [4, 0, 1, 0]);
    }

    #[test]
    fn a_topic_that_is_not_a_log_should_carry_no_levels() {
        let (_folder, _feed, timeline) = recorded();

        let bytes = binary_of(
            &*timeline,
            json!({"what": "density", "from_ns": (1_000 * MS).to_string(),
                   "to_ns": (2_000 * MS).to_string(), "columns": 2, "topics": ["/fast"]}),
        );

        assert_eq!(
            u32::from_le_bytes(bytes[40..44].try_into().expect("four")),
            0
        );
    }

    #[test]
    fn the_log_under_the_pointer_should_be_the_most_severe_read_from_the_recording() {
        let (_folder, _feed, timeline) = logged();
        read_levels(&*timeline, 4);

        let answer = json_of(
            &*timeline,
            json!({"what": "log_at", "topic": "/rosout",
                   "from_ns": (1_000 * MS).to_string(), "to_ns": (1_030 * MS).to_string()}),
        );

        assert_eq!(answer["count"], 3);
        assert_eq!(
            answer["said"],
            json!({"log_ns": (1_010 * MS).to_string(), "stamp_ns": (1_010 * MS).to_string(),
                   "level": 4, "name": "/arm", "msg": "joint 3 over its limit"})
        );
    }

    #[test]
    fn the_log_under_the_pointer_should_be_nothing_where_nothing_was_said() {
        let (_folder, _feed, timeline) = logged();
        read_levels(&*timeline, 4);

        let answer = json_of(
            &*timeline,
            json!({"what": "log_at", "topic": "/rosout",
                   "from_ns": (1_100 * MS).to_string(), "to_ns": (1_200 * MS).to_string()}),
        );

        assert_eq!(answer, json!({"count": 0, "said": null}));
    }

    #[test]
    fn the_log_under_the_pointer_should_refuse_a_topic_that_is_not_a_log() {
        let (_folder, _feed, timeline) = recorded();

        let refused = ask(
            &*timeline,
            json!({"what": "log_at", "topic": "/fast", "from_ns": "0", "to_ns": "1"}),
        );

        assert!(matches!(refused, Err(why) if why.contains("not a log")));
    }

    #[test]
    fn a_live_log_should_carry_its_levels_and_show_what_it_said() {
        let (feed, board) = feed();
        feed.open(Some("ws://test".into()), None, Vec::new());
        let rosout = testing::ros1_topic("/rosout", "rosgraph_msgs/Log", testing::ROS1_LOG);
        feed.set_topics([Arc::clone(&rosout)]);
        let timeline = timeline_of(board);

        timeline.take(&[
            testing::message(&rosout, 10 * MS, testing::ros1_log(0, 4, "/arm", "slow")),
            testing::message(&rosout, 30 * MS, testing::ros1_log(0, 16, "/arm", "down")),
        ]);
        let bytes = binary_of(
            &*timeline,
            json!({"what": "density", "from_ns": "0", "to_ns": (40 * MS).to_string(),
                   "columns": 2, "topics": ["/rosout"]}),
        );
        let answer = json_of(
            &*timeline,
            json!({"what": "log_at", "topic": "/rosout", "from_ns": "0",
                   "to_ns": (20 * MS).to_string()}),
        );

        assert_eq!(
            bytes,
            encode(
                0,
                40 * MS,
                2,
                &[Counted {
                    counts: vec![1, 1],
                    levels: Some(vec![3, 5]),
                    ..Counted::default()
                }]
            )
        );
        assert_eq!(answer["said"]["msg"], "slow");
        assert_eq!(answer["said"]["level"], 3);
    }

    /// `sensor_msgs/Image` as ROS 1 defines it.
    const IMAGE: &str = "std_msgs/Header header\nuint32 height\nuint32 width\nstring encoding\n\
        uint8 is_bigendian\nuint32 step\nuint8[] data\n\
        ================================================================================\n\
        MSG: std_msgs/Header\nuint32 seq\ntime stamp\nstring frame_id\n";
    /// `foxglove_msgs/CompressedVideo` as ROS 1 defines it.
    const VIDEO: &str = "time timestamp\nstring frame_id\nuint8[] data\nstring format\n";

    /// A 4 × 2 picture of one colour, `rgb8`.
    fn picture(rgb: [u8; 3]) -> Vec<u8> {
        testing::Ros1::default()
            .u32(0)
            .time(0)
            .string("camera")
            .u32(2)
            .u32(4)
            .string("rgb8")
            .u8(0)
            .u32(12)
            .bytes(&rgb.repeat(8))
            .done()
    }

    /// A timeline on a recording of `/camera` (red at 1.0 s, green at 1.5 s, blue at
    /// 2.0 s) and `/video`, ten H.264 frames from a real encoder every 100 ms from 1 s,
    /// keyframes the first and sixth.
    fn filmed() -> (tempfile::TempDir, Feed, Arc<dyn Processor>) {
        use crate::processor::video::bitstream::tests::{access_units, fixture};
        let folder = tempfile::tempdir().expect("a folder");
        let file = folder.path().join("film.mcap");
        let camera = vec![
            (1_000 * MS, picture([255, 0, 0])),
            (1_500 * MS, picture([0, 255, 0])),
            (2_000 * MS, picture([0, 0, 255])),
        ];
        let video = access_units(&fixture("h264-x264.h264"), false)
            .into_iter()
            .enumerate()
            .map(|(i, unit)| {
                let t = 1_000 * MS + 100 * MS * i as u64;
                let data = testing::Ros1::default()
                    .time(t)
                    .string("camera")
                    .bytes(&unit)
                    .string("h264")
                    .done();
                (t, data)
            })
            .collect();
        testing::write_mcap_ros1(
            &file,
            &[
                ("/camera", "sensor_msgs/Image", IMAGE, camera),
                ("/video", "foxglove_msgs/CompressedVideo", VIDEO, video),
            ],
        );
        let (feed, board) = feed();
        let recorded = crate::files::open_recorded(&[file.display().to_string()]).expect("opens");
        let topics = crate::files::topics_of(&recorded);
        feed.open(Some("film.mcap".into()), Some(Arc::new(recorded)), topics);
        (folder, feed, timeline_of(board))
    }

    /// A filmstrip answer read back: each slot's picture time, and each picture's time,
    /// kind, size, codec and data.
    #[allow(clippy::type_complexity)]
    fn read_film(bytes: &[u8]) -> (Vec<u64>, Vec<(u64, u32, u32, u32, String, Vec<u8>)>) {
        let u32_at = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4"));
        let u64_at = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().expect("8"));
        assert_eq!(&bytes[..4], b"DFS1");
        let slots = u32_at(4) as usize;
        let pictures = u32_at(8) as usize;
        let times = (0..slots).map(|i| u64_at(16 + 8 * i)).collect();
        let mut at = 16 + 8 * slots;
        let mut out = Vec::new();
        for _ in 0..pictures {
            let (log, kind, w, h) = (u64_at(at), u32_at(at + 8), u32_at(at + 12), u32_at(at + 16));
            let (codec_len, data_len) = (u32_at(at + 20) as usize, u32_at(at + 24) as usize);
            at += 32;
            let codec = String::from_utf8(bytes[at..at + codec_len].to_vec()).expect("ascii");
            at += codec_len;
            let data = bytes[at..at + data_len].to_vec();
            at = (at + data_len).next_multiple_of(4);
            out.push((log, kind, w, h, codec, data));
        }
        assert_eq!(at, bytes.len());
        (times, out)
    }

    fn film_of(timeline: &dyn Processor, topic: &str, slots_ms: &[u64], have: &[u64]) -> Vec<u8> {
        binary_of(
            timeline,
            json!({
                "what": "film", "topic": topic, "height": 2,
                "times_ns": slots_ms.iter().map(|ms| (ms * MS).to_string()).collect::<Vec<_>>(),
                "have": have.iter().map(u64::to_string).collect::<Vec<_>>(),
            }),
        )
    }

    #[test]
    fn a_filmstrip_should_show_each_slots_latest_picture_made_at_the_height_asked_once() {
        let (_folder, _feed, timeline) = filmed();

        let (slots, pictures) = read_film(&film_of(
            &*timeline,
            "/camera",
            &[900, 1_000, 1_200, 1_700, 2_500],
            &[],
        ));

        assert_eq!(slots, [0, 1_000 * MS, 1_000 * MS, 1_500 * MS, 2_000 * MS]);
        let firsts: Vec<_> = pictures
            .iter()
            .map(|(log, kind, w, h, _, data)| (*log, *kind, *w, *h, data[..4].to_vec()))
            .collect();
        assert_eq!(
            firsts,
            [
                (1_000 * MS, 1, 4, 2, vec![255, 0, 0, 255]),
                (1_500 * MS, 1, 4, 2, vec![0, 255, 0, 255]),
                (2_000 * MS, 1, 4, 2, vec![0, 0, 255, 255]),
            ]
        );
    }

    #[test]
    fn a_filmstrip_should_not_send_again_what_the_timeline_has() {
        let (_folder, _feed, timeline) = filmed();

        let (slots, pictures) = read_film(&film_of(
            &*timeline,
            "/camera",
            &[1_200, 1_700],
            &[1_000 * MS],
        ));

        assert_eq!(slots, [1_000 * MS, 1_500 * MS]);
        let sent: Vec<u64> = pictures.iter().map(|p| p.0).collect();
        assert_eq!(sent, [1_500 * MS]);
    }

    #[test]
    fn a_video_filmstrip_should_send_each_slots_keyframe_as_recorded_once_its_keyframes_are_found()
    {
        let (_folder, _feed, timeline) = filmed();

        let mut answer = film_of(&*timeline, "/video", &[1_050, 1_450, 1_550], &[]);
        assert_eq!(
            u32::from_le_bytes(answer[12..16].try_into().expect("four")),
            film::FINDING_KEYS
        );
        for _ in 0..200 {
            if read_film(&answer).0 != [0, 0, 0] {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            answer = film_of(&*timeline, "/video", &[1_050, 1_450, 1_550], &[]);
        }
        let (slots, pictures) = read_film(&answer);

        assert_eq!(slots, [1_000 * MS, 1_000 * MS, 1_500 * MS]);
        let keys: Vec<_> = pictures
            .iter()
            .map(|(log, kind, w, _, codec, data)| {
                (*log, *kind, *w, codec.clone(), data.len() > 100)
            })
            .collect();
        assert_eq!(
            keys,
            [
                (1_000 * MS, 2, 0, "avc1.42c00d".to_string(), true),
                (1_500 * MS, 2, 0, "avc1.42c00d".to_string(), true),
            ]
        );
    }

    #[test]
    fn a_filmstrip_of_a_topic_without_pictures_should_be_refused_saying_why() {
        let (_folder, _feed, timeline) = recorded();

        let refused = ask(
            &*timeline,
            json!({"what": "film", "topic": "/fast", "height": 2, "times_ns": ["1"]}),
        );

        assert!(matches!(refused, Err(why) if why.contains("no pictures")));
    }

    /// `recorded()` with its times summarised: past 20 messages, keeping the exact times
    /// of 10 (so `/slow`'s), `/fast` counted in 16 stretches of about 62 ms.
    fn summarised() -> (
        tempfile::TempDir,
        Feed,
        Arc<dyn Processor>,
        Arc<dyn Processor>,
    ) {
        let (folder, feed, exact) = recorded();
        let summarised = make_with(
            &Context {
                engine: Arc::new(disrupt_engine::Engine::new(10)),
                source: SourceView::new(Arc::clone(&feed.board)),
            },
            coarse::Limits {
                exact_most: 20,
                exact_budget: 10,
                buckets: 16,
                window_most: 1_000,
            },
        );
        (folder, feed, exact, summarised)
    }

    fn density_question(from_ms: u64, to_ms: u64, columns: usize) -> Json {
        json!({
            "what": "density", "from_ns": (from_ms * MS).to_string(),
            "to_ns": (to_ms * MS).to_string(), "columns": columns, "topics": ["/fast", "/slow"],
        })
    }

    #[test]
    fn a_summarised_recording_should_list_the_same_tracks_and_say_it_is_summarised() {
        let (_folder, _feed, exact, summarised) = summarised();

        let mut kept = json_of(&*exact, json!({"what": "tracks"}));
        let mut summary = json_of(&*summarised, json!({"what": "tracks"}));

        assert_eq!(kept["coarse"], false);
        assert_eq!(summary["coarse"], true);
        for answer in [&mut kept, &mut summary] {
            answer["took_ms"] = json!(0);
            answer["coarse"] = json!(null);
        }
        assert_eq!(summary, kept);
    }

    #[test]
    fn a_summarised_topic_should_count_columns_wider_than_its_stretches_nearly_exactly() {
        let (_folder, _feed, exact, summarised) = summarised();

        let question = density_question(1_000, 2_000, 10);
        let kept = binary_of(&*exact, question.clone());
        let summary = binary_of(&*summarised, question);

        let counts = |bytes: &[u8]| -> Vec<u32> {
            (0..10)
                .map(|i| {
                    let at = 48 + 4 * i;
                    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four"))
                })
                .collect()
        };
        let (kept_fast, summary_fast) = (counts(&kept), counts(&summary));
        assert_eq!(
            kept_fast.iter().sum::<u32>(),
            summary_fast.iter().sum::<u32>()
        );
        for (a, b) in kept_fast.iter().zip(&summary_fast) {
            assert!(
                a.abs_diff(*b) <= 3,
                "{kept_fast:?} against {summary_fast:?}"
            );
        }
        // Its gap, and `/slow` whole, exactly as kept: everything after the counts.
        assert_eq!(kept[88..], summary[88..]);
    }

    #[test]
    fn a_summarised_topic_should_count_columns_finer_than_its_stretches_exactly() {
        let (_folder, _feed, exact, summarised) = summarised();

        let question = density_question(1_000, 1_100, 10);

        assert_eq!(
            binary_of(&*summarised, question.clone()),
            binary_of(&*exact, question)
        );
    }

    /// A timeline on a live source offering `/a` and `/b`, with `/a` wanted.
    fn live() -> (Feed, Arc<dyn Processor>) {
        let (feed, board) = feed();
        feed.open(Some("ws://test".into()), None, Vec::new());
        feed.set_topics([
            testing::ros1_topic("/a", "pkg/V", testing::V),
            testing::ros1_topic("/b", "pkg/V", testing::V),
        ]);
        feed.set_wanted(BTreeSet::from(["/a".to_owned()]));
        (feed, timeline_of(board))
    }

    #[test]
    fn a_live_track_should_grow_with_each_message_and_say_whether_it_is_taken() {
        let (_feed, timeline) = live();
        let a = testing::ros1_topic("/a", "pkg/V", testing::V);

        timeline.take(&[
            testing::message(&a, 10 * MS, testing::v(0.0)),
            testing::message(&a, 30 * MS, testing::v(0.0)),
            // Late, out of order: put where it belongs.
            testing::message(&a, 20 * MS, testing::v(0.0)),
        ]);
        let answer = json_of(&*timeline, json!({"what": "tracks"}));

        assert_eq!(answer["source"], "live");
        assert_eq!(
            (answer["from_ns"].clone(), answer["to_ns"].clone()),
            (json!((10 * MS).to_string()), json!((30 * MS).to_string()))
        );
        assert_eq!(
            answer["tracks"],
            json!([
                {"topic": "/a", "schema": "pkg/V", "count": 3, "first_ns": (10 * MS).to_string(),
                 "last_ns": (30 * MS).to_string(), "gaps": 0, "taken": true},
                {"topic": "/b", "schema": "pkg/V", "count": 0, "first_ns": null,
                 "last_ns": null, "gaps": 0, "taken": false},
            ])
        );
    }

    #[test]
    fn a_live_track_should_count_its_messages_in_order_and_find_its_gaps() {
        let (_feed, timeline) = live();
        let a = testing::ros1_topic("/a", "pkg/V", testing::V);
        let messages: Vec<Message> = (0..100u64)
            .map(|i| i * 10 * MS)
            .filter(|t| !(400 * MS + 1..700 * MS).contains(t))
            .map(|t| testing::message(&a, t, testing::v(0.0)))
            .collect();

        timeline.take(&messages);
        let bytes = binary_of(
            &*timeline,
            json!({"what": "density", "from_ns": "0", "to_ns": (1_000 * MS).to_string(),
                   "columns": 2, "topics": ["/a"]}),
        );

        assert_eq!(
            bytes,
            encode(
                0,
                1_000 * MS,
                2,
                &[Counted {
                    counts: vec![41, 30],
                    gaps: vec![Gap {
                        from_ns: 400 * MS,
                        to_ns: 700 * MS,
                        period_ns: 10 * MS
                    }],
                    ..Counted::default()
                }]
            )
        );
    }

    #[test]
    fn a_live_track_should_let_go_of_messages_older_than_it_keeps() {
        let (_feed, timeline) = live();
        let a = testing::ros1_topic("/a", "pkg/V", testing::V);

        timeline.take(&[
            testing::message(&a, 1, testing::v(0.0)),
            testing::message(&a, 2 + LIVE_KEPT_NS, testing::v(0.0)),
        ]);
        let answer = json_of(&*timeline, json!({"what": "tracks"}));

        assert_eq!(answer["tracks"][0]["count"], 1);
    }

    #[test]
    fn another_source_should_start_the_live_tracks_from_nothing() {
        let (_feed, timeline) = live();
        let a = testing::ros1_topic("/a", "pkg/V", testing::V);
        timeline.take(&[testing::message(&a, 10 * MS, testing::v(0.0))]);

        timeline.restart(&Restart {
            why: Why::Opened,
            at_ns: None,
            epoch: 2,
        });
        let answer = json_of(&*timeline, json!({"what": "tracks"}));

        assert_eq!(answer["tracks"][0]["count"], 0);
    }

    #[test]
    fn a_live_connection_made_again_should_keep_what_came_before() {
        let (_feed, timeline) = live();
        let a = testing::ros1_topic("/a", "pkg/V", testing::V);
        timeline.take(&[testing::message(&a, 10 * MS, testing::v(0.0))]);

        timeline.restart(&Restart {
            why: Why::Reconnected,
            at_ns: None,
            epoch: 2,
        });
        let answer = json_of(&*timeline, json!({"what": "tracks"}));

        assert_eq!(answer["tracks"][0]["count"], 1);
    }

    #[test]
    fn no_source_should_have_no_tracks() {
        let (_feed, board) = feed();
        let timeline = timeline_of(board);

        let answer = json_of(&*timeline, json!({"what": "tracks"}));

        assert_eq!(answer["source"], "none");
        assert_eq!(answer["tracks"], json!([]));
    }

    /// A timeline on a live source whose `/camera` and `/video` are taken.
    fn live_cameras() -> (
        Feed,
        Arc<dyn Processor>,
        Arc<crate::Topic>,
        Arc<crate::Topic>,
    ) {
        let (feed, board) = feed();
        feed.open(Some("ws://test".into()), None, Vec::new());
        let camera = testing::ros1_topic("/camera", "sensor_msgs/Image", IMAGE);
        let video = testing::ros1_topic("/video", "foxglove_msgs/CompressedVideo", VIDEO);
        feed.set_topics([Arc::clone(&camera), Arc::clone(&video)]);
        feed.set_wanted(BTreeSet::from(["/camera".to_owned(), "/video".to_owned()]));
        (feed, timeline_of(board), camera, video)
    }

    #[test]
    fn a_live_cameras_filmstrip_should_show_what_arrived_a_quarter_second_apart_at_least() {
        let (_feed, timeline, camera, _) = live_cameras();
        timeline.take(&[
            testing::message(&camera, 1_000 * MS, picture([255, 0, 0])),
            // Too soon after the last kept: passed over.
            testing::message(&camera, 1_100 * MS, picture([0, 255, 0])),
            testing::message(&camera, 1_500 * MS, picture([0, 0, 255])),
        ]);

        let (slots, pictures) =
            read_film(&film_of(&*timeline, "/camera", &[900, 1_200, 1_600], &[]));

        assert_eq!(slots, [0, 1_000 * MS, 1_500 * MS]);
        let firsts: Vec<_> = pictures
            .iter()
            .map(|(log, kind, w, h, _, data)| (*log, *kind, *w, *h, data[..4].to_vec()))
            .collect();
        assert_eq!(
            firsts,
            [
                (1_000 * MS, 1, 4, 2, vec![255, 0, 0, 255]),
                (1_500 * MS, 1, 4, 2, vec![0, 0, 255, 255]),
            ]
        );
    }

    #[test]
    fn a_live_videos_filmstrip_should_show_its_keyframes_as_they_arrived() {
        use crate::processor::video::bitstream::tests::{access_units, fixture};
        let (_feed, timeline, _, video) = live_cameras();
        let messages: Vec<_> = access_units(&fixture("h264-x264.h264"), false)
            .into_iter()
            .enumerate()
            .map(|(i, unit)| {
                let t = 1_000 * MS + 100 * MS * i as u64;
                let data = testing::Ros1::default()
                    .time(t)
                    .string("camera")
                    .bytes(&unit)
                    .string("h264")
                    .done();
                testing::message(&video, t, data)
            })
            .collect();
        timeline.take(&messages);

        let (slots, pictures) =
            read_film(&film_of(&*timeline, "/video", &[1_050, 1_450, 1_550], &[]));

        assert_eq!(slots, [1_000 * MS, 1_000 * MS, 1_500 * MS]);
        let keys: Vec<_> = pictures
            .iter()
            .map(|(log, kind, _, _, codec, data)| (*log, *kind, codec.clone(), data.len() > 100))
            .collect();
        assert_eq!(
            keys,
            [
                (1_000 * MS, 2, "avc1.42c00d".to_string(), true),
                (1_500 * MS, 2, "avc1.42c00d".to_string(), true),
            ]
        );
    }

    #[test]
    fn a_live_camera_nothing_took_should_show_nothing() {
        let (_feed, timeline, _, _) = live_cameras();

        let (slots, pictures) = read_film(&film_of(&*timeline, "/camera", &[1_000, 2_000], &[]));

        assert_eq!((slots, pictures.len()), (vec![0, 0], 0));
    }

    #[test]
    fn a_live_cameras_pictures_should_be_let_go_of_when_another_source_opens() {
        let (feed, timeline, camera, _) = live_cameras();
        timeline.take(&[testing::message(&camera, 1_000 * MS, picture([255, 0, 0]))]);

        feed.open(Some("ws://other".into()), None, Vec::new());
        feed.set_topics([Arc::clone(&camera)]);
        timeline.restart(&Restart {
            why: Why::Opened,
            at_ns: None,
            epoch: 2,
        });

        let (slots, _) = read_film(&film_of(&*timeline, "/camera", &[2_000], &[]));
        assert_eq!(slots, [0]);
    }

    #[test]
    fn live_cameras_over_their_budget_should_thin_the_one_holding_most() {
        let camera = testing::ros1_topic("/camera", "sensor_msgs/Image", IMAGE);
        let small = testing::ros1_topic("/small", "sensor_msgs/Image", IMAGE);
        let mut live = Live::default();
        for i in 0..8 {
            let t = 1_000 * MS * (i + 1);
            live.film.entry(Arc::clone(&camera.name)).or_default().take(
                &camera,
                t,
                &bytes::Bytes::from(vec![0; 100]),
            );
            live.film.entry(Arc::clone(&small.name)).or_default().take(
                &small,
                t,
                &bytes::Bytes::from(vec![0; 10]),
            );
        }

        live.thin_film_to(500);

        let kept = |name: &str| live.film[name].copy().0;
        // Halved, keeping the newest: 4 × 100 + 8 × 10 is within 500.
        assert_eq!(
            kept("/camera"),
            [2_000 * MS, 4_000 * MS, 6_000 * MS, 8_000 * MS]
        );
        assert_eq!(kept("/small").len(), 8);
    }
}
