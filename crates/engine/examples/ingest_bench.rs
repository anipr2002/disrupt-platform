//! Measures how many samples a second the engine can take in.
//!
//! Run with `cargo run --release -p disrupt-engine --example ingest_bench`.
//!
//! The plan aims for 1,000 signals at 1 kHz: a million samples a second, arriving in
//! small batches as a robot sends them. Each row appends to 1,000 signals whose rings
//! are already full, so every sample also overwrites the oldest one, the steady state
//! of a long session. Rows vary the batch size (samples per signal per call) and how
//! many threads append at once; the last rows do it while another thread asks for a
//! full-width frame of 48 signals sixty times a second, as an open plot does.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use disrupt_engine::{Engine, EngineError, Query, SignalId, Window};

const SIGNALS: usize = 1_000;
/// Ten seconds at 1 kHz per signal: big enough that blocks of every level exist.
const CAPACITY: usize = 10_000;
const RUN: Duration = Duration::from_secs(2);

/// An engine of `SIGNALS` signals with full rings, and the time to carry on from.
fn full_engine() -> Result<(Arc<Engine>, Vec<SignalId>, i64), EngineError> {
    let engine = Engine::new(CAPACITY);
    let ids: Vec<SignalId> = (0..SIGNALS)
        .map(|i| engine.register(&format!("s{i}"), ""))
        .collect();
    let ts: Vec<i64> = (0..CAPACITY as i64).collect();
    let values: Vec<f64> = ts.iter().map(|&t| (t as f64 * 0.01).sin()).collect();
    for &id in &ids {
        engine.append(id, &ts, &values)?;
    }
    Ok((Arc::new(engine), ids, CAPACITY as i64))
}

/// Appends batches of `batch` samples to every signal in turn, split across
/// `threads` threads, for `RUN`. Returns samples appended per second.
fn ingest(batch: usize, threads: usize, with_queries: bool) -> Result<f64, EngineError> {
    let (engine, ids, start) = full_engine()?;
    let stop = Arc::new(AtomicBool::new(false));

    let querier = with_queries.then(|| {
        let engine = Arc::clone(&engine);
        let stop = Arc::clone(&stop);
        let query = Query {
            signals: ids[..48].to_vec(),
            window: Window::Latest { span_ns: 10_000 },
            buckets: 3_200,
        };
        thread::spawn(move || {
            let mut frames = 0u64;
            let mut next = Instant::now();
            while !stop.load(Ordering::Relaxed) {
                if engine.query(&query).is_ok() {
                    frames += 1;
                }
                next += Duration::from_micros(16_667);
                thread::sleep(next.saturating_duration_since(Instant::now()));
            }
            frames
        })
    });

    let started = Instant::now();
    let appenders: Vec<_> = ids
        .chunks(SIGNALS.div_ceil(threads))
        .map(|mine| {
            let engine = Arc::clone(&engine);
            let mine = mine.to_vec();
            thread::spawn(move || -> Result<u64, EngineError> {
                let values = vec![0.5f64; batch];
                let mut t = start;
                let mut appended = 0u64;
                while started.elapsed() < RUN {
                    let ts: Vec<i64> = (t..t + batch as i64).collect();
                    for &id in &mine {
                        engine.append(id, &ts, &values)?;
                    }
                    appended += (batch * mine.len()) as u64;
                    t += batch as i64;
                }
                Ok(appended)
            })
        })
        .collect();

    let mut total = 0u64;
    for appender in appenders {
        total += appender
            .join()
            .map_err(|_| EngineError::InvalidQuery("an appender panicked"))??;
    }
    let seconds = started.elapsed().as_secs_f64();
    stop.store(true, Ordering::Relaxed);
    if let Some(querier) = querier {
        let frames = querier
            .join()
            .map_err(|_| EngineError::InvalidQuery("the querier panicked"))?;
        eprintln!(
            "  (queries answered alongside: {:.0}/s)",
            frames as f64 / seconds
        );
    }
    Ok(total as f64 / seconds)
}

fn main() -> Result<(), EngineError> {
    println!("The aim is 1.0 M samples/s: 1,000 signals at 1 kHz.");
    println!();
    println!("| batch per signal | threads | 60 queries/s alongside | samples/s |");
    println!("|---|---|---|---|");
    for (batch, threads, with_queries) in [
        (1, 1, false),
        (10, 1, false),
        (100, 1, false),
        (10, 4, false),
        (100, 4, false),
        (10, 1, true),
        (10, 4, true),
    ] {
        let rate = ingest(batch, threads, with_queries)?;
        println!(
            "| {batch} | {threads} | {} | {:.1} M |",
            if with_queries { "yes" } else { "no" },
            rate / 1e6
        );
    }
    Ok(())
}
