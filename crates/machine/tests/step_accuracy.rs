//! How closely a step is measured, against the true motion of Disrupt's simulated
//! motor under a real viam-server. In a file of its own, since cargo runs one test file
//! at a time and the other tests of tuning, each with a viam-server of its own, starve
//! the simulation when run beside these.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

mod simulated;
mod support;

use std::sync::Arc;
use std::time::Duration;

use disrupt_engine::step::{self, Measures, Speed};
use disrupt_engine::{Engine, Sample};
use disrupt_machine::{Connector, Gains};
use simulated::{Machine, TUNED, positions, true_positions, true_speeds, until_sampled};

/// How far measured `speeds` are from the `truth`, from `from_ns` to `until_ns`, at
/// each measured speed: the median and the 90th percentile, in revolutions a minute.
fn following_error(speeds: &[Speed], truth: &[Speed], from_ns: i64, until_ns: i64) -> (f64, f64) {
    let mut errors: Vec<f64> = speeds
        .iter()
        .filter(|s| s.t_ns >= from_ns && s.t_ns <= until_ns)
        .filter_map(|s| {
            let at = truth.partition_point(|t| t.t_ns < s.t_ns);
            let true_rpm = truth.get(at)?.value;
            Some((s.value - true_rpm).abs())
        })
        .collect();
    assert!(!errors.is_empty(), "no speeds during the step");
    errors.sort_by(f64::total_cmp);
    (errors[errors.len() / 2], errors[errors.len() * 9 / 10])
}

/// How long the step's rise is compared for: the tuned motor rises in about 500 ms.
/// Over the whole step, most of which is steady, any window does well.
const RISING_NS: i64 = 700_000_000;

/// How many ticks a turn the simulated encoder counts.
const TICKS: f64 = 1000.0;

/// Where the motor truly was at the time of each reading in `read`, as its encoder
/// gives it: in whole ticks, where the simulation last put it at or before that time.
fn truly_at(read: &[Sample], real: &[Sample]) -> Vec<Sample> {
    read.iter()
        .filter_map(|reading| {
            let after = real.partition_point(|r| r.t_ns <= reading.t_ns);
            let last = real.get(after.checked_sub(1)?)?;
            Some(Sample {
                t_ns: reading.t_ns,
                value: (last.value * TICKS).floor() / TICKS,
            })
        })
        .collect()
}

/// Steps a motor three times and gives how far its measured speed was from the speed
/// of its true positions as it rose in each, as [`following_error`] says.
///
/// The truth is the motor's true position at the very times the readings were taken,
/// through the same window, not the simulation's speed. On a busy computer the
/// simulation's 2 ms loop is starved: its position stands still for up to tens of
/// milliseconds and then jumps, while its speed changes smoothly, so the positions an
/// encoder gives do not have that speed, and no measurement of them could. Taken at
/// the readings' times, the truth shares their stalls and their gaps, and differs only
/// where a reading's time or value is wrong, which is what this test is for.
async fn following_errors(connector: &Connector, engine: &Engine) -> Vec<(f64, f64)> {
    let mut errors = Vec::new();
    for _ in 0..3 {
        let run = connector
            .step("motor1", 60.0, Duration::from_secs(2))
            .await
            .expect("the step runs");
        let real = true_positions(connector).await;
        let read = positions(
            engine,
            run.from_ns - 300_000_000,
            run.until_ns + 300_000_000,
        );
        let truth = step::speeds(&truly_at(&read, &real), step::SAMPLED_WINDOW_NS);
        errors.push(following_error(
            &run.speeds,
            &truth,
            run.from_ns,
            run.from_ns + RISING_NS,
        ));
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    errors
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sampled_step_should_follow_the_motors_true_speed_as_it_rises() {
    let machine = Machine::sampled(TUNED);
    let engine = Arc::new(Engine::new(1));
    let connector = machine.run_on(Arc::clone(&engine)).await;
    until_sampled(&connector).await;

    let mut errors = following_errors(&connector, &engine).await;

    // At load averages of 24 to 33 on 8 cores, two copies of this test at once, the
    // middle step's 90th percentile was 0.6 to 1.2 rpm in 16 runs; with the readings'
    // times put 10 ms late it was 2.8 to 3.3 rpm, and 30 ms late 7.6 to 9.2. The
    // middle of three steps, since a busy computer starves the sampler too now and
    // then.
    errors.sort_by(|a, b| a.1.total_cmp(&b.1));
    assert!(
        errors[1].1 < 2.0,
        "off by (median, 90th percentile) {errors:?} rpm"
    );
}

/// Rise and settling in milliseconds, overshoot in percent; `None` when there is none.
fn row(m: &Measures) -> [Option<f64>; 4] {
    #[expect(clippy::cast_precision_loss, reason = "milliseconds")]
    let ms = |ns: Option<i64>| ns.map(|ns| ns as f64 / 1e6);
    [
        ms(m.rise_ns),
        Some(m.overshoot * 100.0),
        ms(m.settling_ns),
        m.steady_error,
    ]
}

/// Measures steps of the simulated motor against its true speed, read by this app and
/// then sampled on the machine, with speed measured over several windows, and prints
/// how far each measure is from the true one. Run with
/// `cargo test --release -p disrupt-machine --test step_accuracy -- --ignored --nocapture`; the
/// numbers are in `docs/learnings.md` (2026-11-18).
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement, not a check"]
async fn measure_step_error_against_the_true_speed() {
    const WINDOWS_MS: [i64; 8] = [10, 20, 30, 50, 75, 100, 150, 200];
    let rounds: usize = std::env::var("ROUNDS")
        .ok()
        .and_then(|r| r.parse().ok())
        .unwrap_or(5);
    let lively = Gains {
        p: 0.3,
        i: 2.0,
        d: 0.0,
    };
    for (label, gains) in [("tuned", TUNED), ("lively", lively)] {
        for sampled in [false, true] {
            let machine = if sampled {
                Machine::sampled(gains)
            } else {
                Machine::new(gains)
            };
            let engine = Arc::new(Engine::new(1));
            let connector = machine.run_on(Arc::clone(&engine)).await;
            if sampled {
                until_sampled(&connector).await;
            }
            for round in 0..rounds {
                let run = connector
                    .step("motor1", 60.0, Duration::from_secs(2))
                    .await
                    .expect("the step runs");
                let truth = true_speeds(&connector).await;
                let truth = step::measure(&truth, 60.0, run.from_ns, run.until_ns, 0);
                let positions = positions(
                    &engine,
                    run.from_ns - 200_000_000,
                    run.until_ns + 500_000_000,
                );
                let t = row(&truth);
                println!(
                    "{label} sampled={sampled} round={round} n={} truth rise={:?} over={:?} settle={:?} steady={:?}",
                    positions.len(),
                    t[0],
                    t[1],
                    t[2],
                    t[3]
                );
                for window_ms in WINDOWS_MS {
                    let window = window_ms * 1_000_000;
                    let speeds = step::speeds(&positions, window);
                    let found = row(&step::measure(
                        &speeds,
                        60.0,
                        run.from_ns,
                        run.until_ns,
                        window,
                    ));
                    let error = |i: usize| match (found[i], t[i]) {
                        (Some(f), Some(t)) => format!("{:+.2}", f - t),
                        (f, t) => format!("{f:?}/{t:?}"),
                    };
                    println!(
                        "  window={window_ms:>3} rise {} over {} settle {} steady {}",
                        error(0),
                        error(1),
                        error(2),
                        error(3)
                    );
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        }
    }
}
