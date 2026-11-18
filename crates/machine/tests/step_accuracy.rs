//! How closely a step is measured, against the true speed of Disrupt's simulated motor
//! under a real viam-server. In a file of its own, since cargo runs one test file at a
//! time and the other tests of tuning, each with a viam-server of its own, starve the
//! simulation when run beside these.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

mod simulated;
mod support;

use std::sync::Arc;
use std::time::Duration;

use disrupt_engine::Engine;
use disrupt_engine::step::{self, Measures};
use disrupt_machine::Gains;
use simulated::{Machine, TUNED, true_speeds, until_sampled};

#[tokio::test(flavor = "multi_thread")]
async fn a_sampled_step_should_measure_the_rise_close_to_the_motors_true_one() {
    let machine = Machine::sampled(TUNED);
    let connector = machine.run().await;
    until_sampled(&connector).await;

    // Three steps, since a busy computer starves the simulation now and then: over 48
    // steps the error was 8 ms in the middle and 16 ms nine times in ten, and at a load
    // average of 23 all three were 28 to 30 ms off. Read by this app instead, the
    // middle error was 37 ms.
    let mut errors_ms = Vec::new();
    for _ in 0..3 {
        let run = connector
            .step("motor1", 60.0, Duration::from_secs(2))
            .await
            .expect("the step runs");
        let truth = step::measure(
            &true_speeds(&connector).await,
            60.0,
            run.from_ns,
            run.until_ns,
            0,
        );
        let (Some(found), Some(true_rise)) = (run.measures.rise_ns, truth.rise_ns) else {
            panic!("no rise: measured {:?}, true {truth:?}", run.measures);
        };
        #[expect(clippy::cast_precision_loss, reason = "milliseconds")]
        errors_ms.push((found - true_rise).abs() as f64 / 1e6);
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    errors_ms.sort_by(f64::total_cmp);
    assert!(errors_ms[1] < 40.0, "rise off by {errors_ms:?} ms");
}

/// The motor's position, in revolutions, as the engine holds it, from `t0_ns` to `t1_ns`.
fn positions(engine: &Engine, t0_ns: i64, t1_ns: i64) -> Vec<disrupt_engine::Sample> {
    let id = engine
        .catalog()
        .into_iter()
        .find(|s| s.name == "motor1/position")
        .expect("read")
        .id;
    engine
        .samples_between(id, t0_ns, t1_ns, 1_000_000)
        .expect("known")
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
