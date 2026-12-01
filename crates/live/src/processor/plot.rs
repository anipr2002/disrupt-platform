//! Plot: message paths read into engine signals, which the plots draw like any other
//! signal, with min/max per pixel (rule 1 of `docs/plan.md`); and paths checked and
//! completed as they are typed.
//!
//! Asked `{"paths":["/odom.pose.pose.position.x"]}`, it plots those paths for that panel
//! from now on, in place of what the panel plotted before, and answers
//! `{"plots":[{"path","signal","problem","loading","played"}]}`: the engine signal each
//! path's numbers go to, named by the path with the source's name as its source, or null with
//! `problem` saying why it is not plotted. Asked `{"check":"/odom.pose.po"}`, it answers
//! `{"problem":{"message","start","end"},"type_name","replace":[s,e],"suggestions":
//! [{"text","detail"}]}`, as [`crate::path::check`] says, with offsets in UTF-16 units as
//! JavaScript counts. A path is plotted while some panel plots it.
//!
//! Each path is compiled to a reader that takes the number straight from a message's
//! bytes (ROS 1 and CDR) or from the decoded message (the other encodings). From a live
//! source, each message of a plotted topic is read as it arrives; the engine takes
//! samples in time order, and a bridge can deliver a topic's messages out of order
//! (`docs/learnings.md`, 2026-11-28), so each batch is put in order first, and a message
//! older than one already appended is counted as late and left out.
//!
//! From files, a path's whole range is read at once, as Foxglove's Plot does, on a
//! thread of its own: the topic's blocks decompressed across cores by `disrupt_files`,
//! the number read from each message by the compiled reader. `loading` is true until it
//! is done. Messages played back are not read again. A user script's output is not in
//! the files, so it is read as it plays, and `played` says so: what the signal holds
//! grows, and starts again from a seek.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use disrupt_engine::{Engine, SignalId};
use disrupt_files::Topics;
use disrupt_paths::Series;
use serde::Deserialize;
use serde_json::{Value as Json, json};

use crate::path::{self, PathCheck, Read, TopicRef};
use crate::problems::{Kind, Level, Problem};
use crate::source::{Recorded, SourceView};
use crate::topic::Topic;

use super::{Answer, Asked, Context, Message, Panel, Processor, Restart, Why};

/// Samples each path plotted from a live source keeps: ten minutes of a 1 kHz topic.
pub const PLOT_CAPACITY: usize = 600_000;
/// The most samples a path read whole from files keeps: past this, the newest.
pub const LOAD_WHOLE_RANGE_MOST: usize = 20_000_000;
/// Messages read from files before their numbers are appended.
const LOAD_BATCH: usize = 65_536;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What happened to a plotted path's messages so far.
#[derive(Debug, Default)]
struct Running {
    series: Option<Series>,
    last_t: Option<i64>,
    late: u64,
    failures: u64,
    last_failure: Option<String>,
    /// Messages past what the signal keeps, read whole from files.
    beyond: u64,
    /// Why reading the files failed.
    unread: Option<String>,
}

/// A path being plotted: where its numbers go and how they are read.
#[derive(Debug)]
pub(crate) struct Plotted {
    /// The path, as typed.
    pub text: String,
    /// The topic it was planned for.
    pub topic: Arc<Topic>,
    /// The engine signal its numbers go to.
    pub signal: SignalId,
    read: Read,
    running: Mutex<Running>,
    /// Read whole from files, so messages played back are not read again.
    whole: bool,
    loading: AtomicBool,
}

impl Plotted {
    /// A path whose numbers, read by `read`, go to `signal`, which already holds samples
    /// up to `since`, if any.
    pub(crate) fn new(
        text: String,
        topic: Arc<Topic>,
        signal: SignalId,
        read: Read,
        series: Option<Series>,
        since: Option<i64>,
    ) -> Self {
        Self {
            text,
            topic,
            signal,
            read,
            running: Mutex::new(Running {
                series,
                last_t: since,
                ..Running::default()
            }),
            whole: false,
            loading: AtomicBool::new(false),
        }
    }

    /// Reads this path's number from each of `messages` (all of its topic) and appends
    /// them, in time order, to its signal.
    pub(crate) fn take(&self, messages: &[&Message], engine: &Engine) {
        let mut read: Vec<(i64, f64)> = Vec::with_capacity(messages.len());
        let mut running = lock(&self.running);
        for message in messages {
            match self.read.number(&message.data) {
                Ok(Some(value)) => {
                    read.push((i64::try_from(message.log_time).unwrap_or(i64::MAX), value));
                }
                Ok(None) => {}
                Err(why) => {
                    running.failures += 1;
                    running.last_failure = Some(why);
                }
            }
        }
        self.append(read, &mut running, engine);
    }

    fn append(&self, mut read: Vec<(i64, f64)>, running: &mut Running, engine: &Engine) {
        read.sort_by_key(|(t, _)| *t);
        let mut times = Vec::with_capacity(read.len());
        let mut values = Vec::with_capacity(read.len());
        for (t, value) in read {
            if running.last_t.is_some_and(|last| t < last) {
                // Read whole from files, in order: what the signal already holds, from
                // the same files opened before.
                if !self.whole {
                    running.late += 1;
                }
                continue;
            }
            running.last_t = Some(t);
            let value = match running.series.as_mut() {
                Some(series) => match series.push(t, value) {
                    Some(value) => value,
                    None => continue,
                },
                None => value,
            };
            times.push(t);
            values.push(value);
        }
        if !times.is_empty()
            && let Err(error) = engine.append(self.signal, &times, &values)
        {
            tracing::warn!(path = %self.text, %error, "the engine refused a plotted path's samples");
        }
    }

    /// Whether its whole range is still being read.
    fn loading(&self) -> bool {
        self.loading.load(Ordering::Acquire)
    }

    /// What went wrong with this path's messages, for Problems.
    pub(crate) fn problems(&self) -> Vec<Problem> {
        let running = lock(&self.running);
        let topic = self.topic.name.to_string();
        let plural = |n: u64| if n == 1 { "message" } else { "messages" };
        let mut out = Vec::new();
        if running.failures > 0 {
            out.push(Problem {
                level: Level::Error,
                kind: Kind::Decoding,
                topic: Some(topic.clone()),
                message: format!(
                    "`{}` could not be read from {} {}: {}",
                    self.text,
                    running.failures,
                    plural(running.failures),
                    running.last_failure.as_deref().unwrap_or("no reason given"),
                ),
                count: Some(running.failures),
                from_ns: None,
                until_ns: None,
                action: None,
            });
        }
        if running.late > 0 {
            out.push(Problem {
                level: Level::Warning,
                kind: Kind::Late,
                topic: Some(topic.clone()),
                message: format!(
                    "{} {} on `{topic}` arrived after a later one, so `{}` leaves them out",
                    running.late,
                    plural(running.late),
                    self.text,
                ),
                count: Some(running.late),
                from_ns: None,
                until_ns: None,
                action: None,
            });
        }
        if running.beyond > 0 {
            out.push(Problem {
                level: Level::Warning,
                kind: Kind::Decoding,
                topic: Some(topic.clone()),
                message: format!(
                    "`{topic}` holds more messages than a plot keeps, so `{}` shows its last {LOAD_WHOLE_RANGE_MOST}",
                    self.text,
                ),
                count: Some(running.beyond),
                from_ns: None,
                until_ns: None,
                action: None,
            });
        }
        if let Some(why) = &running.unread {
            out.push(Problem {
                level: Level::Error,
                kind: Kind::File,
                topic: Some(topic),
                message: format!("`{}` could not be read from the files: {why}", self.text),
                count: None,
                from_ns: None,
                until_ns: None,
                action: None,
            });
        }
        out
    }
}

/// A path asked to be plotted: the topic it was planned against, if offered then, and
/// how it is read, or why it is not plotted.
struct Entry {
    against: Option<Arc<Topic>>,
    plotted: Result<Arc<Plotted>, String>,
}

#[derive(Default)]
struct State {
    /// The paths each panel plots.
    panels: HashMap<Panel, Vec<String>>,
    /// Every path some panel plots.
    plots: HashMap<String, Entry>,
    /// The paths plotted, by topic, for messages.
    by_topic: HashMap<Arc<str>, Vec<Arc<Plotted>>>,
    /// The topics paths name, and the topic each was planned against.
    planned: HashMap<Arc<str>, Option<Arc<Topic>>>,
    /// The source the plans were made for.
    generation: u64,
}

/// Plot's processor.
pub(crate) struct Plot {
    engine: Arc<Engine>,
    source: SourceView,
    state: Mutex<State>,
}

pub(crate) fn make(context: &Context) -> Arc<dyn Processor> {
    Arc::new(Plot {
        engine: Arc::clone(&context.engine),
        source: context.source.clone(),
        state: Mutex::new(State::default()),
    })
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Question {
    Paths { paths: Vec<String> },
    Check { check: String },
}

/// A byte offset into `text` as an offset in UTF-16 code units, as JavaScript counts.
pub(crate) fn utf16_at(text: &str, byte: usize) -> usize {
    let mut byte = byte.min(text.len());
    while !text.is_char_boundary(byte) {
        byte -= 1;
    }
    text[..byte].encode_utf16().count()
}

fn check_answer(typed: &str, check: &PathCheck) -> Json {
    let at = |byte| utf16_at(typed, byte);
    json!({
        "problem": check.problem.as_ref().map(|problem| json!({
            "message": problem.message,
            "start": at(problem.start),
            "end": at(problem.end),
        })),
        "type_name": check.type_name,
        "replace": [at(check.replace.0), at(check.replace.1)],
        "suggestions": check.suggestions.iter().map(|s| json!({
            "text": s.text,
            "detail": s.detail,
        })).collect::<Vec<_>>(),
    })
}

/// The topic a path names: what comes before its first field.
fn topic_of(path: &str) -> &str {
    let path = path.trim_start();
    let end = path
        .bytes()
        .position(|b| !(b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'/'))
        .unwrap_or(path.len());
    &path[..end]
}

impl Plot {
    /// Plans every path some panel plots that is not planned for its topic as offered now.
    fn replan(&self, state: &mut State) {
        let generation = self.source.generation();
        if generation != state.generation {
            state.generation = generation;
            state.plots.clear();
        }
        let wanted: BTreeSet<String> = state.panels.values().flatten().cloned().collect();
        state.plots.retain(|path, _| wanted.contains(path));
        let topics = self.source.topics();
        let current = |name: &str| topics.iter().find(|topic| &*topic.name == name);
        let name = self.source.name().unwrap_or_default();
        let recording = self.source.recording();
        for text in &wanted {
            let now = current(topic_of(text)).cloned();
            let fresh = state
                .plots
                .get(text)
                .is_some_and(|entry| match (&entry.against, &now) {
                    (Some(against), Some(now)) => Arc::ptr_eq(against, now),
                    (None, None) => true,
                    _ => false,
                });
            if fresh {
                continue;
            }
            // Read without a break up to now: planned again only because its topic was
            // offered again under a new channel.
            let unbroken = state
                .plots
                .get(text)
                .is_some_and(|entry| entry.plotted.is_ok());
            let references: Vec<TopicRef<'_>> = topics.iter().map(|t| t.reference()).collect();
            let entry = path::plan(text, &references).and_then(|plan| {
                let topic = current(&plan.topic)
                    .cloned()
                    .ok_or_else(|| format!("`{}` cannot be subscribed to", plan.topic))?;
                let capacity = match &recording {
                    Some(recording) => recording
                        .counts
                        .get(&*topic.name)
                        .map_or(PLOT_CAPACITY, |&count| {
                            usize::try_from(count).unwrap_or(usize::MAX)
                        })
                        .clamp(PLOT_CAPACITY, LOAD_WHOLE_RANGE_MOST),
                    None => PLOT_CAPACITY,
                };
                let signal = self.engine.signal(&name, text, "", capacity);
                // Planned again, it carries on after what it has.
                let mut since = self.engine.latest_of(signal);
                // Plotted again after a stretch when nothing read it (no panel plotted
                // it, its topic was not offered, the connection was lost), nothing was
                // read then: a `NaN` says so, as other sources mark a gap, so the plot
                // leaves a gap there rather than drawing a line across it. Files are read
                // whole, so they have no such stretch.
                let whole = recording.is_some() && !topic.scripted;
                // Read as a recording plays, it starts empty: what the signal held came
                // from playing it before, and would make what plays now look late.
                if recording.is_some() && !whole {
                    if let Err(error) = self.engine.clear(signal) {
                        tracing::warn!(path = %text, %error, "the engine refused to clear a plotted path");
                    }
                    since = None;
                }
                if recording.is_none()
                    && !unbroken
                    && let Some(last) = since
                {
                    let at = last.saturating_add(1);
                    match self.engine.append(signal, &[at], &[f64::NAN]) {
                        Ok(()) => since = Some(at),
                        Err(error) => {
                            tracing::warn!(path = %text, %error, "the engine refused a plotted path's gap");
                        }
                    }
                }
                let mut plotted =
                    Plotted::new(text.clone(), topic, signal, plan.read, plan.series, since);
                plotted.whole = whole;
                let plotted = Arc::new(plotted);
                if let Some(recording) = recording.as_ref().filter(|_| whole) {
                    load(
                        &plotted,
                        Arc::clone(recording),
                        Arc::clone(&self.engine),
                        self.source.clone(),
                        generation,
                    );
                }
                Ok(plotted)
            });
            state.plots.insert(
                text.clone(),
                Entry {
                    against: now,
                    plotted: entry,
                },
            );
        }
        state.by_topic.clear();
        state.planned = wanted
            .iter()
            .map(|path| {
                let name = topic_of(path);
                (Arc::from(name), current(name).cloned())
            })
            .collect();
        for entry in state.plots.values() {
            if let Ok(plotted) = &entry.plotted {
                state
                    .by_topic
                    .entry(Arc::clone(&plotted.topic.name))
                    .or_default()
                    .push(Arc::clone(plotted));
            }
        }
    }

    fn statuses(state: &State, paths: &[String]) -> Json {
        let plots: Vec<Json> = paths
            .iter()
            .map(
                |path| match state.plots.get(path).map(|entry| &entry.plotted) {
                    Some(Ok(plotted)) => json!({
                        "path": path,
                        "signal": plotted.signal.0,
                        "problem": null,
                        "loading": plotted.loading(),
                        "played": !plotted.whole && plotted.topic.scripted,
                    }),
                    Some(Err(why)) => json!({
                        "path": path,
                        "signal": null,
                        "problem": why,
                        "loading": false,
                    }),
                    None => json!({
                        "path": path,
                        "signal": null,
                        "problem": "Not read yet",
                        "loading": false,
                    }),
                },
            )
            .collect();
        json!({ "plots": plots })
    }
}

/// Reads `plotted`'s whole range from `recording` into its signal, on a thread of its
/// own; stops early if the path stops being plotted or another source is opened.
fn load(
    plotted: &Arc<Plotted>,
    recording: Arc<Recorded>,
    engine: Arc<Engine>,
    source: SourceView,
    generation: u64,
) {
    plotted.loading.store(true, Ordering::Release);
    let weak: Weak<Plotted> = Arc::downgrade(plotted);
    let spawned = std::thread::Builder::new()
        .name("disrupt-plot-load".into())
        .spawn(move || {
            let Some(range) = recording.time.clone() else {
                if let Some(plotted) = weak.upgrade() {
                    plotted.loading.store(false, Ordering::Release);
                }
                return;
            };
            let topic = match weak.upgrade() {
                Some(plotted) => plotted.topic.name.to_string(),
                None => return,
            };
            let messages = recording.files.messages(&Topics::only([topic]), range);
            let mut batch: Vec<(i64, f64)> = Vec::with_capacity(LOAD_BATCH);
            let mut taken = 0usize;
            let mut failed: Option<String> = None;
            let flush = |plotted: &Plotted, batch: &mut Vec<(i64, f64)>| {
                let mut running = lock(&plotted.running);
                plotted.append(std::mem::take(batch), &mut running, &engine);
            };
            for message in messages {
                let Some(plotted) = weak.upgrade() else {
                    return;
                };
                if source.generation() != generation {
                    return;
                }
                let message = match message {
                    Ok(message) => message,
                    Err(error) => {
                        failed = Some(error.to_string());
                        break;
                    }
                };
                taken += 1;
                match plotted.read.number(&message.data) {
                    Ok(Some(value)) => {
                        batch.push((i64::try_from(message.log_time).unwrap_or(i64::MAX), value))
                    }
                    Ok(None) => {}
                    Err(why) => {
                        let mut running = lock(&plotted.running);
                        running.failures += 1;
                        running.last_failure = Some(why);
                    }
                }
                if batch.len() == LOAD_BATCH {
                    flush(&plotted, &mut batch);
                }
            }
            if let Some(plotted) = weak.upgrade() {
                flush(&plotted, &mut batch);
                let mut running = lock(&plotted.running);
                running.beyond = (taken.saturating_sub(LOAD_WHOLE_RANGE_MOST)) as u64;
                running.unread = failed;
                drop(running);
                plotted.loading.store(false, Ordering::Release);
            }
        });
    if let Err(error) = spawned {
        lock(&plotted.running).unread = Some(format!("no thread to read it on: {error}"));
        plotted.loading.store(false, Ordering::Release);
    }
}

impl Processor for Plot {
    fn take(&self, messages: &[Message]) {
        let mut state = lock(&self.state);
        // A topic offered again under a new channel is planned again first.
        let stale = messages.iter().any(|message| {
            state
                .planned
                .get(&message.topic.name)
                .is_some_and(|planned| {
                    planned
                        .as_ref()
                        .is_none_or(|planned| !Arc::ptr_eq(planned, &message.topic))
                })
        });
        if stale {
            self.replan(&mut state);
        }
        if state.by_topic.is_empty() {
            return;
        }
        let mut by_topic: HashMap<&str, Vec<&Message>> = HashMap::new();
        for message in messages {
            if state.by_topic.contains_key(&message.topic.name) {
                by_topic
                    .entry(&message.topic.name)
                    .or_default()
                    .push(message);
            }
        }
        for (topic, messages) in by_topic {
            for plotted in state.by_topic.get(topic).into_iter().flatten() {
                if plotted.whole {
                    continue;
                }
                let own: Vec<&Message> = messages
                    .iter()
                    .copied()
                    .filter(|message| Arc::ptr_eq(&message.topic, &plotted.topic))
                    .collect();
                plotted.take(&own, &self.engine);
            }
        }
    }

    fn restart(&self, restart: &Restart) {
        let mut state = lock(&self.state);
        // A user script's output in a recording is read only as it plays, so a seek
        // plays it again from the new time: what it held before is forgotten.
        if restart.why == Why::Seek && self.source.recording().is_some() {
            for entry in state.plots.values() {
                if let Ok(plotted) = &entry.plotted
                    && !plotted.whole
                {
                    if let Err(error) = self.engine.clear(plotted.signal) {
                        tracing::warn!(path = %plotted.text, %error, "the engine refused to clear a plotted path");
                    }
                    lock(&plotted.running).last_t = None;
                }
            }
        }
        self.replan(&mut state);
    }

    fn ask(&self, asked: &Asked<'_>) -> Result<Answer, String> {
        let question: Question = serde_json::from_value(asked.body.clone())
            .map_err(|_| "ask Plot for {\"paths\":[…]} or {\"check\":\"…\"}".to_string())?;
        match question {
            Question::Check { check } => {
                let topics = self.source.topics();
                let references: Vec<TopicRef<'_>> =
                    topics.iter().map(|topic| topic.reference()).collect();
                let checked = path::check(&check, &references);
                Ok(Answer::Json(check_answer(&check, &checked)))
            }
            Question::Paths { paths } => {
                let mut state = lock(&self.state);
                if paths.is_empty() {
                    state.panels.remove(asked.panel);
                } else {
                    state.panels.insert(asked.panel.clone(), paths.clone());
                }
                self.replan(&mut state);
                Ok(Answer::Json(Self::statuses(&state, &paths)))
            }
        }
    }

    fn forget(&self, panel: &Panel) {
        let mut state = lock(&self.state);
        if state.panels.remove(panel).is_some() {
            self.replan(&mut state);
        }
    }

    fn problems(&self) -> Vec<Problem> {
        let state = lock(&self.state);
        let mut plotted: Vec<&Arc<Plotted>> = state
            .plots
            .values()
            .filter_map(|entry| entry.plotted.as_ref().ok())
            .collect();
        plotted.sort_by(|a, b| a.text.cmp(&b.text));
        let mut seen = HashSet::new();
        plotted
            .into_iter()
            .filter(|plotted| seen.insert(plotted.text.clone()))
            .flat_map(|plotted| plotted.problems())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use bytes::Bytes;
    use disrupt_engine::{Query, Window};

    use super::*;
    use crate::path::plan;
    use crate::processor::dispatch::Dispatch;
    use crate::source::{Board, Feed};
    use crate::topic::SchemaRef;

    fn vector() -> Arc<Topic> {
        Arc::new(Topic::new(
            "/v",
            "ros1",
            Some(SchemaRef {
                name: "pkg/V",
                encoding: "ros1msg",
                data: b"float64 x\nfloat64 y\n",
            }),
        ))
    }

    fn plotted(engine: &Engine, topic: &Arc<Topic>, text: &str) -> Plotted {
        let plan = plan(text, &[topic.reference()]).expect("plans");
        let signal = engine.signal("ws://test", text, "", 1000);
        Plotted::new(
            text.into(),
            Arc::clone(topic),
            signal,
            plan.read,
            plan.series,
            None,
        )
    }

    fn message(topic: &Arc<Topic>, log_time: u64, x: f64) -> Message {
        let mut data = x.to_le_bytes().to_vec();
        data.extend_from_slice(&0f64.to_le_bytes());
        Message {
            topic: Arc::clone(topic),
            log_time,
            received_ns: 0,
            data: Bytes::from(data),
        }
    }

    fn samples(engine: &Engine, signal: SignalId) -> Vec<f32> {
        let frame = engine
            .query(&Query {
                signals: vec![signal],
                window: Window::Range {
                    t0_ns: 0,
                    t1_ns: 1_000,
                },
                buckets: 1000,
            })
            .expect("queries");
        frame.series[0]
            .data
            .points()
            .map(|points| points.chunks(2).map(|p| p[1]).collect())
            .unwrap_or_default()
    }

    #[test]
    fn take_should_append_each_messages_number_in_time_order() {
        let engine = Engine::new(100);
        let topic = vector();
        let path = plotted(&engine, &topic, "/v.x");
        let messages = [
            message(&topic, 30, 3.0),
            message(&topic, 10, 1.0),
            message(&topic, 20, 2.0),
        ];

        path.take(&messages.iter().collect::<Vec<_>>(), &engine);

        assert_eq!(samples(&engine, path.signal), [1.0, 2.0, 3.0]);
        assert!(path.problems().is_empty());
    }

    #[test]
    fn take_should_leave_out_and_count_a_message_older_than_one_appended() {
        let engine = Engine::new(100);
        let topic = vector();
        let path = plotted(&engine, &topic, "/v.x");
        path.take(&[&message(&topic, 20, 2.0)], &engine);

        path.take(
            &[&message(&topic, 10, 1.0), &message(&topic, 30, 3.0)],
            &engine,
        );

        assert_eq!(samples(&engine, path.signal), [2.0, 3.0]);
        let problems = path.problems();
        assert_eq!(problems.len(), 1);
        assert_eq!((problems[0].kind, problems[0].count), (Kind::Late, Some(1)));
    }

    #[test]
    fn take_should_count_messages_that_cannot_be_read_with_the_reason() {
        let engine = Engine::new(100);
        let topic = vector();
        let path = plotted(&engine, &topic, "/v.y");
        let short = Message {
            data: Bytes::from_static(&[1, 2, 3]),
            ..message(&topic, 5, 0.0)
        };

        path.take(&[&short, &message(&topic, 10, 1.0)], &engine);

        let problems = path.problems();
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].kind, Kind::Decoding);
        assert_eq!(problems[0].count, Some(1));
        assert!(
            problems[0]
                .message
                .contains("`/v.y` could not be read from 1 message")
        );
        assert_eq!(samples(&engine, path.signal), [0.0]);
    }

    #[test]
    fn take_should_apply_a_series_function_across_batches() {
        let engine = Engine::new(100);
        let topic = vector();
        let path = plotted(&engine, &topic, "/v.x.@delta");

        path.take(
            &[&message(&topic, 10, 1.0), &message(&topic, 20, 4.0)],
            &engine,
        );
        path.take(&[&message(&topic, 30, 10.0)], &engine);

        assert_eq!(samples(&engine, path.signal), [3.0, 6.0]);
    }

    #[test]
    fn utf16_at_should_count_as_javascript_does() {
        // é is two bytes in UTF-8 and one unit in UTF-16; 𝑥 is four and two.
        let text = "/é.𝑥.y";

        assert_eq!(utf16_at(text, 0), 0);
        assert_eq!(utf16_at(text, 3), 2);
        assert_eq!(utf16_at(text, 8), 5);
        assert_eq!(utf16_at(text, text.len()), 7);
        // Inside a character, its start.
        assert_eq!(utf16_at(text, 2), 1);
    }

    #[test]
    fn topic_of_should_be_what_comes_before_the_first_field() {
        assert_eq!(topic_of("/odom.pose.x"), "/odom");
        assert_eq!(topic_of(" /a/b[0]"), "/a/b");
        assert_eq!(topic_of("/a{x==1}.y"), "/a");
    }

    /// A plot processor on a source whose topics are `topics`, called `ws://test`.
    fn processor(engine: &Arc<Engine>, topics: Vec<Arc<Topic>>) -> (Arc<dyn Processor>, Feed) {
        let board = Arc::new(Board::default());
        let feed = Feed {
            board: Arc::clone(&board),
            dispatch: Arc::new(Dispatch::start(Vec::new()).expect("starts")),
        };
        feed.open(Some("ws://test".into()), None, Vec::new());
        feed.set_topics(topics);
        let plot = make(&Context {
            engine: Arc::clone(engine),
            source: SourceView::new(board),
        });
        (plot, feed)
    }

    fn ask(plot: &dyn Processor, panel: &str, body: Json) -> Json {
        let panel = Panel {
            viewer: 1,
            id: Arc::from(panel),
        };
        let wants = BTreeSet::new();
        match plot.ask(&Asked {
            panel: &panel,
            body: &body,
            wants: &wants,
        }) {
            Ok(Answer::Json(json)) => json,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn asked_paths_should_be_plotted_into_signals_named_by_the_path() {
        let engine = Arc::new(Engine::new(100));
        let topic = vector();
        let (plot, _feed) = processor(&engine, vec![Arc::clone(&topic)]);

        let answer = ask(&*plot, "a", json!({"paths": ["/v.x", "/nothing.x"]}));
        plot.take(&[message(&topic, 10, 7.0)]);

        let signal = engine.signal("ws://test", "/v.x", "", 1);
        assert_eq!(answer["plots"][0]["signal"], signal.0);
        assert_eq!(answer["plots"][1]["signal"], Json::Null);
        assert!(
            answer["plots"][1]["problem"]
                .as_str()
                .is_some_and(|why| why.contains("no topic `/nothing`")),
            "{answer}"
        );
        assert_eq!(samples(&engine, signal), [7.0]);
    }

    #[test]
    fn path_should_stop_being_read_once_no_panel_plots_it() {
        let engine = Arc::new(Engine::new(100));
        let topic = vector();
        let (plot, _feed) = processor(&engine, vec![Arc::clone(&topic)]);
        ask(&*plot, "a", json!({"paths": ["/v.x"]}));
        ask(&*plot, "b", json!({"paths": ["/v.x"]}));

        ask(&*plot, "a", json!({"paths": []}));
        plot.take(&[message(&topic, 10, 1.0)]);
        plot.forget(&Panel {
            viewer: 1,
            id: Arc::from("b"),
        });
        plot.take(&[message(&topic, 20, 2.0)]);

        let signal = engine.signal("ws://test", "/v.x", "", 1);
        assert_eq!(samples(&engine, signal), [1.0]);
    }

    #[test]
    fn topic_offered_again_should_be_planned_again_and_carry_on() {
        let engine = Arc::new(Engine::new(100));
        let topic = vector();
        let (plot, feed) = processor(&engine, vec![Arc::clone(&topic)]);
        ask(&*plot, "a", json!({"paths": ["/v.x"]}));
        plot.take(&[message(&topic, 10, 1.0)]);

        // A reconnection: the same topic, offered again.
        let again = vector();
        feed.set_topics(vec![Arc::clone(&again)]);
        plot.restart(&Restart {
            why: Why::Reconnected,
            at_ns: None,
            epoch: 2,
        });
        plot.take(&[message(&again, 20, 2.0), message(&topic, 15, 9.0)]);

        let signal = engine.signal("ws://test", "/v.x", "", 1);
        assert_eq!(samples(&engine, signal), [1.0, 2.0]);
    }

    #[test]
    fn check_should_complete_against_the_sources_topics_counting_utf16() {
        let engine = Arc::new(Engine::new(100));
        let (plot, _feed) = processor(&engine, vec![vector()]);

        let answer = ask(&*plot, "a", json!({"check": "/v."}));

        let suggestions: Vec<&str> = answer["suggestions"]
            .as_array()
            .expect("suggestions")
            .iter()
            .filter_map(|s| s["text"].as_str())
            .collect();
        assert_eq!(suggestions, ["x", "y"]);
        assert_eq!(answer["replace"], json!([3, 3]));
    }

    #[test]
    fn malformed_question_should_say_what_to_ask() {
        let engine = Arc::new(Engine::new(100));
        let (plot, _feed) = processor(&engine, vec![vector()]);
        let panel = Panel {
            viewer: 1,
            id: Arc::from("a"),
        };
        let wants = BTreeSet::new();
        let body = json!({"what": 1});

        let refused = plot.ask(&Asked {
            panel: &panel,
            body: &body,
            wants: &wants,
        });

        assert!(matches!(refused, Err(why) if why.contains("paths")));
    }

    #[test]
    fn whole_range_should_be_read_from_files_at_once() {
        let folder = tempfile::tempdir().expect("a folder");
        let file = folder.path().join("v.mcap");
        crate::testing::write_mcap(
            &file,
            "/v",
            (0..1000).map(|i| (1_000 + i, f64::from(i as u32))),
        );
        let engine = Arc::new(Engine::new(100));
        let board = Arc::new(Board::default());
        let feed = Feed {
            board: Arc::clone(&board),
            dispatch: Arc::new(Dispatch::start(Vec::new()).expect("starts")),
        };
        let recorded = crate::files::open_recorded(&[file.display().to_string()]).expect("opens");
        let topics = crate::files::topics_of(&recorded);
        feed.open(Some("v.mcap".into()), Some(Arc::new(recorded)), topics);
        let plot = make(&Context {
            engine: Arc::clone(&engine),
            source: SourceView::new(board),
        });

        let first = ask(&*plot, "a", json!({"paths": ["/v.x"]}));
        let deadline = Instant::now() + Duration::from_secs(5);
        let answer = loop {
            let answer = ask(&*plot, "a", json!({"paths": ["/v.x"]}));
            if answer["plots"][0]["loading"] == false {
                break answer;
            }
            assert!(Instant::now() < deadline, "still loading");
            std::thread::sleep(Duration::from_millis(5));
        };

        assert!(first["plots"][0]["signal"].is_number(), "{first}");
        let signal = SignalId(
            u32::try_from(answer["plots"][0]["signal"].as_u64().expect("a signal")).expect("fits"),
        );
        let read = engine
            .samples_between(signal, 0, i64::MAX, 2000)
            .expect("reads");
        assert_eq!(read.len(), 1000);
        assert_eq!((read[0].t_ns, read[0].value), (1_000, 0.0));
        assert_eq!((read[999].t_ns, read[999].value), (1_999, 999.0));
    }

    #[test]
    fn scripted_topic_in_a_recording_should_be_read_as_played_and_again_after_a_seek() {
        let folder = tempfile::tempdir().expect("a folder");
        let file = folder.path().join("v.mcap");
        crate::testing::write_mcap(&file, "/v", [(100, 1.0)]);
        let engine = Arc::new(Engine::new(100));
        let board = Arc::new(Board::default());
        let feed = Feed {
            board: Arc::clone(&board),
            dispatch: Arc::new(Dispatch::start(Vec::new()).expect("starts")),
        };
        let recorded = crate::files::open_recorded(&[file.display().to_string()]).expect("opens");
        let topics = crate::files::topics_of(&recorded);
        feed.open(Some("v.mcap".into()), Some(Arc::new(recorded)), topics);
        let output = crate::scripts::ScriptOutput {
            topic: "/doubled".into(),
            schema_name: "doubled".into(),
            schema: Some(r#"{"type":"object","properties":{"data":{"type":"number"}}}"#.into()),
        };
        let scripted = crate::scripts::Scripted::new(1, &output);
        let topic = Arc::clone(&scripted.topic);
        feed.with_scripts(|scripts, _| scripts.insert(Arc::from("/doubled"), scripted));
        let plot = make(&Context {
            engine: Arc::clone(&engine),
            source: SourceView::new(board),
        });
        let json = |t: u64, x: f64| Message {
            topic: Arc::clone(&topic),
            log_time: t,
            received_ns: 0,
            data: Bytes::from(format!(r#"{{"data":{x}}}"#)),
        };

        // Played before, when the same recording was open: what it left is forgotten.
        let before = engine.signal("v.mcap", "/doubled.data", "", PLOT_CAPACITY);
        engine.append(before, &[900], &[9.0]).expect("appends");

        let answer = ask(&*plot, "a", json!({"paths": ["/doubled.data"]}));
        let signal = SignalId(
            u32::try_from(answer["plots"][0]["signal"].as_u64().expect("plotted")).expect("fits"),
        );
        plot.take(&[json(200, 2.0), json(300, 4.0)]);
        let played = samples(&engine, signal);
        plot.restart(&Restart {
            why: Why::Seek,
            at_ns: Some(100),
            epoch: 2,
        });
        let cleared = samples(&engine, signal);
        plot.take(&[json(150, 6.0)]);

        assert_eq!(answer["plots"][0]["loading"], false, "{answer}");
        assert_eq!(answer["plots"][0]["played"], true, "{answer}");
        assert_eq!(signal, before);
        assert_eq!(played, [2.0, 4.0]);
        assert!(cleared.is_empty(), "{cleared:?}");
        assert_eq!(samples(&engine, signal), [6.0]);
    }
}
