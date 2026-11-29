//! Plotted paths read into the engine, on a thread of their own.
//!
//! The connection's task hands over each message of a plotted topic as it arrives (its
//! bytes are a slice of the frame they came in, so nothing is copied) and goes back to
//! reading the socket. This thread takes whatever has arrived since it last looked, reads
//! each plotted path's number from each message, and appends them to the path's engine
//! signal, so the plots draw them with min/max per pixel like any other signal.
//!
//! The engine takes samples in time order. A bridge can deliver a topic's messages out of
//! order (`docs/learnings.md`, 2026-11-28), so each batch is put in order first, and a
//! message older than one already appended is counted as late and left out, never
//! drawn in the wrong place.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use bytes::Bytes;
use disrupt_engine::{Engine, SignalId};
use disrupt_paths::Series;

use crate::path::Read;
use crate::problems::{Kind, Level, Problem};

/// One message of a plotted topic, waiting to be read.
#[derive(Debug, Clone)]
pub(crate) struct Job {
    /// Its topic.
    pub topic: Arc<str>,
    /// When the server logged it, in nanoseconds.
    pub log_time: u64,
    /// Its bytes.
    pub data: Bytes,
}

/// What happened to a plotted path's messages so far.
#[derive(Debug, Default)]
struct Running {
    series: Option<Series>,
    last_t: Option<i64>,
    late: u64,
    failures: u64,
    last_failure: Option<String>,
}

/// A path being plotted: where its numbers go and how they are read.
#[derive(Debug)]
pub(crate) struct Plotted {
    /// The path, as typed.
    pub text: String,
    /// Its topic.
    pub topic: Arc<str>,
    /// The engine signal its numbers go to.
    pub signal: SignalId,
    read: Read,
    running: Mutex<Running>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Plotted {
    /// A path whose numbers, read by `read`, go to `signal`, which already holds samples
    /// up to `since`, if any.
    pub(crate) fn new(
        text: String,
        topic: Arc<str>,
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
        }
    }

    /// Reads this path's number from each of `jobs` (all of its topic) and appends them,
    /// in time order, to its signal.
    pub(crate) fn take(&self, jobs: &[&Job], engine: &Engine) {
        let mut read: Vec<(i64, f64)> = Vec::with_capacity(jobs.len());
        let mut running = lock(&self.running);
        for job in jobs {
            match self.read.number(&job.data) {
                Ok(Some(value)) => {
                    read.push((i64::try_from(job.log_time).unwrap_or(i64::MAX), value));
                }
                Ok(None) => {}
                Err(why) => {
                    running.failures += 1;
                    running.last_failure = Some(why);
                }
            }
        }
        read.sort_by_key(|(t, _)| *t);
        let mut times = Vec::with_capacity(read.len());
        let mut values = Vec::with_capacity(read.len());
        for (t, value) in read {
            if running.last_t.is_some_and(|last| t < last) {
                running.late += 1;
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
        drop(running);
        if !times.is_empty()
            && let Err(error) = engine.append(self.signal, &times, &values)
        {
            tracing::warn!(path = %self.text, %error, "the engine refused a plotted path's samples");
        }
    }

    /// What went wrong with this path's messages, for Problems.
    pub(crate) fn problems(&self) -> Vec<Problem> {
        let running = lock(&self.running);
        let mut out = Vec::new();
        if running.failures > 0 {
            out.push(Problem {
                level: Level::Error,
                kind: Kind::Decoding,
                topic: Some(self.topic.to_string()),
                message: format!(
                    "`{}` could not be read from {} {}: {}",
                    self.text,
                    running.failures,
                    if running.failures == 1 {
                        "message"
                    } else {
                        "messages"
                    },
                    running.last_failure.as_deref().unwrap_or("no reason given"),
                ),
                count: Some(running.failures),
                from_ns: None,
                until_ns: None,
            });
        }
        if running.late > 0 {
            out.push(Problem {
                level: Level::Warning,
                kind: Kind::Late,
                topic: Some(self.topic.to_string()),
                message: format!(
                    "{} {} on `{}` arrived after a later one, so `{}` leaves them out",
                    running.late,
                    if running.late == 1 {
                        "message"
                    } else {
                        "messages"
                    },
                    self.topic,
                    self.text,
                ),
                count: Some(running.late),
                from_ns: None,
                until_ns: None,
            });
        }
        out
    }
}

/// What is plotted, by topic.
type ByTopic = HashMap<Arc<str>, Vec<Arc<Plotted>>>;

#[derive(Debug, Default)]
struct Queue {
    jobs: Vec<Job>,
    stop: bool,
}

struct Shared {
    engine: Arc<Engine>,
    queue: Mutex<Queue>,
    wake: Condvar,
    plotted: Mutex<Arc<ByTopic>>,
}

/// The thread that reads plotted paths into the engine. It ends when this is dropped.
pub(crate) struct Plotter {
    shared: Arc<Shared>,
}

impl Plotter {
    /// Starts the thread, appending to `engine`.
    pub(crate) fn start(engine: Arc<Engine>) -> std::io::Result<Self> {
        let shared = Arc::new(Shared {
            engine,
            queue: Mutex::new(Queue::default()),
            wake: Condvar::new(),
            plotted: Mutex::new(Arc::new(HashMap::new())),
        });
        let working = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("disrupt-live-plots".into())
            .spawn(move || work(&working))?;
        Ok(Self { shared })
    }

    /// Replaces what is plotted.
    pub(crate) fn set(&self, plotted: Vec<Arc<Plotted>>) {
        let mut by_topic: ByTopic = HashMap::new();
        for path in plotted {
            by_topic
                .entry(Arc::clone(&path.topic))
                .or_default()
                .push(path);
        }
        *lock(&self.shared.plotted) = Arc::new(by_topic);
    }

    /// Hands over one message of a plotted topic.
    pub(crate) fn push(&self, job: Job) {
        lock(&self.shared.queue).jobs.push(job);
        self.shared.wake.notify_one();
    }
}

impl Drop for Plotter {
    fn drop(&mut self) {
        lock(&self.shared.queue).stop = true;
        self.shared.wake.notify_one();
    }
}

fn work(shared: &Shared) {
    loop {
        let jobs = {
            let mut queue = lock(&shared.queue);
            while queue.jobs.is_empty() && !queue.stop {
                queue = shared
                    .wake
                    .wait(queue)
                    .unwrap_or_else(PoisonError::into_inner);
            }
            if queue.stop {
                return;
            }
            std::mem::take(&mut queue.jobs)
        };
        let plotted = Arc::clone(&lock(&shared.plotted));
        let mut by_topic: HashMap<&str, Vec<&Job>> = HashMap::new();
        for job in &jobs {
            by_topic.entry(&job.topic).or_default().push(job);
        }
        for (topic, jobs) in by_topic {
            for path in plotted.get(topic).into_iter().flatten() {
                path.take(&jobs, &shared.engine);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use disrupt_decode::Decoder;
    use disrupt_engine::{Query, Window};

    use super::*;
    use crate::path::{TopicRef, plan};

    fn plotted(engine: &Engine, text: &str) -> Plotted {
        let decoder =
            Decoder::new("ros1", "pkg/V", "ros1msg", b"float64 x\nfloat64 y\n").expect("reads");
        let topics = [TopicRef {
            name: "/v",
            schema: "pkg/V",
            encoding: "ros1",
            decoder: Ok(&decoder),
        }];
        let plan = plan(text, &topics).expect("plans");
        let signal = engine.signal("ws://test", text, "", 1000);
        Plotted::new(
            text.into(),
            Arc::from("/v"),
            signal,
            plan.read,
            plan.series,
            None,
        )
    }

    fn job(log_time: u64, x: f64) -> Job {
        let mut data = x.to_le_bytes().to_vec();
        data.extend_from_slice(&0f64.to_le_bytes());
        Job {
            topic: Arc::from("/v"),
            log_time,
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
        let path = plotted(&engine, "/v.x");
        let jobs = [job(30, 3.0), job(10, 1.0), job(20, 2.0)];

        path.take(&jobs.iter().collect::<Vec<_>>(), &engine);

        assert_eq!(samples(&engine, path.signal), [1.0, 2.0, 3.0]);
        assert!(path.problems().is_empty());
    }

    #[test]
    fn take_should_leave_out_and_count_a_message_older_than_one_appended() {
        let engine = Engine::new(100);
        let path = plotted(&engine, "/v.x");
        path.take(&[&job(20, 2.0)], &engine);

        path.take(&[&job(10, 1.0), &job(30, 3.0)], &engine);

        assert_eq!(samples(&engine, path.signal), [2.0, 3.0]);
        let problems = path.problems();
        assert_eq!(problems.len(), 1);
        assert_eq!((problems[0].kind, problems[0].count), (Kind::Late, Some(1)));
    }

    #[test]
    fn take_should_count_messages_that_cannot_be_read_with_the_reason() {
        let engine = Engine::new(100);
        let path = plotted(&engine, "/v.y");
        let short = Job {
            topic: Arc::from("/v"),
            log_time: 5,
            data: Bytes::from_static(&[1, 2, 3]),
        };

        path.take(&[&short, &job(10, 1.0)], &engine);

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
        let path = plotted(&engine, "/v.x.@delta");

        path.take(&[&job(10, 1.0), &job(20, 4.0)], &engine);
        path.take(&[&job(30, 10.0)], &engine);

        assert_eq!(samples(&engine, path.signal), [3.0, 6.0]);
    }

    #[test]
    fn plotter_should_read_pushed_messages_into_the_engine_off_the_callers_thread() {
        let engine = Arc::new(Engine::new(100));
        let plotter = Plotter::start(Arc::clone(&engine)).expect("starts");
        let path = Arc::new(plotted(&engine, "/v.x"));
        plotter.set(vec![Arc::clone(&path)]);

        plotter.push(job(10, 7.0));
        plotter.push(Job {
            topic: Arc::from("/other"),
            ..job(11, 8.0)
        });

        let deadline = Instant::now() + Duration::from_secs(5);
        while engine.appended(path.signal).unwrap_or(0) == 0 {
            assert!(Instant::now() < deadline, "nothing was appended");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(samples(&engine, path.signal), [7.0]);
    }
}
