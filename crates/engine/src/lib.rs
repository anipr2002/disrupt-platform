//! The signal engine: holds samples in memory and answers viewport queries.
//!
//! The one idea this crate exists to enforce: **a query never returns more data than
//! the screen can show.** Callers ask for a time window and a width in buckets
//! (normally pixels) and get back at most one pair of numbers per bucket, however many
//! samples the window really contains. Ingest rate and history length therefore never
//! reach the UI.
//!
//! Where buckets hold several samples each, the pair is the bucket's min and max.
//! Where the window holds fewer samples than buckets, the pairs are the samples
//! themselves. See [`SeriesData`].
//!
//! A camera's point cloud is not a time series, so it has a module of its own, [`cloud`],
//! held to the same rule: a view is given no more points than it has pixels, thinned
//! on a voxel grid, and clouds are kept by time within a set amount of memory. A
//! vision service's 3D segments, objects each with their own small cloud, are kept and
//! thinned the same way in [`segments`].
//!
//! The crate does no I/O and knows nothing about async runtimes, sockets or Tauri, so
//! it can be tested and benchmarked on its own and reused by any front end.
//!
//! ```
//! use disrupt_engine::{Engine, Query, Window};
//!
//! let engine = Engine::new(1_000);
//! let id = engine.register("motor/current", "A");
//! engine.append(id, &[0, 10, 20, 30], &[1.0, 5.0, -2.0, 3.0])?;
//!
//! let frame = engine.query(&Query {
//!     signals: vec![id],
//!     window: Window::Range { t0_ns: 0, t1_ns: 40 },
//!     buckets: 2,
//! })?;
//!
//! // Two buckets of 20 ns each: [1.0, 5.0] then [-2.0, 3.0].
//! assert_eq!(frame.series[0].data.buckets(), Some(&[1.0, 5.0, -2.0, 3.0][..]));
//! # Ok::<(), disrupt_engine::EngineError>(())
//! ```

pub mod cloud;
mod path;
pub mod pcd;
mod profile;
mod ring;
pub mod robot;
pub mod segments;
pub mod step;
pub mod synthetic;
pub mod wire;

use std::sync::{Mutex, MutexGuard, PoisonError, RwLock};

use rayon::prelude::*;

pub use path::{MAX_PATH_POINTS, MAX_PATH_SIGNALS, PathPoint};
pub use profile::CallNode;
use profile::Stacks;
use ring::Ring;

/// Upper bound on buckets per query. No display is wider than this in pixels.
pub const MAX_BUCKETS: u32 = 16_384;

/// Upper bound on signals per query, so one request cannot ask for unbounded work.
pub const MAX_SIGNALS_PER_QUERY: usize = 4_096;

/// Identifies a registered signal. Ids are dense, starting at zero, in registration order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SignalId(pub u32);

/// Descriptive data about a signal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignalMeta {
    /// The id to use in [`Engine::append`] and [`Query::signals`].
    pub id: SignalId,
    /// Human-readable name, conventionally slash-separated (`arm/joint0/position`).
    pub name: String,
    /// Unit of measurement, or empty if unknown.
    pub unit: String,
    /// Where the samples come from: the machine they were read from, or empty for
    /// signals made up inside this app. Two machines may each have an `arm`, so a
    /// signal is named by its source and its name together.
    pub source: String,
}

/// The time span a query covers. Timestamps are nanoseconds since the Unix epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Window {
    /// The half-open range `[t0_ns, t1_ns)`.
    Range {
        /// Inclusive start.
        t0_ns: i64,
        /// Exclusive end.
        t1_ns: i64,
    },
    /// The most recent `span_ns`, ending at the newest sample among the queried signals.
    Latest {
        /// Length of the window.
        span_ns: i64,
    },
}

/// A request for reduced data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    /// Signals to return, in the order they should appear in the [`Frame`].
    pub signals: Vec<SignalId>,
    /// Time span to cover.
    pub window: Window,
    /// Number of equal-width buckets to split the window into, normally the plot width
    /// in pixels. Must be between 1 and [`MAX_BUCKETS`].
    pub buckets: u32,
}

/// The pair written into a bucket to say the signal was interrupted there.
///
/// A source reports "nothing was measured" by appending a `NaN` sample. Where such a
/// sample lies between two buckets that hold values, with at least one empty bucket
/// between them, the first of those empty buckets holds this pair instead of `NaN`s, and
/// a line must not be drawn across it. Other empty buckets only mean that no sample
/// happened to land there, and may be drawn across.
///
/// Real data cannot produce this pair: a minimum is never above its maximum.
pub const GAP: [f32; 2] = [f32::INFINITY, f32::NEG_INFINITY];

/// One signal's data for a window, in whichever form suits how dense it is.
#[derive(Debug, Clone, PartialEq)]
pub enum SeriesData {
    /// Used when the window holds more samples than there are buckets.
    ///
    /// `2 * buckets` values laid out as `[min0, max0, min1, max1, ...]`. A bucket with
    /// no samples holds `NaN` for both, or [`GAP`] where the signal was interrupted.
    Buckets(Vec<f32>),
    /// Used when the window holds fewer samples than there are buckets: the samples
    /// themselves, in time order, as `[x0, value0, x1, value1, ...]`.
    ///
    /// `x` is the sample's position in the window, 0 at its start and 1 at its end.
    /// The stored sample just before the window and the one just after it are included
    /// when they exist, with `x` below 0 or above 1, so a line can reach the edges.
    /// A `NaN` value marks an interruption. There are never more pairs than buckets.
    Points(Vec<f32>),
}

impl SeriesData {
    /// The min/max pairs, if this is the bucket form.
    pub fn buckets(&self) -> Option<&[f32]> {
        match self {
            Self::Buckets(pairs) => Some(pairs),
            Self::Points(_) => None,
        }
    }

    /// The `[x, value]` pairs, if this is the point form.
    pub fn points(&self) -> Option<&[f32]> {
        match self {
            Self::Points(pairs) => Some(pairs),
            Self::Buckets(_) => None,
        }
    }
}

/// Reduced data for one signal.
#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    /// Which signal this is.
    pub id: SignalId,
    /// Its data for the window.
    pub data: SeriesData,
}

/// The times of the oldest and newest samples still stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeExtent {
    /// Timestamp of the oldest sample still stored.
    pub oldest_ns: i64,
    /// Timestamp of the newest sample.
    pub newest_ns: i64,
}

/// The answer to a [`Query`].
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    /// Inclusive start of the window actually used.
    pub t0_ns: i64,
    /// Exclusive end of the window actually used.
    pub t1_ns: i64,
    /// How far the stored data reaches, across the queried signals, or `None` when
    /// none of them holds a sample. It says where a view can usefully be moved to,
    /// and it comes with every frame so a renderer never has to ask separately.
    pub extent: Option<TimeExtent>,
    /// Number of buckets the window was divided into.
    pub buckets: u32,
    /// One entry per requested signal, in request order.
    pub series: Vec<Series>,
}

/// One stored sample, exactly as it was appended.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    /// When it was taken, nanoseconds since the Unix epoch.
    pub t_ns: i64,
    /// Its value. `NaN` marks a gap: nothing was measured.
    pub value: f64,
}

/// The samples of one signal between two times, taken together.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Summary {
    /// How many samples hold a number. Gaps are not counted.
    pub count: u64,
    /// The smallest of them.
    pub min: f64,
    /// The largest of them.
    pub max: f64,
    /// Their arithmetic mean.
    pub mean: f64,
}

/// What one signal did over `[t0_ns, t1_ns]`, from its stored samples at full
/// precision. The answer to [`Engine::read`].
///
/// Frames carry values as `f32` reduced to pixels, which is right for drawing but not
/// for reading a number off a plot. This is for reading.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    /// Which signal this is.
    pub id: SignalId,
    /// The newest sample taken at or before `t0_ns`: the signal's value at that time.
    /// `None` when no stored sample is that old.
    pub at_start: Option<Sample>,
    /// The newest sample taken at or before `t1_ns`.
    pub at_end: Option<Sample>,
    /// The samples taken from `t0_ns` to `t1_ns`, both included, or `None` when none
    /// of them holds a number.
    pub summary: Option<Summary>,
}

/// Why an engine call was rejected.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum EngineError {
    /// The signal id was never registered.
    #[error("unknown signal {0:?}")]
    UnknownSignal(SignalId),
    /// `append` was given a different number of timestamps and values.
    #[error("{timestamps} timestamps but {values} values")]
    LengthMismatch {
        /// Number of timestamps supplied.
        timestamps: usize,
        /// Number of values supplied.
        values: usize,
    },
    /// Samples must arrive in non-decreasing time order per signal.
    #[error("sample at {got_ns} ns is older than the newest stored sample at {newest_ns} ns")]
    OutOfOrder {
        /// Timestamp of the offending sample.
        got_ns: i64,
        /// Newest timestamp already stored (or earlier in the same batch).
        newest_ns: i64,
    },
    /// The query itself is malformed.
    #[error("invalid query: {0}")]
    InvalidQuery(&'static str),
}

struct Stored {
    meta: SignalMeta,
    ring: Mutex<Ring>,
}

/// Thread-safe store of recent samples for many signals.
///
/// Each signal keeps its newest `capacity` samples; older ones are overwritten.
/// Appending to one signal never blocks appends or queries on another.
pub struct Engine {
    capacity: usize,
    series: RwLock<Vec<Stored>>,
    stacks: Mutex<Stacks>,
}

/// Call-stack samples kept, across every program: ten minutes of three programs
/// sampled a hundred times a second, with room to spare.
const STACK_SAMPLES: usize = 1_000_000;

/// Adds a signal to `series` and returns its id.
fn push(
    series: &mut Vec<Stored>,
    source: &str,
    name: &str,
    unit: &str,
    capacity: usize,
) -> SignalId {
    // Ids are u32 on the wire. Reaching four billion signals is not a real case, so
    // saturate rather than make every caller handle an error that cannot happen.
    let id = SignalId(u32::try_from(series.len()).unwrap_or(u32::MAX));
    series.push(Stored {
        meta: SignalMeta {
            id,
            name: name.to_owned(),
            unit: unit.to_owned(),
            source: source.to_owned(),
        },
        ring: Mutex::new(Ring::new(capacity.max(1))),
    });
    id
}

impl Engine {
    /// Creates an engine that keeps up to `capacity_per_signal` samples per signal.
    /// A capacity of zero is treated as one.
    pub fn new(capacity_per_signal: usize) -> Self {
        Self {
            capacity: capacity_per_signal.max(1),
            series: RwLock::new(Vec::new()),
            stacks: Mutex::new(Stacks::new(STACK_SAMPLES)),
        }
    }

    /// Adds a signal that keeps the engine's usual number of samples, and returns its id.
    pub fn register(&self, name: &str, unit: &str) -> SignalId {
        self.register_with_capacity(name, unit, self.capacity)
    }

    /// Adds a signal that keeps its newest `capacity` samples, and returns its id.
    ///
    /// For signals sampled at different rates: a 1 Hz signal needs a thousandth of the
    /// room of a 1 kHz one to cover the same stretch of time. A capacity of zero is
    /// treated as one.
    pub fn register_with_capacity(&self, name: &str, unit: &str, capacity: usize) -> SignalId {
        let mut series = self.series.write().unwrap_or_else(PoisonError::into_inner);
        push(&mut series, "", name, unit, capacity)
    }

    /// The id of the signal `name` from `source`, which is added first, keeping its
    /// newest `capacity` samples, if there is none yet.
    ///
    /// For signals read from a machine: after a reconnection the same names carry on
    /// the same history instead of starting new signals. An existing signal keeps the
    /// unit and capacity it was added with.
    pub fn signal(&self, source: &str, name: &str, unit: &str, capacity: usize) -> SignalId {
        let mut series = self.series.write().unwrap_or_else(PoisonError::into_inner);
        series
            .iter()
            .find(|s| s.meta.source == source && s.meta.name == name)
            .map(|s| s.meta.id)
            .unwrap_or_else(|| push(&mut series, source, name, unit, capacity))
    }

    /// Stores one sample from a profiler: at `t_ns` a program was running `stack`,
    /// outermost call first, conventionally starting with the program's name.
    /// Samples must arrive in time order.
    pub fn append_stack(&self, t_ns: i64, stack: &[&str]) -> Result<(), EngineError> {
        self.stacks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .append(t_ns, stack)
    }

    /// Where the time went from `t0_ns` up to `t1_ns`: every stack sample taken then,
    /// summed into one call tree under a root called `all`.
    pub fn profile(&self, t0_ns: i64, t1_ns: i64) -> CallNode {
        self.stacks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .tree(t0_ns, t1_ns)
    }

    /// Lists every registered signal in id order.
    pub fn catalog(&self) -> Vec<SignalMeta> {
        let series = self.series.read().unwrap_or_else(PoisonError::into_inner);
        series.iter().map(|s| s.meta.clone()).collect()
    }

    /// Appends samples to one signal.
    ///
    /// Timestamps must be non-decreasing, both within the batch and relative to what is
    /// already stored. On error nothing from the batch is stored.
    pub fn append(
        &self,
        id: SignalId,
        timestamps_ns: &[i64],
        values: &[f64],
    ) -> Result<(), EngineError> {
        if timestamps_ns.len() != values.len() {
            return Err(EngineError::LengthMismatch {
                timestamps: timestamps_ns.len(),
                values: values.len(),
            });
        }
        let series = self.series.read().unwrap_or_else(PoisonError::into_inner);
        let entry = series
            .get(id.0 as usize)
            .ok_or(EngineError::UnknownSignal(id))?;
        lock(&entry.ring).append(timestamps_ns, values)
    }

    /// When the newest sample of signal `id` was taken, or `None` when it has none or
    /// there is no such signal.
    pub fn latest_of(&self, id: SignalId) -> Option<i64> {
        let series = self.series.read().unwrap_or_else(PoisonError::into_inner);
        series
            .get(id.0 as usize)
            .and_then(|s| lock(&s.ring).newest())
    }

    /// Timestamp of the newest sample across all signals, or `None` if there is no data.
    pub fn latest_ns(&self) -> Option<i64> {
        let series = self.series.read().unwrap_or_else(PoisonError::into_inner);
        series.iter().filter_map(|s| lock(&s.ring).newest()).max()
    }

    /// Returns at most one pair of numbers per bucket for each requested signal: its
    /// min and max per bucket, or its samples where there are fewer of those than
    /// buckets (see [`SeriesData`]).
    ///
    /// Cost grows with the number of buckets and signals, not with the number of samples
    /// in the window: each signal keeps pre-reduced levels of detail (see the `ring`
    /// module). The result is identical to scanning every sample.
    pub fn query(&self, query: &Query) -> Result<Frame, EngineError> {
        if query.buckets == 0 || query.buckets > MAX_BUCKETS {
            return Err(EngineError::InvalidQuery(
                "buckets must be between 1 and 16384",
            ));
        }
        if query.signals.len() > MAX_SIGNALS_PER_QUERY {
            return Err(EngineError::InvalidQuery("too many signals in one query"));
        }

        let series = self.series.read().unwrap_or_else(PoisonError::into_inner);
        let entries = query
            .signals
            .iter()
            .map(|&id| {
                series
                    .get(id.0 as usize)
                    .ok_or(EngineError::UnknownSignal(id))
            })
            .collect::<Result<Vec<_>, _>>()?;

        let (t0_ns, t1_ns) = match query.window {
            Window::Range { t0_ns, t1_ns } => (t0_ns, t1_ns),
            Window::Latest { span_ns } => {
                // Asked for no signals, as a renderer with nothing plotted is, the
                // window still has to end somewhere that means something: at the
                // newest sample of any signal, not at the start of time.
                let newest = if entries.is_empty() {
                    series.iter().filter_map(|s| lock(&s.ring).newest()).max()
                } else {
                    entries.iter().filter_map(|s| lock(&s.ring).newest()).max()
                }
                .unwrap_or(0);
                // The window is half-open, so end one past the newest sample to include it.
                let t1_ns = newest.saturating_add(1);
                (t1_ns.saturating_sub(span_ns), t1_ns)
            }
        };
        if t1_ns <= t0_ns {
            return Err(EngineError::InvalidQuery(
                "window must have a positive length",
            ));
        }

        // Each signal has its own lock and its own data, so they are reduced side by
        // side on the shared thread pool. The results come back in request order.
        let answers: Vec<(Series, Option<TimeExtent>)> = entries
            .par_iter()
            .map(|entry| {
                // One lock for both, so the extent describes the same moment as the data.
                let ring = lock(&entry.ring);
                let stored = match (ring.oldest(), ring.newest()) {
                    (Some(oldest_ns), Some(newest_ns)) => Some(TimeExtent {
                        oldest_ns,
                        newest_ns,
                    }),
                    _ => None,
                };
                let series = Series {
                    id: entry.meta.id,
                    data: ring.reduce(t0_ns, t1_ns, query.buckets as usize),
                };
                (series, stored)
            })
            .collect();

        let extent = answers
            .iter()
            .filter_map(|(_, stored)| *stored)
            .reduce(|a, b| TimeExtent {
                oldest_ns: a.oldest_ns.min(b.oldest_ns),
                newest_ns: a.newest_ns.max(b.newest_ns),
            });
        let series = answers.into_iter().map(|(series, _)| series).collect();

        Ok(Frame {
            t0_ns,
            t1_ns,
            extent,
            buckets: query.buckets,
            series,
        })
    }

    /// Reads each signal's value at `t0_ns` and at `t1_ns`, and summarises its samples
    /// in between, both ends included, at full precision. See [`Reading`].
    ///
    /// Finding the two ends costs a search. The summary visits every sample in
    /// between, so a reading across all of a signal's history costs a scan of it:
    /// about a millisecond per 600,000 samples.
    pub fn read(
        &self,
        signals: &[SignalId],
        t0_ns: i64,
        t1_ns: i64,
    ) -> Result<Vec<Reading>, EngineError> {
        if t1_ns < t0_ns {
            return Err(EngineError::InvalidQuery(
                "a reading must not end before it starts",
            ));
        }
        if signals.len() > MAX_SIGNALS_PER_QUERY {
            return Err(EngineError::InvalidQuery("too many signals in one query"));
        }
        let series = self.series.read().unwrap_or_else(PoisonError::into_inner);
        // Side by side, like a query: a long reading scans every sample of every signal.
        signals
            .par_iter()
            .map(|&id| {
                let entry = series
                    .get(id.0 as usize)
                    .ok_or(EngineError::UnknownSignal(id))?;
                let (at_start, at_end, summary) = lock(&entry.ring).read(t0_ns, t1_ns);
                Ok(Reading {
                    id,
                    at_start,
                    at_end,
                    summary,
                })
            })
            .collect()
    }
}

/// Samples of one signal in the order they were appended, for a reader that wants each
/// one exactly once, such as a recorder writing them to a file. See
/// [`Engine::samples_after`].
#[derive(Debug, Clone, PartialEq)]
pub struct Drained {
    /// The samples, oldest first.
    pub samples: Vec<Sample>,
    /// Where to carry on from next time.
    pub next: u64,
    /// How many samples were overwritten before they were asked for: the reader fell
    /// further behind than the signal keeps.
    pub missed: u64,
}

impl Engine {
    /// Up to `limit` samples of signal `id`, starting with the one appended as number
    /// `from` (counting from zero since the signal was added). Start at zero, then pass
    /// [`Drained::next`] back each time to receive every sample once, in order.
    ///
    /// Costs a copy of the samples returned and nothing on append, so a slow reader
    /// never slows the signal's source. A reader slower than the signal keeps loses
    /// the oldest, and is told how many in [`Drained::missed`].
    pub fn samples_after(
        &self,
        id: SignalId,
        from: u64,
        limit: usize,
    ) -> Result<Drained, EngineError> {
        let series = self.series.read().unwrap_or_else(PoisonError::into_inner);
        let entry = series
            .get(id.0 as usize)
            .ok_or(EngineError::UnknownSignal(id))?;
        let (samples, next, missed) = lock(&entry.ring).after(from, limit);
        Ok(Drained {
            samples,
            next,
            missed,
        })
    }

    /// Makes signal `id` keep at least its newest `capacity` samples from now on,
    /// keeping what it stores. A signal first read slowly and then many times faster,
    /// as one is when a sampler on the machine takes over, would otherwise hold a
    /// fraction of the history the rest do. Readers of [`Engine::samples_after`] carry
    /// on where they were. Never shrinks a signal.
    pub fn reserve(&self, id: SignalId, capacity: usize) -> Result<(), EngineError> {
        let series = self.series.read().unwrap_or_else(PoisonError::into_inner);
        let entry = series
            .get(id.0 as usize)
            .ok_or(EngineError::UnknownSignal(id))?;
        let mut ring = lock(&entry.ring);
        if ring.capacity_samples() < capacity {
            *ring = ring.grown(capacity);
        }
        Ok(())
    }

    /// Forgets every sample signal `id` stores, keeping the signal, its capacity and its
    /// count of samples appended, so it can be given samples from any time again: a
    /// signal fed only as a recording plays, played again from earlier.
    pub fn clear(&self, id: SignalId) -> Result<(), EngineError> {
        let series = self.series.read().unwrap_or_else(PoisonError::into_inner);
        let entry = series
            .get(id.0 as usize)
            .ok_or(EngineError::UnknownSignal(id))?;
        let mut ring = lock(&entry.ring);
        *ring = ring.cleared();
        Ok(())
    }

    /// Up to `limit` stored samples of signal `id` taken from `t0_ns` to `t1_ns`, both
    /// included, the oldest first, exactly as appended.
    pub fn samples_between(
        &self,
        id: SignalId,
        t0_ns: i64,
        t1_ns: i64,
        limit: usize,
    ) -> Result<Vec<Sample>, EngineError> {
        let series = self.series.read().unwrap_or_else(PoisonError::into_inner);
        let entry = series
            .get(id.0 as usize)
            .ok_or(EngineError::UnknownSignal(id))?;
        Ok(lock(&entry.ring).between(t0_ns, t1_ns, limit))
    }

    /// How many samples signal `id` has been given since it was added: the number to
    /// pass to [`Engine::samples_after`] to receive only samples appended from now on.
    pub fn appended(&self, id: SignalId) -> Result<u64, EngineError> {
        let series = self.series.read().unwrap_or_else(PoisonError::into_inner);
        let entry = series
            .get(id.0 as usize)
            .ok_or(EngineError::UnknownSignal(id))?;
        Ok(lock(&entry.ring).appended())
    }
}

/// Locks a ring, recovering the data if another thread panicked while holding it.
/// A ring is always left structurally valid, so the contents remain usable.
fn lock(ring: &Mutex<Ring>) -> MutexGuard<'_, Ring> {
    ring.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine_with(samples: &[(i64, f64)]) -> (Engine, SignalId) {
        let engine = Engine::new(1_024);
        let id = engine.register("test", "");
        let (ts, vals): (Vec<i64>, Vec<f64>) = samples.iter().copied().unzip();
        engine.append(id, &ts, &vals).expect("samples are ordered");
        (engine, id)
    }

    /// The min/max pairs of the only series in `frame`.
    fn buckets(frame: &Frame) -> &[f32] {
        frame.series[0]
            .data
            .buckets()
            .expect("the window holds more samples than buckets")
    }

    /// The `[x, value]` pairs of the only series in `frame`.
    fn points(frame: &Frame) -> &[f32] {
        frame.series[0]
            .data
            .points()
            .expect("the window holds fewer samples than buckets")
    }

    fn range(id: SignalId, t0_ns: i64, t1_ns: i64, buckets: u32) -> Query {
        Query {
            signals: vec![id],
            window: Window::Range { t0_ns, t1_ns },
            buckets,
        }
    }

    /// Reads one signal over `[t0_ns, t1_ns]`.
    fn read_one(engine: &Engine, id: SignalId, t0_ns: i64, t1_ns: i64) -> Reading {
        engine
            .read(&[id], t0_ns, t1_ns)
            .expect("read is valid")
            .remove(0)
    }

    fn times(drained: &Drained) -> Vec<i64> {
        drained.samples.iter().map(|s| s.t_ns).collect()
    }

    #[test]
    fn samples_after_should_give_every_sample_from_the_start_in_order() {
        let (engine, id) = engine_with(&[(0, 1.0), (10, 2.0), (10, 3.0)]);

        let drained = engine.samples_after(id, 0, 100).expect("known signal");

        assert_eq!(
            drained.samples,
            vec![
                Sample {
                    t_ns: 0,
                    value: 1.0
                },
                Sample {
                    t_ns: 10,
                    value: 2.0
                },
                Sample {
                    t_ns: 10,
                    value: 3.0
                },
            ]
        );
    }

    #[test]
    fn samples_after_should_carry_on_where_the_last_call_ended() {
        let (engine, id) = engine_with(&[(0, 1.0), (10, 2.0)]);
        let first = engine.samples_after(id, 0, 100).expect("known signal");
        engine.append(id, &[20], &[3.0]).expect("in order");

        let second = engine
            .samples_after(id, first.next, 100)
            .expect("known signal");

        assert_eq!(times(&second), vec![20]);
    }

    #[test]
    fn samples_after_should_give_no_more_than_the_limit() {
        let (engine, id) = engine_with(&[(0, 1.0), (10, 2.0), (20, 3.0)]);

        let drained = engine.samples_after(id, 0, 2).expect("known signal");

        assert_eq!((times(&drained), drained.next), (vec![0, 10], 2));
    }

    #[test]
    fn samples_after_should_count_samples_overwritten_before_they_were_asked_for() {
        let engine = Engine::new(2);
        let id = engine.register("test", "");
        engine
            .append(id, &[0, 10, 20, 30, 40], &[0.0; 5])
            .expect("in order");

        let drained = engine.samples_after(id, 1, 100).expect("known signal");

        assert_eq!((times(&drained), drained.missed), (vec![30, 40], 2));
    }

    #[test]
    fn samples_after_should_give_nothing_once_caught_up() {
        let (engine, id) = engine_with(&[(0, 1.0)]);

        let drained = engine.samples_after(id, 1, 100).expect("known signal");

        assert_eq!((drained.samples.len(), drained.next), (0, 1));
    }

    #[test]
    fn samples_between_should_include_both_ends() {
        let (engine, id) = engine_with(&[(0, 1.0), (10, 2.0), (20, 3.0), (30, 4.0)]);

        let samples = engine
            .samples_between(id, 10, 20, 100)
            .expect("known signal");

        assert_eq!(
            samples.iter().map(|s| s.t_ns).collect::<Vec<_>>(),
            vec![10, 20]
        );
    }

    #[test]
    fn samples_between_should_give_no_more_than_the_limit_from_the_start() {
        let (engine, id) = engine_with(&[(0, 1.0), (10, 2.0), (20, 3.0)]);

        let samples = engine.samples_between(id, 0, 30, 2).expect("known signal");

        assert_eq!(
            samples.iter().map(|s| s.t_ns).collect::<Vec<_>>(),
            vec![0, 10]
        );
    }

    #[test]
    fn appended_should_count_every_sample_including_overwritten_ones() {
        let engine = Engine::new(2);
        let id = engine.register("test", "");
        engine
            .append(id, &[0, 10, 20], &[0.0; 3])
            .expect("in order");

        assert_eq!(engine.appended(id), Ok(3));
    }

    #[test]
    fn samples_after_should_give_only_new_samples_when_started_from_appended() {
        let (engine, id) = engine_with(&[(0, 1.0)]);
        let now = engine.appended(id).expect("known signal");
        engine.append(id, &[10], &[2.0]).expect("in order");

        let drained = engine.samples_after(id, now, 100).expect("known signal");

        assert_eq!(times(&drained), vec![10]);
    }

    #[test]
    fn reserve_should_keep_the_samples_stored_and_keep_more_after() {
        let engine = Engine::new(4);
        let id = engine.register("test", "");
        engine
            .append(id, &[0, 10, 20, 30, 40, 50], &[0.0; 6])
            .expect("in order");

        engine.reserve(id, 8).expect("known signal");
        engine
            .append(id, &[60, 70, 80, 90], &[0.0; 4])
            .expect("in order");

        let all = engine.samples_after(id, 0, 100).expect("known signal");
        assert_eq!(times(&all), vec![20, 30, 40, 50, 60, 70, 80, 90]);
    }

    #[test]
    fn reserve_should_carry_on_the_count_of_samples_appended() {
        let engine = Engine::new(4);
        let id = engine.register("test", "");
        engine
            .append(id, &[0, 10, 20, 30, 40, 50], &[0.0; 6])
            .expect("in order");
        let before = engine.appended(id).expect("known signal");

        engine.reserve(id, 8).expect("known signal");
        engine.append(id, &[60], &[0.0]).expect("in order");

        assert_eq!(engine.appended(id), Ok(before + 1));
        let next = engine.samples_after(id, before, 100).expect("known signal");
        assert_eq!((times(&next), next.next, next.missed), (vec![60], 7, 0));
    }

    #[test]
    fn reserve_should_give_the_same_picture_of_what_was_stored() {
        let engine = Engine::new(64);
        let id = engine.register("test", "");
        let ts: Vec<i64> = (0..64).map(|i| i * 10).collect();
        let vals: Vec<f64> = (0..64).map(|i| f64::from(i % 7)).collect();
        engine.append(id, &ts, &vals).expect("in order");
        let before = engine.query(&range(id, 0, 640, 4)).expect("valid");

        engine.reserve(id, 1_000).expect("known signal");

        assert_eq!(engine.query(&range(id, 0, 640, 4)), Ok(before));
    }

    #[test]
    fn latest_of_should_give_the_newest_sample_of_that_signal_only() {
        let engine = Engine::new(8);
        let early = engine.register("early", "");
        let late = engine.register("late", "");
        engine.append(early, &[10], &[0.0]).expect("in order");
        engine.append(late, &[40], &[0.0]).expect("in order");

        assert_eq!(
            (engine.latest_of(early), engine.latest_of(SignalId(9))),
            (Some(10), None)
        );
    }

    #[test]
    fn reserve_should_never_shrink_a_signal() {
        let engine = Engine::new(8);
        let id = engine.register("test", "");
        engine
            .append(id, &[0, 10, 20, 30, 40, 50], &[0.0; 6])
            .expect("in order");

        engine.reserve(id, 2).expect("known signal");

        let all = engine.samples_after(id, 0, 100).expect("known signal");
        assert_eq!(all.samples.len(), 6);
    }

    #[test]
    fn clear_should_forget_the_samples_and_take_earlier_ones_after() {
        let (engine, id) = engine_with(&[(10, 1.0), (20, 2.0)]);

        engine.clear(id).expect("known signal");

        assert_eq!(engine.latest_of(id), None);
        engine
            .append(id, &[5], &[3.0])
            .expect("earlier than before, after clearing");
        assert_eq!(engine.latest_of(id), Some(5));
    }

    #[test]
    fn clear_should_keep_numbering_on_so_a_reader_is_not_given_old_samples_again() {
        let (engine, id) = engine_with(&[(10, 1.0), (20, 2.0)]);
        let first = engine.samples_after(id, 0, 100).expect("known signal");
        engine.clear(id).expect("known signal");
        engine.append(id, &[5], &[3.0]).expect("in order");

        let second = engine
            .samples_after(id, first.next, 100)
            .expect("known signal");

        assert_eq!(times(&second), vec![5]);
    }

    #[test]
    fn samples_after_should_reject_an_unknown_signal() {
        let engine = Engine::new(4);

        assert_eq!(
            engine.samples_after(SignalId(3), 0, 1),
            Err(EngineError::UnknownSignal(SignalId(3)))
        );
    }

    #[test]
    fn read_should_give_the_newest_sample_at_or_before_each_end() {
        let (engine, id) = engine_with(&[(0, 1.0), (10, 2.0), (20, 3.0), (30, 4.0)]);

        let reading = read_one(&engine, id, 15, 30);

        assert_eq!(
            (reading.at_start, reading.at_end),
            (
                Some(Sample {
                    t_ns: 10,
                    value: 2.0
                }),
                Some(Sample {
                    t_ns: 30,
                    value: 4.0
                })
            )
        );
    }

    #[test]
    fn read_should_have_no_start_value_before_the_first_sample() {
        let (engine, id) = engine_with(&[(10, 1.0), (20, 2.0)]);

        let reading = read_one(&engine, id, 5, 20);

        assert_eq!(reading.at_start, None);
    }

    #[test]
    fn read_should_keep_full_precision() {
        // Not representable as an f32, which is what frames carry.
        let value = 1.000_000_123_456_789;
        let (engine, id) = engine_with(&[(1_763_000_000_123_456_789, value)]);

        let reading = read_one(&engine, id, i64::MIN, i64::MAX);

        assert_eq!(
            reading.at_end,
            Some(Sample {
                t_ns: 1_763_000_000_123_456_789,
                value
            })
        );
    }

    #[test]
    fn read_should_summarise_the_samples_inside_both_ends() {
        let (engine, id) =
            engine_with(&[(0, 100.0), (10, 2.0), (20, -4.0), (30, 8.0), (40, 100.0)]);

        let reading = read_one(&engine, id, 10, 30);

        assert_eq!(
            reading.summary,
            Some(Summary {
                count: 3,
                min: -4.0,
                max: 8.0,
                mean: 2.0
            })
        );
    }

    #[test]
    fn read_should_leave_gaps_out_of_the_summary() {
        let (engine, id) = engine_with(&[(0, 1.0), (10, f64::NAN), (20, 3.0)]);

        let reading = read_one(&engine, id, 0, 20);

        assert_eq!(
            reading.summary,
            Some(Summary {
                count: 2,
                min: 1.0,
                max: 3.0,
                mean: 2.0
            })
        );
    }

    #[test]
    fn read_should_report_a_gap_at_an_end_as_not_a_number() {
        let (engine, id) = engine_with(&[(0, 1.0), (10, f64::NAN)]);

        let reading = read_one(&engine, id, 0, 15);

        assert!(reading.at_end.is_some_and(|sample| sample.value.is_nan()));
    }

    #[test]
    fn read_should_have_no_summary_when_nothing_lies_between_the_ends() {
        let (engine, id) = engine_with(&[(0, 1.0), (100, 2.0)]);

        let reading = read_one(&engine, id, 10, 90);

        assert_eq!(reading.summary, None);
    }

    #[test]
    fn read_should_include_a_sample_exactly_at_either_end() {
        let (engine, id) = engine_with(&[(9, 0.0), (10, 1.0), (20, 2.0), (21, 0.0)]);

        let reading = read_one(&engine, id, 10, 20);

        assert_eq!(reading.summary.map(|s| s.count), Some(2));
    }

    #[test]
    fn read_should_only_see_samples_still_stored() {
        let engine = Engine::new(4);
        let id = engine.register("test", "");
        let ts: Vec<i64> = (0..8).map(|i| i * 10).collect();
        let vals: Vec<f64> = (0..8).map(f64::from).collect();
        engine.append(id, &ts, &vals).expect("samples are ordered");

        let reading = read_one(&engine, id, 0, 70);

        assert_eq!(
            (reading.at_start, reading.summary.map(|s| s.count)),
            (None, Some(4))
        );
    }

    #[test]
    fn read_should_answer_each_signal_in_request_order() {
        let engine = Engine::new(16);
        let a = engine.register("a", "");
        let b = engine.register("b", "");
        engine.append(a, &[0], &[1.0]).expect("ordered");
        engine.append(b, &[0], &[2.0]).expect("ordered");

        let readings = engine.read(&[b, a], 0, 0).expect("read is valid");

        assert_eq!(readings.iter().map(|r| r.id).collect::<Vec<_>>(), [b, a]);
    }

    #[test]
    fn read_should_match_a_scan_of_every_stored_sample() {
        // A small ring that has wrapped several times, with uneven spacing, repeated
        // timestamps and the odd gap, read over many windows.
        let capacity = 300;
        let engine = Engine::new(capacity);
        let id = engine.register("test", "");
        let mut state: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let mut all: Vec<(i64, f64)> = Vec::new();
        let mut t = 0i64;
        for _ in 0..1_000 {
            t += (next() % 4) as i64;
            let value = if next() % 25 == 0 {
                f64::NAN
            } else {
                (next() % 2_000) as f64 / 7.0 - 100.0
            };
            all.push((t, value));
        }
        let (ts, vals): (Vec<i64>, Vec<f64>) = all.iter().copied().unzip();
        engine.append(id, &ts, &vals).expect("samples are ordered");
        let stored = &all[all.len() - capacity..];

        for _ in 0..500 {
            let a = (next() % (t as u64 + 20)) as i64 - 10;
            let b = (next() % (t as u64 + 20)) as i64 - 10;
            let (t0, t1) = (a.min(b), a.max(b));
            let newest_at = |at: i64| {
                stored
                    .iter()
                    .rev()
                    .find(|(ts, _)| *ts <= at)
                    .map(|&(t_ns, value)| Sample { t_ns, value })
            };
            let inside: Vec<f64> = stored
                .iter()
                .filter(|(ts, v)| (t0..=t1).contains(ts) && !v.is_nan())
                .map(|&(_, v)| v)
                .collect();

            let reading = read_one(&engine, id, t0, t1);

            let same = |x: Option<Sample>, y: Option<Sample>| match (x, y) {
                (Some(x), Some(y)) => x.t_ns == y.t_ns && x.value.total_cmp(&y.value).is_eq(),
                (x, y) => x.is_none() && y.is_none(),
            };
            assert!(
                same(reading.at_start, newest_at(t0)),
                "start of [{t0}, {t1}]"
            );
            assert!(same(reading.at_end, newest_at(t1)), "end of [{t0}, {t1}]");
            let summary = reading.summary.unwrap_or(Summary {
                count: 0,
                min: f64::NAN,
                max: f64::NAN,
                mean: f64::NAN,
            });
            assert_eq!(summary.count, inside.len() as u64, "count in [{t0}, {t1}]");
            if !inside.is_empty() {
                let min = inside.iter().copied().fold(f64::INFINITY, f64::min);
                let max = inside.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                let mean = inside.iter().sum::<f64>() / inside.len() as f64;
                assert_eq!((summary.min, summary.max), (min, max), "[{t0}, {t1}]");
                assert!((summary.mean - mean).abs() < 1e-9, "mean in [{t0}, {t1}]");
            }
        }
    }

    #[test]
    fn signal_should_add_a_signal_the_first_time_it_is_named() {
        let engine = Engine::new(4);

        let id = engine.signal("bench:8080", "motor/position", "rev", 4);

        assert_eq!(
            engine.catalog(),
            vec![SignalMeta {
                id,
                name: "motor/position".to_owned(),
                unit: "rev".to_owned(),
                source: "bench:8080".to_owned(),
            }]
        );
    }

    #[test]
    fn signal_should_return_the_same_id_when_named_again() {
        let engine = Engine::new(4);
        let first = engine.signal("bench:8080", "motor/position", "rev", 4);

        let again = engine.signal("bench:8080", "motor/position", "rev", 4);

        assert_eq!((again, engine.catalog().len()), (first, 1));
    }

    #[test]
    fn signal_should_keep_two_sources_with_the_same_name_apart() {
        let engine = Engine::new(4);
        let one = engine.signal("bench:8080", "arm/joint0", "°", 4);

        let other = engine.signal("rover:8080", "arm/joint0", "°", 4);

        assert_ne!(one, other);
    }

    #[test]
    fn signal_should_not_find_a_signal_registered_without_a_source() {
        let engine = Engine::new(4);
        let made_up = engine.register("arm/joint0", "°");

        let read = engine.signal("bench:8080", "arm/joint0", "°", 4);

        assert_ne!(made_up, read);
    }

    #[test]
    fn signal_should_keep_the_capacity_it_was_added_with() {
        let engine = Engine::new(100);
        let id = engine.signal("bench:8080", "a", "", 2);
        engine.signal("bench:8080", "a", "", 100);

        engine
            .append(id, &[0, 1, 2], &[0.0, 1.0, 2.0])
            .expect("in order");

        assert_eq!(
            engine.read(&[id], 0, 2).expect("known signal")[0]
                .summary
                .map(|s| s.count),
            Some(2)
        );
    }

    #[test]
    fn register_with_capacity_should_keep_that_many_samples_of_that_signal() {
        let engine = Engine::new(100);
        let id = engine.register_with_capacity("slow", "V", 3);
        let ts: Vec<i64> = (0..10).collect();
        engine
            .append(id, &ts, &[1.0; 10])
            .expect("samples are ordered");

        let reading = read_one(&engine, id, 0, 9);

        assert_eq!(reading.summary.map(|s| s.count), Some(3));
    }

    #[test]
    fn register_with_capacity_should_leave_other_signals_at_the_engine_capacity() {
        let engine = Engine::new(5);
        engine.register_with_capacity("slow", "V", 2);
        let fast = engine.register("fast", "A");
        let ts: Vec<i64> = (0..10).collect();
        engine
            .append(fast, &ts, &[1.0; 10])
            .expect("samples are ordered");

        let reading = read_one(&engine, fast, 0, 9);

        assert_eq!(reading.summary.map(|s| s.count), Some(5));
    }

    #[test]
    fn register_with_capacity_should_treat_zero_as_one() {
        let engine = Engine::new(5);
        let id = engine.register_with_capacity("slow", "V", 0);
        engine
            .append(id, &[0, 1], &[1.0, 2.0])
            .expect("samples are ordered");

        let reading = read_one(&engine, id, 0, 1);

        assert_eq!(reading.summary.map(|s| s.count), Some(1));
    }

    #[test]
    fn read_should_reject_an_end_before_its_start() {
        let (engine, id) = engine_with(&[(0, 1.0)]);

        assert!(matches!(
            engine.read(&[id], 10, 9),
            Err(EngineError::InvalidQuery(_))
        ));
    }

    #[test]
    fn read_should_reject_an_unknown_signal() {
        let (engine, _) = engine_with(&[(0, 1.0)]);

        assert_eq!(
            engine.read(&[SignalId(7)], 0, 10),
            Err(EngineError::UnknownSignal(SignalId(7)))
        );
    }

    #[test]
    fn read_should_reject_too_many_signals() {
        let (engine, id) = engine_with(&[(0, 1.0)]);

        assert!(matches!(
            engine.read(&vec![id; MAX_SIGNALS_PER_QUERY + 1], 0, 10),
            Err(EngineError::InvalidQuery(_))
        ));
    }

    #[test]
    fn query_should_keep_a_single_sample_spike_when_many_samples_share_a_bucket() {
        let mut samples: Vec<(i64, f64)> = (0..1_000).map(|i| (i, 0.0)).collect();
        samples[517].1 = 99.0;
        let (engine, id) = engine_with(&samples);

        let frame = engine
            .query(&range(id, 0, 1_000, 10))
            .expect("query is valid");

        assert_eq!(buckets(&frame)[5 * 2 + 1], 99.0);
    }

    #[test]
    fn query_should_mark_buckets_without_samples_as_nan() {
        // Twelve samples in ten buckets, none of them between 10 and 90.
        let mut samples: Vec<(i64, f64)> = (0..6).map(|i| (i, 1.0)).collect();
        samples.extend((90..96).map(|i| (i, 2.0)));
        let (engine, id) = engine_with(&samples);

        let frame = engine
            .query(&range(id, 0, 100, 10))
            .expect("query is valid");

        assert!(buckets(&frame)[2..18].iter().all(|v| v.is_nan()));
    }

    #[test]
    fn query_should_return_the_samples_themselves_when_fewer_than_buckets() {
        let (engine, id) = engine_with(&[(0, 1.0), (50, 2.0), (90, 3.0)]);

        let frame = engine
            .query(&range(id, 0, 100, 10))
            .expect("query is valid");

        assert_eq!(points(&frame), [0.0, 1.0, 0.5, 2.0, 0.9, 3.0]);
    }

    #[test]
    fn query_should_include_one_neighbour_on_each_side_of_a_sparse_window() {
        let (engine, id) = engine_with(&[(0, 1.0), (100, 2.0), (150, 3.0), (300, 4.0), (900, 5.0)]);

        let frame = engine
            .query(&range(id, 100, 200, 10))
            .expect("query is valid");

        assert_eq!(points(&frame), [-1.0, 1.0, 0.0, 2.0, 0.5, 3.0, 2.0, 4.0]);
    }

    #[test]
    fn query_should_return_both_neighbours_when_the_window_falls_between_two_samples() {
        let (engine, id) = engine_with(&[(0, 1.0), (1_000, 2.0)]);

        let frame = engine
            .query(&range(id, 400, 600, 10))
            .expect("query is valid");

        assert_eq!(points(&frame), [-2.0, 1.0, 3.0, 2.0]);
    }

    #[test]
    fn query_should_keep_nan_samples_in_a_sparse_window() {
        let (engine, id) = engine_with(&[(0, 1.0), (50, f64::NAN), (90, 3.0)]);

        let frame = engine
            .query(&range(id, 0, 100, 10))
            .expect("query is valid");

        assert!(points(&frame)[3].is_nan());
    }

    #[test]
    fn query_should_never_return_more_points_than_buckets() {
        let samples: Vec<(i64, f64)> = (0..1_000).map(|i| (i, f64::from(i as i32))).collect();
        let (engine, id) = engine_with(&samples);

        let too_many: Vec<u32> = (1..=40)
            .filter(|&buckets| {
                let frame = engine
                    .query(&range(id, 500, 520, buckets))
                    .expect("query is valid");
                frame.series[0]
                    .data
                    .points()
                    .is_some_and(|pairs| pairs.len() / 2 > buckets as usize)
            })
            .collect();

        assert_eq!(too_many, Vec::<u32>::new());
    }

    #[test]
    fn query_should_mark_a_gap_in_the_first_empty_bucket_after_an_interruption() {
        // Values, then a NaN to say the source stopped, then silence, then values.
        let mut samples: Vec<(i64, f64)> = (0..10).map(|i| (i, 1.0)).collect();
        samples.push((10, f64::NAN));
        samples.extend((80..90).map(|i| (i, 2.0)));
        let (engine, id) = engine_with(&samples);

        let frame = engine
            .query(&range(id, 0, 100, 10))
            .expect("query is valid");

        assert_eq!(buckets(&frame)[2..4], GAP);
    }

    #[test]
    fn query_should_not_mark_a_gap_when_empty_buckets_follow_no_interruption() {
        let mut samples: Vec<(i64, f64)> = (0..10).map(|i| (i, 1.0)).collect();
        samples.extend((80..90).map(|i| (i, 2.0)));
        let (engine, id) = engine_with(&samples);

        let frame = engine
            .query(&range(id, 0, 100, 10))
            .expect("query is valid");

        assert!(buckets(&frame)[2..16].iter().all(|v| v.is_nan()));
    }

    #[test]
    fn query_should_exclude_the_sample_at_the_window_end() {
        let (engine, id) = engine_with(&[(0, 1.0), (100, 50.0)]);

        let frame = engine.query(&range(id, 0, 100, 1)).expect("query is valid");

        assert_eq!(buckets(&frame), [1.0, 1.0]);
    }

    #[test]
    fn query_latest_should_end_just_after_the_newest_sample() {
        let (engine, id) = engine_with(&[(1_000, 1.0), (2_000, 7.0)]);

        let frame = engine
            .query(&Query {
                signals: vec![id],
                window: Window::Latest { span_ns: 500 },
                buckets: 1,
            })
            .expect("query is valid");

        assert_eq!((frame.t0_ns, frame.t1_ns), (1_501, 2_001));
    }

    #[test]
    fn query_should_only_see_the_newest_samples_once_capacity_is_exceeded() {
        let engine = Engine::new(4);
        let id = engine.register("test", "");
        let ts: Vec<i64> = (0..10).collect();
        let vals: Vec<f64> = (0..10).map(f64::from).collect();
        engine.append(id, &ts, &vals).expect("samples are ordered");

        let frame = engine.query(&range(id, 0, 10, 1)).expect("query is valid");

        assert_eq!(buckets(&frame), [6.0, 9.0]);
    }

    #[test]
    fn query_should_report_the_oldest_and_newest_stored_sample() {
        let (engine, id) = engine_with(&[(100, 1.0), (500, 2.0), (900, 3.0)]);

        let frame = engine.query(&range(id, 0, 10, 1)).expect("query is valid");

        assert_eq!(
            frame.extent,
            Some(TimeExtent {
                oldest_ns: 100,
                newest_ns: 900
            })
        );
    }

    #[test]
    fn query_should_report_no_extent_when_no_queried_signal_has_samples() {
        let (engine, id) = engine_with(&[]);

        let frame = engine.query(&range(id, 0, 10, 1)).expect("query is valid");

        assert_eq!(frame.extent, None);
    }

    #[test]
    fn query_should_report_the_extent_across_every_queried_signal() {
        let engine = Engine::new(8);
        let early = engine.register("early", "");
        let late = engine.register("late", "");
        let empty = engine.register("empty", "");
        engine
            .append(early, &[10, 20], &[1.0, 1.0])
            .expect("ordered");
        engine
            .append(late, &[15, 70], &[1.0, 1.0])
            .expect("ordered");

        let frame = engine
            .query(&Query {
                signals: vec![early, late, empty],
                window: Window::Range {
                    t0_ns: 0,
                    t1_ns: 10,
                },
                buckets: 1,
            })
            .expect("query is valid");

        assert_eq!(
            frame.extent,
            Some(TimeExtent {
                oldest_ns: 10,
                newest_ns: 70
            })
        );
    }

    #[test]
    fn query_should_leave_signals_it_was_not_asked_about_out_of_the_extent() {
        let engine = Engine::new(8);
        let asked = engine.register("asked", "");
        let other = engine.register("other", "");
        engine.append(asked, &[50], &[1.0]).expect("ordered");
        engine
            .append(other, &[1, 999], &[1.0, 1.0])
            .expect("ordered");

        let frame = engine
            .query(&range(asked, 0, 10, 1))
            .expect("query is valid");

        assert_eq!(
            frame.extent,
            Some(TimeExtent {
                oldest_ns: 50,
                newest_ns: 50
            })
        );
    }

    #[test]
    fn query_should_report_only_what_is_still_stored_once_capacity_is_exceeded() {
        let engine = Engine::new(4);
        let id = engine.register("test", "");
        let ts: Vec<i64> = (0..10).collect();
        engine
            .append(id, &ts, &[0.0; 10])
            .expect("samples are ordered");

        let frame = engine.query(&range(id, 0, 10, 1)).expect("query is valid");

        assert_eq!(
            frame.extent,
            Some(TimeExtent {
                oldest_ns: 6,
                newest_ns: 9
            })
        );
    }

    #[test]
    fn query_should_reject_zero_buckets() {
        let (engine, id) = engine_with(&[(0, 1.0)]);

        let result = engine.query(&range(id, 0, 10, 0));

        assert!(matches!(result, Err(EngineError::InvalidQuery(_))));
    }

    #[test]
    fn query_should_reject_more_buckets_than_any_display_has() {
        let (engine, id) = engine_with(&[(0, 1.0)]);

        let result = engine.query(&range(id, 0, 10, MAX_BUCKETS + 1));

        assert!(matches!(result, Err(EngineError::InvalidQuery(_))));
    }

    #[test]
    fn query_should_accept_the_largest_allowed_number_of_buckets() {
        let (engine, id) = engine_with(&[(0, 1.0)]);

        let result = engine.query(&range(id, 0, 10, MAX_BUCKETS));

        assert!(result.is_ok());
    }

    #[test]
    fn query_should_reject_more_signals_than_one_query_may_name() {
        let (engine, id) = engine_with(&[(0, 1.0)]);

        let result = engine.query(&Query {
            signals: vec![id; MAX_SIGNALS_PER_QUERY + 1],
            window: Window::Range {
                t0_ns: 0,
                t1_ns: 10,
            },
            buckets: 1,
        });

        assert_eq!(
            result,
            Err(EngineError::InvalidQuery("too many signals in one query"))
        );
    }

    #[test]
    fn query_should_reject_a_window_that_ends_where_it_starts() {
        let (engine, id) = engine_with(&[(0, 1.0)]);

        let result = engine.query(&range(id, 10, 10, 1));

        assert_eq!(
            result,
            Err(EngineError::InvalidQuery(
                "window must have a positive length"
            ))
        );
    }

    #[test]
    fn query_should_reject_a_latest_window_with_no_length() {
        let (engine, id) = engine_with(&[(0, 1.0)]);

        let result = engine.query(&Query {
            signals: vec![id],
            window: Window::Latest { span_ns: 0 },
            buckets: 1,
        });

        assert!(matches!(result, Err(EngineError::InvalidQuery(_))));
    }

    #[test]
    fn query_should_end_a_latest_window_asking_for_no_signals_at_the_newest_sample_of_any() {
        let engine = Engine::new(8);
        let early = engine.register("early", "");
        let late = engine.register("late", "");
        engine.append(early, &[10], &[1.0]).expect("append");
        engine.append(late, &[40], &[1.0]).expect("append");

        let frame = engine
            .query(&Query {
                signals: vec![],
                window: Window::Latest { span_ns: 30 },
                buckets: 1,
            })
            .expect("query is valid");

        assert_eq!((frame.t0_ns, frame.t1_ns), (11, 41));
    }

    #[test]
    fn query_should_return_no_points_for_a_signal_with_no_samples() {
        let (engine, id) = engine_with(&[]);

        let frame = engine
            .query(&range(id, 0, 100, 10))
            .expect("query is valid");

        assert_eq!(points(&frame), [0.0f32; 0]);
    }

    #[test]
    fn query_should_return_series_in_the_order_they_were_asked_for() {
        let engine = Engine::new(8);
        let first = engine.register("first", "");
        let second = engine.register("second", "");

        let frame = engine
            .query(&Query {
                signals: vec![second, first],
                window: Window::Range {
                    t0_ns: 0,
                    t1_ns: 10,
                },
                buckets: 4,
            })
            .expect("query is valid");

        let ids: Vec<SignalId> = frame.series.iter().map(|s| s.id).collect();
        assert_eq!(ids, vec![second, first]);
    }

    /// An engine with `count` signals. Signal `i` holds the value `i` at times `i` to
    /// `i + 9`, so its data and its place in the extent both say which signal it is.
    fn engine_of_distinct_signals(count: u32) -> (Engine, Vec<SignalId>) {
        let engine = Engine::new(16);
        let ids = (0..count)
            .map(|i| {
                let id = engine.register(&format!("s{i}"), "");
                let start = i64::from(i);
                let ts: Vec<i64> = (start..start + 10).collect();
                engine
                    .append(id, &ts, &[f64::from(i); 10])
                    .expect("samples are ordered");
                id
            })
            .collect();
        (engine, ids)
    }

    #[test]
    fn query_should_give_every_signal_its_own_data_however_many_are_asked_for() {
        let (engine, ids) = engine_of_distinct_signals(200);
        // Backwards, and with one signal asked for twice.
        let mut asked: Vec<SignalId> = ids.iter().rev().copied().collect();
        asked.push(ids[7]);

        let frame = engine
            .query(&Query {
                signals: asked.clone(),
                window: Window::Range {
                    t0_ns: 0,
                    t1_ns: 300,
                },
                buckets: 4,
            })
            .expect("query is valid");

        let answered: Vec<(SignalId, f32)> = frame
            .series
            .iter()
            .map(|s| {
                let values = s.data.buckets().unwrap_or_default();
                let highest = values
                    .iter()
                    .copied()
                    .filter(|v| v.is_finite())
                    .fold(f32::NEG_INFINITY, f32::max);
                (s.id, highest)
            })
            .collect();
        let expected: Vec<(SignalId, f32)> = asked.iter().map(|&id| (id, id.0 as f32)).collect();
        assert_eq!(answered, expected);
    }

    #[test]
    fn query_should_report_the_extent_across_many_signals() {
        let (engine, ids) = engine_of_distinct_signals(200);

        let frame = engine
            .query(&Query {
                signals: ids,
                window: Window::Range {
                    t0_ns: 0,
                    t1_ns: 300,
                },
                buckets: 4,
            })
            .expect("query is valid");

        assert_eq!(
            frame.extent,
            Some(TimeExtent {
                oldest_ns: 0,
                newest_ns: 199 + 9
            })
        );
    }

    #[test]
    fn series_data_should_offer_only_the_form_it_is_in() {
        let data = SeriesData::Points(vec![0.5, 1.0]);

        assert_eq!(
            (data.buckets(), data.points()),
            (None, Some(&[0.5, 1.0][..]))
        );
    }

    #[test]
    fn catalog_should_list_signals_in_the_order_they_were_registered() {
        let engine = Engine::new(8);
        engine.register("arm/joint0", "rad");
        engine.register("arm/joint1", "rad");

        let names: Vec<String> = engine.catalog().into_iter().map(|m| m.name).collect();

        assert_eq!(names, ["arm/joint0", "arm/joint1"]);
    }

    #[test]
    fn append_should_reject_an_unknown_signal() {
        let (engine, _) = engine_with(&[]);

        let result = engine.append(SignalId(42), &[0], &[1.0]);

        assert_eq!(result, Err(EngineError::UnknownSignal(SignalId(42))));
    }

    #[test]
    fn new_should_keep_one_sample_when_asked_to_keep_none() {
        let engine = Engine::new(0);
        let id = engine.register("test", "");
        engine
            .append(id, &[0, 1, 2], &[1.0, 2.0, 3.0])
            .expect("samples are ordered");

        assert_eq!(engine.latest_ns(), Some(2));
    }

    #[test]
    fn query_should_reject_an_unknown_signal() {
        let (engine, _) = engine_with(&[(0, 1.0)]);

        let result = engine.query(&range(SignalId(42), 0, 10, 1));

        assert_eq!(result, Err(EngineError::UnknownSignal(SignalId(42))));
    }

    #[test]
    fn append_should_reject_a_sample_older_than_the_newest_stored() {
        let (engine, id) = engine_with(&[(100, 1.0)]);

        let result = engine.append(id, &[50], &[2.0]);

        assert_eq!(
            result,
            Err(EngineError::OutOfOrder {
                got_ns: 50,
                newest_ns: 100
            })
        );
    }

    #[test]
    fn append_should_store_nothing_when_the_batch_is_out_of_order() {
        let (engine, id) = engine_with(&[(100, 1.0)]);

        let _ = engine.append(id, &[200, 150], &[5.0, 6.0]);

        assert_eq!(engine.latest_ns(), Some(100));
    }

    #[test]
    fn append_should_reject_mismatched_lengths() {
        let (engine, id) = engine_with(&[]);

        let result = engine.append(id, &[1, 2], &[1.0]);

        assert_eq!(
            result,
            Err(EngineError::LengthMismatch {
                timestamps: 2,
                values: 1
            })
        );
    }

    #[test]
    fn latest_ns_should_be_none_when_no_samples_exist() {
        let engine = Engine::new(8);
        engine.register("empty", "");

        assert_eq!(engine.latest_ns(), None);
    }

    /// An independent reference: visits every stored sample, with no levels of detail
    /// and no searching, and builds the answer from the definitions in [`SeriesData`].
    fn scan_every_sample(
        samples: &[(i64, f64)],
        t0_ns: i64,
        t1_ns: i64,
        buckets: usize,
    ) -> SeriesData {
        let span = i128::from(t1_ns) - i128::from(t0_ns);
        let inside: Vec<usize> = (0..samples.len())
            .filter(|&i| samples[i].0 >= t0_ns && samples[i].0 < t1_ns)
            .collect();

        if inside.len() + 2 <= buckets {
            let before = samples.iter().rposition(|s| s.0 < t0_ns);
            let after = samples.iter().position(|s| s.0 >= t1_ns);
            let pairs = before
                .into_iter()
                .chain(inside)
                .chain(after)
                .flat_map(|i| {
                    let x = (i128::from(samples[i].0) - i128::from(t0_ns)) as f64 / span as f64;
                    [x as f32, samples[i].1 as f32]
                })
                .collect();
            return SeriesData::Points(pairs);
        }

        let bucket_of = |i: usize| {
            ((i128::from(samples[i].0) - i128::from(t0_ns)) * buckets as i128 / span) as usize
        };
        let mut out = vec![f32::NAN; buckets * 2];
        // For each bucket holding a real value: the first and last sample that has one.
        let mut filled: Vec<(usize, usize, usize)> = Vec::new();
        for &i in &inside {
            let value = samples[i].1 as f32;
            if value.is_nan() {
                continue;
            }
            let bucket = bucket_of(i);
            let (min, max) = (bucket * 2, bucket * 2 + 1);
            if out[min].is_nan() || value < out[min] {
                out[min] = value;
            }
            if out[max].is_nan() || value > out[max] {
                out[max] = value;
            }
            match filled.last_mut() {
                Some(entry) if entry.0 == bucket => entry.2 = i,
                _ => filled.push((bucket, i, i)),
            }
        }
        for pair in filled.windows(2) {
            let ((before, _, last_real), (after, first_real, _)) = (pair[0], pair[1]);
            let interrupted = samples[last_real..first_real].iter().any(|s| s.1.is_nan());
            if interrupted && after > before + 1 {
                out[(before + 1) * 2..(before + 2) * 2].copy_from_slice(&GAP);
            }
        }
        SeriesData::Buckets(out)
    }

    /// A tiny deterministic generator, so the test needs no dependency and never flakes.
    struct Lcg(u64);

    impl Lcg {
        fn below(&mut self, bound: u64) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) % bound
        }
    }

    #[test]
    fn query_should_match_a_scan_of_every_sample_for_many_windows() {
        // Not a multiple of the level fan-out, and overfilled five times, so blocks
        // straddle the wrap point and old blocks are overwritten.
        let capacity = 1_000;
        let engine = Engine::new(capacity);
        let id = engine.register("test", "");
        let mut rng = Lcg(7);
        let mut appended: Vec<(i64, f64)> = Vec::new();
        let mut t_ns = 0i64;
        let mut after_silence = false;
        while appended.len() < 5_300 {
            let batch_len = 1 + rng.below(40) as usize;
            let mut batch: Vec<(i64, f64)> = Vec::with_capacity(batch_len);
            for _ in 0..batch_len {
                // Irregular spacing: repeated timestamps, small steps, occasional long
                // silences. Some silences have a NaN just before them and some just
                // after, as a source that knows it stopped or restarted would write,
                // and NaNs also turn up on their own.
                t_ns += rng.below(4) as i64 * 250;
                let silence_follows = rng.below(50) == 0;
                let announced = (silence_follows || after_silence) && rng.below(3) == 0;
                let value = if announced || rng.below(97) == 0 {
                    f64::NAN
                } else {
                    rng.below(2_000) as f64 - 1_000.0
                };
                batch.push((t_ns, value));
                if silence_follows {
                    t_ns += 100_000;
                }
                after_silence = silence_follows;
            }
            let (ts, vals): (Vec<i64>, Vec<f64>) = batch.iter().copied().unzip();
            engine.append(id, &ts, &vals).expect("samples are ordered");
            appended.extend(batch);
        }
        let stored = &appended[appended.len() - capacity..];
        let (oldest_ns, newest_ns) = (stored[0].0, stored[capacity - 1].0);

        let mismatches: Vec<String> = (0..500)
            .filter_map(|case| {
                // Windows start before, inside and after the stored data, at every scale.
                let t0_ns =
                    oldest_ns - 5_000 + rng.below((newest_ns - oldest_ns + 10_000) as u64) as i64;
                let span_ns = 1 + rng.below((newest_ns - oldest_ns + 5_000) as u64) as i64;
                let buckets = 1 + rng.below(700) as u32;

                let frame = engine
                    .query(&range(id, t0_ns, t0_ns + span_ns, buckets))
                    .expect("query is valid");
                let expected = scan_every_sample(stored, t0_ns, t0_ns + span_ns, buckets as usize);

                // Compare the form, then bit patterns so that NaN equals NaN.
                let comparable = |data: &SeriesData| match data {
                    SeriesData::Buckets(v) => {
                        (0, v.iter().map(|x| x.to_bits()).collect::<Vec<_>>())
                    }
                    SeriesData::Points(v) => (1, v.iter().map(|x| x.to_bits()).collect::<Vec<_>>()),
                };
                (comparable(&frame.series[0].data) != comparable(&expected))
                    .then(|| format!("case {case}: t0={t0_ns} span={span_ns} buckets={buckets}"))
            })
            .collect();

        assert_eq!(mismatches, Vec::<String>::new());
    }

    #[test]
    fn query_should_leave_a_bucket_empty_when_its_only_samples_are_nan() {
        let (engine, id) = engine_with(&[(0, 1.0), (50, f64::NAN), (60, f64::NAN)]);

        let frame = engine.query(&range(id, 0, 100, 2)).expect("query is valid");

        assert!(buckets(&frame)[2].is_nan());
    }

    #[test]
    fn query_should_use_whole_blocks_and_still_find_one_spike_in_a_million_samples() {
        let engine = Engine::new(1_000_000);
        let id = engine.register("test", "");
        let ts: Vec<i64> = (0..1_000_000).collect();
        let mut vals = vec![0.0; 1_000_000];
        vals[777_777] = 42.0;
        engine.append(id, &ts, &vals).expect("samples are ordered");

        let frame = engine
            .query(&range(id, 0, 1_000_000, 10))
            .expect("query is valid");

        assert_eq!(buckets(&frame)[7 * 2 + 1], 42.0);
    }
}
