//! Measures how long a viewport query takes as the window grows.
//!
//! Run with `cargo run --release -p disrupt-engine --example query_bench`.
//!
//! Each row fills an engine with synthetic data, then times the query a plot would
//! send every frame: all signals, the most recent `window` seconds, 2,560 buckets (a
//! full-width plot on a high-density display). A frame at 60 fps has 16.7 ms in total,
//! and the query is only one part of it.
//!
//! A second table times `Engine::read` over the same windows: what measuring a stretch
//! of that length costs, since a reading visits every sample in it.

use std::time::Instant;

use disrupt_engine::synthetic::Synthetic;
use disrupt_engine::{Engine, EngineError, Query, Window};

const SECOND_NS: i64 = 1_000_000_000;
const BUCKETS: u32 = 2_560;
const RUNS: usize = 15;

fn scenario(
    signals: usize,
    rate_hz: f64,
    history_s: i64,
    windows_s: &[i64],
) -> Result<(), EngineError> {
    let capacity = (rate_hz * history_s as f64) as usize;
    let engine = Engine::new(capacity);
    let mut generator = Synthetic::register(&engine, signals, rate_hz, 0);
    generator.advance_to(&engine, history_s * SECOND_NS)?;

    for &window_s in windows_s {
        let query = Query {
            signals: generator.signal_ids().to_vec(),
            window: Window::Latest {
                span_ns: window_s * SECOND_NS,
            },
            buckets: BUCKETS,
        };
        let mut millis: Vec<f64> = Vec::with_capacity(RUNS);
        for _ in 0..RUNS {
            let started = Instant::now();
            let frame = engine.query(&query)?;
            millis.push(started.elapsed().as_secs_f64() * 1e3);
            std::hint::black_box(frame);
        }
        millis.sort_by(f64::total_cmp);
        let samples = signals as f64 * rate_hz * window_s as f64;
        println!(
            "| {signals} | {rate_hz:.0} Hz | {window_s} s | {:.1} M | {:.2} ms |",
            samples / 1e6,
            millis[RUNS / 2]
        );
    }
    Ok(())
}

/// Times a reading of one signal, and of eight (a full plot), over each window.
fn reading(rate_hz: f64, history_s: i64, windows_s: &[i64]) -> Result<(), EngineError> {
    let engine = Engine::new((rate_hz * history_s as f64) as usize);
    let mut generator = Synthetic::register(&engine, 8, rate_hz, 0);
    generator.advance_to(&engine, history_s * SECOND_NS)?;
    let end = history_s * SECOND_NS;

    for &window_s in windows_s {
        for signals in [1, 8] {
            let ids = &generator.signal_ids()[..signals];
            let mut millis: Vec<f64> = Vec::with_capacity(RUNS);
            for _ in 0..RUNS {
                let started = Instant::now();
                let readings = engine.read(ids, end - window_s * SECOND_NS, end)?;
                millis.push(started.elapsed().as_secs_f64() * 1e3);
                std::hint::black_box(readings);
            }
            millis.sort_by(f64::total_cmp);
            let samples = signals as f64 * rate_hz * window_s as f64;
            println!(
                "| {signals} | {rate_hz:.0} Hz | {window_s} s | {:.2} M | {:.2} ms |",
                samples / 1e6,
                millis[RUNS / 2]
            );
        }
    }
    Ok(())
}

fn main() -> Result<(), EngineError> {
    println!("| signals | rate | window | samples in window | median query |");
    println!("|---|---|---|---|---|");
    scenario(24, 1_000.0, 600, &[10, 60, 600])?;
    scenario(24, 10_000.0, 60, &[10, 60])?;
    scenario(4, 1_000.0, 3_600, &[3_600])?;

    println!();
    println!("| signals | rate | stretch read | samples in it | median read |");
    println!("|---|---|---|---|---|");
    reading(1_000.0, 600, &[1, 10, 600])?;
    Ok(())
}
