//! A deterministic signal generator, used for development, tests and benchmarks.
//!
//! Every value is a pure function of (signal index, sample index), so a test can
//! predict exactly what the engine should contain, and a benchmark run is repeatable.
//! Each signal is a sine wave with a little noise and an occasional one-sample spike;
//! the spikes exist to prove that decimation does not smooth outliers away.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::{Engine, EngineError, SignalId};

/// How many samples apart the spikes are.
const SPIKE_EVERY: u64 = 2_500;

/// The value of signal `signal_index` at sample number `n`, sampled at `rate_hz`.
pub fn sample(signal_index: usize, n: u64, rate_hz: f64) -> f64 {
    let k = signal_index as f64;
    let seconds = n as f64 / rate_hz;
    let amplitude = 1.0 + (signal_index % 5) as f64;
    let frequency_hz = 0.2 + (k * 0.37) % 3.0;
    let wave = amplitude * (std::f64::consts::TAU * frequency_hz * seconds + k).sin();
    let noise = (unit_noise(signal_index as u64, n) - 0.5) * 0.2;
    let spike = if (n + signal_index as u64 * 97).is_multiple_of(SPIKE_EVERY) {
        amplitude * 4.0
    } else {
        0.0
    };
    wave + noise + spike
}

/// A repeatable pseudo-random number in `[0, 1)` (SplitMix64 over the two inputs).
pub(crate) fn unit_noise(a: u64, b: u64) -> f64 {
    let mut z = a
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(b)
        .wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z >> 11) as f64 / (1u64 << 53) as f64
}

/// Something that writes samples into an engine as time advances, such as
/// [`Synthetic`] or [`crate::robot::Robot`]. [`drive`] runs one from the wall clock.
pub trait Source: Send + 'static {
    /// Writes every sample due before `now_ns` that has not been written yet, and
    /// returns how many it wrote.
    fn advance_to(&mut self, engine: &Engine, now_ns: i64) -> Result<u64, EngineError>;
}

impl Source for Synthetic {
    fn advance_to(&mut self, engine: &Engine, now_ns: i64) -> Result<u64, EngineError> {
        Synthetic::advance_to(self, engine, now_ns)
    }
}

/// Writes synthetic samples into an engine as time advances.
///
/// This type holds no clock: the caller says what time it is, which keeps it fully
/// deterministic under test. [`spawn`] drives one from the wall clock.
pub struct Synthetic {
    ids: Vec<SignalId>,
    rate_hz: f64,
    start_ns: i64,
    /// Number of samples already written per signal.
    written: u64,
    scratch_timestamps: Vec<i64>,
    scratch_values: Vec<f64>,
}

impl Synthetic {
    /// Registers `signals` signals named `synthetic/<n>` whose first sample is at
    /// `start_ns`. A non-positive or non-finite `rate_hz` is treated as 1 Hz.
    pub fn register(engine: &Engine, signals: usize, rate_hz: f64, start_ns: i64) -> Self {
        let rate_hz = if rate_hz.is_finite() && rate_hz > 0.0 {
            rate_hz
        } else {
            1.0
        };
        let ids = (0..signals)
            .map(|i| engine.register(&format!("synthetic/{i}"), ""))
            .collect();
        Self {
            ids,
            rate_hz,
            start_ns,
            written: 0,
            scratch_timestamps: Vec::new(),
            scratch_values: Vec::new(),
        }
    }

    /// The ids of the signals this generator feeds, in index order.
    pub fn signal_ids(&self) -> &[SignalId] {
        &self.ids
    }

    /// Writes every sample due strictly before `now_ns` that has not been written yet.
    /// Returns the number of samples written per signal.
    pub fn advance_to(&mut self, engine: &Engine, now_ns: i64) -> Result<u64, EngineError> {
        let elapsed_ns = now_ns.saturating_sub(self.start_ns);
        if elapsed_ns <= 0 {
            return Ok(0);
        }
        // Count of sample indices n whose timestamp n / rate falls before `now`.
        let due = (elapsed_ns as f64 * self.rate_hz / 1e9).ceil() as u64;
        if due <= self.written {
            return Ok(0);
        }

        let range = self.written..due;
        self.scratch_timestamps.clear();
        let (start_ns, rate_hz) = (self.start_ns, self.rate_hz);
        self.scratch_timestamps.extend(
            range
                .clone()
                .map(|n| start_ns + (n as f64 * 1e9 / rate_hz) as i64),
        );

        for (index, &id) in self.ids.iter().enumerate() {
            self.scratch_values.clear();
            self.scratch_values
                .extend(range.clone().map(|n| sample(index, n, self.rate_hz)));
            engine.append(id, &self.scratch_timestamps, &self.scratch_values)?;
        }

        let produced = due - self.written;
        self.written = due;
        Ok(produced)
    }
}

/// A running generator thread. Dropping it stops the thread and waits for it to exit.
pub struct SyntheticHandle {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for SyntheticHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            // The thread only panics if the generator has a bug; nothing to do about it here.
            let _ = thread.join();
        }
    }
}

/// Nanoseconds since the Unix epoch according to the system clock.
pub fn wall_clock_ns() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// Starts a background thread that feeds `signals` synthetic signals into `engine` at
/// `rate_hz`, timestamped from the system clock.
///
/// The signals start `backfill` in the past, and that much history is written before
/// this returns, so there is something to scroll back through straight away. Writing it
/// takes a moment: about a third of a second for ten minutes of 24 signals at 1 kHz.
pub fn spawn(
    engine: Arc<Engine>,
    signals: usize,
    rate_hz: f64,
    backfill: Duration,
) -> SyntheticHandle {
    let generator = Synthetic::register(&engine, signals, rate_hz, start_for(backfill));
    drive(engine, generator)
}

/// The wall-clock time a source should start at so that `backfill` of history exists
/// as soon as it has caught up to now.
pub fn start_for(backfill: Duration) -> i64 {
    let backfill_ns = i64::try_from(backfill.as_nanos()).unwrap_or(i64::MAX);
    wall_clock_ns().saturating_sub(backfill_ns)
}

/// Brings `source` up to the present, then keeps it there from a background thread
/// until the returned handle is dropped.
pub fn drive(engine: Arc<Engine>, mut generator: impl Source) -> SyntheticHandle {
    let stop = Arc::new(AtomicBool::new(false));
    // As in the loop below, a failure only means the clock moved; the loop catches up.
    let _ = generator.advance_to(&engine, wall_clock_ns());

    let thread = std::thread::spawn({
        let stop = Arc::clone(&stop);
        move || {
            while !stop.load(Ordering::Relaxed) {
                // Errors here would mean the wall clock went backwards far enough to
                // reorder samples. Skipping the batch is the right response: the next
                // tick resumes once time has caught up.
                let _ = generator.advance_to(&engine, wall_clock_ns());
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    });

    SyntheticHandle {
        stop,
        thread: Some(thread),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Query, Window};

    const SECOND_NS: i64 = 1_000_000_000;

    #[test]
    fn advance_to_should_write_one_second_of_samples_at_the_configured_rate() {
        let engine = Engine::new(10_000);
        let mut generator = Synthetic::register(&engine, 3, 1_000.0, 0);

        let produced = generator.advance_to(&engine, SECOND_NS);

        assert_eq!(produced, Ok(1_000));
    }

    #[test]
    fn advance_to_should_write_nothing_before_the_start_time() {
        let engine = Engine::new(10_000);
        let mut generator = Synthetic::register(&engine, 1, 1_000.0, 5 * SECOND_NS);

        let produced = generator.advance_to(&engine, 4 * SECOND_NS);

        assert_eq!(produced, Ok(0));
    }

    #[test]
    fn register_should_fall_back_to_one_sample_a_second_when_the_rate_is_not_usable() {
        let produced: Vec<Result<u64, EngineError>> = [0.0, -5.0, f64::NAN, f64::INFINITY]
            .into_iter()
            .map(|rate_hz| {
                let engine = Engine::new(100);
                let mut generator = Synthetic::register(&engine, 1, rate_hz, 0);
                generator.advance_to(&engine, 3 * SECOND_NS)
            })
            .collect();

        assert_eq!(produced, [Ok(3), Ok(3), Ok(3), Ok(3)]);
    }

    #[test]
    fn register_should_name_signals_by_their_index() {
        let engine = Engine::new(10);

        Synthetic::register(&engine, 2, 1_000.0, 0);

        let names: Vec<String> = engine.catalog().into_iter().map(|m| m.name).collect();
        assert_eq!(names, ["synthetic/0", "synthetic/1"]);
    }

    #[test]
    fn sample_should_spike_once_every_spike_interval() {
        let spikes = (0..3 * SPIKE_EVERY)
            .filter(|&n| sample(0, n, 1_000.0) > 3.0)
            .count();

        assert_eq!(spikes, 3);
    }

    #[test]
    fn wall_clock_ns_should_agree_with_the_system_clock() {
        let before = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("the clock is past 1970")
            .as_nanos() as i64;

        let now = wall_clock_ns();

        // Read just after `before`, so it cannot be earlier, and not a minute later.
        assert!((before..before + 60 * SECOND_NS).contains(&now));
    }

    #[test]
    fn spawn_should_have_written_the_backfill_by_the_time_it_returns() {
        let engine = Arc::new(Engine::new(10_000));

        let _generator = spawn(Arc::clone(&engine), 2, 1_000.0, Duration::from_secs(2));

        // Two seconds at 1 kHz is 2,000 samples, far more than 100 buckets.
        let frame = engine
            .query(&Query {
                signals: vec![SignalId(1)],
                window: Window::Latest {
                    span_ns: 2 * SECOND_NS,
                },
                buckets: 100,
            })
            .expect("query is valid");
        let filled = frame.series[0]
            .data
            .buckets()
            .expect("the window holds more samples than buckets")
            .as_chunks::<2>()
            .0
            .iter()
            .filter(|pair| !pair[0].is_nan())
            .count();
        assert_eq!(filled, 100);
    }

    #[test]
    fn spawn_should_keep_writing_while_its_handle_is_alive() {
        let engine = Arc::new(Engine::new(10_000));
        let _generator = spawn(Arc::clone(&engine), 1, 1_000.0, Duration::ZERO);
        let at_start = engine.latest_ns();

        // Wait for progress rather than for a fixed time; give up after five seconds.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while engine.latest_ns() == at_start && std::time::Instant::now() < deadline {
            std::thread::yield_now();
        }

        assert!(engine.latest_ns() > at_start);
    }

    #[test]
    fn dropping_the_handle_should_stop_the_writing() {
        let engine = Arc::new(Engine::new(10_000));
        let generator = spawn(Arc::clone(&engine), 1, 1_000.0, Duration::from_secs(1));

        // Dropping waits for the thread to exit, so nothing can be written after it.
        drop(generator);
        let after_drop = engine.latest_ns();
        std::thread::sleep(Duration::from_millis(30));

        assert_eq!(engine.latest_ns(), after_drop);
    }

    #[test]
    fn advance_to_should_write_nothing_when_time_has_not_moved() {
        let engine = Engine::new(10_000);
        let mut generator = Synthetic::register(&engine, 1, 1_000.0, 0);
        generator
            .advance_to(&engine, SECOND_NS)
            .expect("first advance succeeds");

        let produced = generator.advance_to(&engine, SECOND_NS);

        assert_eq!(produced, Ok(0));
    }

    #[test]
    fn advance_to_should_produce_the_same_data_in_one_step_or_many() {
        let query = |engine: &Engine, id| {
            engine
                .query(&Query {
                    signals: vec![id],
                    window: Window::Range {
                        t0_ns: 0,
                        t1_ns: SECOND_NS,
                    },
                    buckets: 100,
                })
                .expect("query is valid")
        };

        let one_step = Engine::new(10_000);
        let mut a = Synthetic::register(&one_step, 1, 1_000.0, 0);
        a.advance_to(&one_step, SECOND_NS)
            .expect("advance succeeds");

        let many_steps = Engine::new(10_000);
        let mut b = Synthetic::register(&many_steps, 1, 1_000.0, 0);
        for step in 1..=137 {
            b.advance_to(&many_steps, SECOND_NS * step / 137)
                .expect("advance succeeds");
        }

        assert_eq!(
            query(&one_step, a.signal_ids()[0]),
            query(&many_steps, b.signal_ids()[0])
        );
    }

    #[test]
    fn decimation_should_preserve_the_exact_extremes_of_the_generated_signal() {
        let rate_hz = 1_000.0;
        let engine = Engine::new(100_000);
        let mut generator = Synthetic::register(&engine, 1, rate_hz, 0);
        generator
            .advance_to(&engine, 10 * SECOND_NS)
            .expect("advance succeeds");
        let expected_max = (0..10_000u64)
            .map(|n| sample(0, n, rate_hz) as f32)
            .fold(f32::MIN, f32::max);

        let frame = engine
            .query(&Query {
                signals: generator.signal_ids().to_vec(),
                window: Window::Range {
                    t0_ns: 0,
                    t1_ns: 10 * SECOND_NS,
                },
                buckets: 50,
            })
            .expect("query is valid");
        let decimated_max = frame.series[0]
            .data
            .buckets()
            .expect("the window holds more samples than buckets")
            .iter()
            .copied()
            .fold(f32::MIN, f32::max);

        assert_eq!(decimated_max, expected_max);
    }
}
