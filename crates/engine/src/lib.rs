//! The signal engine: holds samples in memory and answers viewport queries.
//!
//! The one idea this crate exists to enforce: **a query never returns more data than
//! the screen can show.** Callers ask for a time window and a width in buckets
//! (normally pixels) and get back one min/max pair per bucket, however many samples
//! the window really contains. Ingest rate and history length therefore never reach
//! the UI.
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
//! assert_eq!(frame.series[0].min_max, vec![1.0, 5.0, -2.0, 3.0]);
//! # Ok::<(), disrupt_engine::EngineError>(())
//! ```

mod ring;
pub mod synthetic;
pub mod wire;

use std::sync::{Mutex, MutexGuard, PoisonError, RwLock};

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

/// A request for decimated data.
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

/// Decimated data for one signal.
#[derive(Debug, Clone, PartialEq)]
pub struct SeriesBuckets {
    /// Which signal this is.
    pub id: SignalId,
    /// `2 * buckets` values laid out as `[min0, max0, min1, max1, ...]`.
    /// A bucket that contains no samples holds `NaN` for both.
    pub min_max: Vec<f32>,
}

/// The answer to a [`Query`].
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    /// Inclusive start of the window actually used.
    pub t0_ns: i64,
    /// Exclusive end of the window actually used.
    pub t1_ns: i64,
    /// Number of buckets per series.
    pub buckets: u32,
    /// One entry per requested signal, in request order.
    pub series: Vec<SeriesBuckets>,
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

struct Series {
    meta: SignalMeta,
    ring: Mutex<Ring>,
}

/// Thread-safe store of recent samples for many signals.
///
/// Each signal keeps its newest `capacity` samples; older ones are overwritten.
/// Appending to one signal never blocks appends or queries on another.
pub struct Engine {
    capacity: usize,
    series: RwLock<Vec<Series>>,
}

impl Engine {
    /// Creates an engine that keeps up to `capacity_per_signal` samples per signal.
    /// A capacity of zero is treated as one.
    pub fn new(capacity_per_signal: usize) -> Self {
        Self {
            capacity: capacity_per_signal.max(1),
            series: RwLock::new(Vec::new()),
        }
    }

    /// Adds a signal and returns its id.
    pub fn register(&self, name: &str, unit: &str) -> SignalId {
        let mut series = self.series.write().unwrap_or_else(PoisonError::into_inner);
        // Ids are u32 on the wire. Reaching four billion signals is not a real case, so
        // saturate rather than make every caller handle an error that cannot happen.
        let id = SignalId(u32::try_from(series.len()).unwrap_or(u32::MAX));
        series.push(Series {
            meta: SignalMeta {
                id,
                name: name.to_owned(),
                unit: unit.to_owned(),
            },
            ring: Mutex::new(Ring::new(self.capacity)),
        });
        id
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

    /// Timestamp of the newest sample across all signals, or `None` if there is no data.
    pub fn latest_ns(&self) -> Option<i64> {
        let series = self.series.read().unwrap_or_else(PoisonError::into_inner);
        series.iter().filter_map(|s| lock(&s.ring).newest()).max()
    }

    /// Returns one min/max pair per bucket for each requested signal.
    ///
    /// Cost is currently proportional to the number of samples inside the window.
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
                let newest = entries
                    .iter()
                    .filter_map(|s| lock(&s.ring).newest())
                    .max()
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

        let width = query.buckets as usize * 2;
        let series = entries
            .iter()
            .map(|entry| {
                let mut min_max = vec![f32::NAN; width];
                lock(&entry.ring).decimate(t0_ns, t1_ns, &mut min_max);
                SeriesBuckets {
                    id: entry.meta.id,
                    min_max,
                }
            })
            .collect();

        Ok(Frame {
            t0_ns,
            t1_ns,
            buckets: query.buckets,
            series,
        })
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

    fn range(id: SignalId, t0_ns: i64, t1_ns: i64, buckets: u32) -> Query {
        Query {
            signals: vec![id],
            window: Window::Range { t0_ns, t1_ns },
            buckets,
        }
    }

    #[test]
    fn query_should_keep_a_single_sample_spike_when_many_samples_share_a_bucket() {
        let mut samples: Vec<(i64, f64)> = (0..1_000).map(|i| (i, 0.0)).collect();
        samples[517].1 = 99.0;
        let (engine, id) = engine_with(&samples);

        let frame = engine
            .query(&range(id, 0, 1_000, 10))
            .expect("query is valid");

        assert_eq!(frame.series[0].min_max[5 * 2 + 1], 99.0);
    }

    #[test]
    fn query_should_mark_buckets_without_samples_as_nan() {
        let (engine, id) = engine_with(&[(0, 1.0), (90, 2.0)]);

        let frame = engine
            .query(&range(id, 0, 100, 10))
            .expect("query is valid");

        assert!(frame.series[0].min_max[2..18].iter().all(|v| v.is_nan()));
    }

    #[test]
    fn query_should_exclude_the_sample_at_the_window_end() {
        let (engine, id) = engine_with(&[(0, 1.0), (100, 50.0)]);

        let frame = engine.query(&range(id, 0, 100, 1)).expect("query is valid");

        assert_eq!(frame.series[0].min_max, vec![1.0, 1.0]);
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

        assert_eq!(frame.series[0].min_max, vec![6.0, 9.0]);
    }

    #[test]
    fn query_should_reject_zero_buckets() {
        let (engine, id) = engine_with(&[(0, 1.0)]);

        let result = engine.query(&range(id, 0, 10, 0));

        assert!(matches!(result, Err(EngineError::InvalidQuery(_))));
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
}
