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
//!   gaps that reach into that time, laid out as `DTL1` ([`encode`]), tracks in the order
//!   asked. A topic the source does not have answers with nothing in it.
//!
//! Counting a column is two binary searches of the topic's times, so an answer costs the
//! columns times the log of the messages, whatever the zoom: 50 tracks of 2,000 columns
//! over a million messages take about a millisecond.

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

/// What an answer of counts starts with; changed whenever its layout changes.
pub const MAGIC: &[u8; 4] = b"DTL1";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn make(context: &Context) -> Arc<dyn Processor> {
    Arc::new(Timeline {
        source: context.source.clone(),
        recorded: Mutex::new(None),
        live: Mutex::new(Live::default()),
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

fn gap_of(finding: &Finding) -> Option<Gap> {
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
fn edge(from: u64, to: u64, columns: usize, i: usize) -> u64 {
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
fn partition(len: usize, at: &impl Fn(usize) -> u64, t: u64) -> usize {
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
}

/// An answer of counts, laid out as `DTL1`, little-endian:
///
/// | Bytes | What |
/// |---|---|
/// | 4 | `DTL1` |
/// | 4 | `u32` columns |
/// | 4 | `u32` tracks |
/// | 4 | `u32` zero, kept for later |
/// | 8 | `u64` the time asked from, in nanoseconds |
/// | 8 | `u64` the time asked to |
///
/// then for each track, in the order asked: `u32` its gaps, `u32` its messages in the
/// time asked about, `u32` × columns its counts, and for each gap `u64` from, `u64` to and
/// `u64` the usual period, in nanoseconds. Every part starts at a multiple of four bytes.
pub fn encode(from: u64, to: u64, columns: usize, tracks: &[Counted]) -> Vec<u8> {
    let size = 32
        + tracks
            .iter()
            .map(|t| 8 + 4 * columns + 24 * t.gaps.len())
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
        for i in 0..columns {
            out.extend_from_slice(&track.counts.get(i).copied().unwrap_or(0).to_le_bytes());
        }
        for gap in &track.gaps {
            out.extend_from_slice(&gap.from_ns.to_le_bytes());
            out.extend_from_slice(&gap.to_ns.to_le_bytes());
            out.extend_from_slice(&gap.period_ns.to_le_bytes());
        }
    }
    out
}

/// A recorded topic: every message's log time, in order, and where it went quiet.
#[derive(Debug, Default)]
struct Track {
    times: Vec<u64>,
    gaps: Vec<Gap>,
}

/// The tracks of the recordings open, read once.
#[derive(Debug)]
struct Recorded {
    tracks: BTreeMap<String, Track>,
    took_ms: f64,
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
    }
}

/// The recordings' tracks, read once by whichever question comes first.
type Reading = Arc<OnceLock<Result<Arc<Recorded>, String>>>;

struct Timeline {
    source: SourceView,
    /// The recordings' tracks, by the generation of the source they were read from.
    recorded: Mutex<Option<(u64, Reading)>>,
    live: Mutex<Live>,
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
                let times = recording.files.times().map_err(|e| e.to_string())?;
                let tracks = times
                    .into_iter()
                    .map(|(topic, times)| {
                        let gaps = gaps_of(&times);
                        (topic, Track { times, gaps })
                    })
                    .collect();
                Ok(Arc::new(Recorded {
                    tracks,
                    took_ms: started.elapsed().as_secs_f64() * 1e3,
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
                    let times = track.map_or(&[][..], |t| &t.times);
                    json!({
                        "topic": name,
                        "schema": schema_of(name),
                        "count": times.len(),
                        "first_ns": text(times.first().copied()),
                        "last_ns": text(times.last().copied()),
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
        let counted: Vec<Counted> = if let Some(recorded) = self.recorded() {
            let recorded = recorded?;
            question
                .topics
                .iter()
                .map(|topic| match recorded.tracks.get(topic) {
                    None => Counted {
                        counts: vec![0; columns],
                        gaps: Vec::new(),
                    },
                    Some(track) => Counted {
                        counts: count_columns(
                            track.times.len(),
                            |i| track.times[i],
                            from,
                            to,
                            columns,
                        ),
                        gaps: track.gaps.iter().copied().filter(reaches).collect(),
                    },
                })
                .collect()
        } else {
            let live = lock(&self.live);
            question
                .topics
                .iter()
                .map(|topic| match live.tracks.get(topic.as_str()) {
                    None => Counted {
                        counts: vec![0; columns],
                        gaps: Vec::new(),
                    },
                    Some(track) => Counted {
                        counts: count_columns(
                            track.times.len(),
                            |i| track.times[i],
                            from,
                            to,
                            columns,
                        ),
                        gaps: track.gaps.iter().copied().filter(reaches).collect(),
                    },
                })
                .collect()
        };
        Ok(encode(from, to, columns, &counted))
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
            other => Err(format!(
                "the timeline answers \"tracks\" and \"density\", not {other:?}"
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
            },
            Counted::default(),
        ];

        let bytes = encode(10, 20, 2, &tracks);

        let mut expected = b"DTL1".to_vec();
        for n in [2u32, 2, 0] {
            expected.extend_from_slice(&n.to_le_bytes());
        }
        for n in [10u64, 20] {
            expected.extend_from_slice(&n.to_le_bytes());
        }
        for n in [1u32, 3, 1, 2] {
            expected.extend_from_slice(&n.to_le_bytes());
        }
        for n in [5u64, 6, 7] {
            expected.extend_from_slice(&n.to_le_bytes());
        }
        // A track with no counts given is zeros.
        for n in [0u32, 0, 0, 0] {
            expected.extend_from_slice(&n.to_le_bytes());
        }
        assert_eq!(bytes, expected);
    }

    /// The bytes `apps/desktop/src/lib/timeline/density.ts` is tested against: two tracks
    /// of five columns, one with two gaps, over times past what a JavaScript number holds.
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
            },
            Counted {
                counts: vec![9, 9, 9, 9, 9],
                gaps: Vec::new(),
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
            },
            Counted {
                counts: vec![0; 10],
                gaps: Vec::new(),
            },
            Counted {
                counts: vec![1; 10],
                gaps: Vec::new(),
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
                    gaps: Vec::new()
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
}
