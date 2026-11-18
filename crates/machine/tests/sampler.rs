//! Disrupt's sampler (`modules/robot`, model `disrupt:robot:sampler`) reading a
//! simulated motor on the machine, through a real viam-server, and the connector
//! putting what it read in the engine.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

#[path = "support/mod.rs"]
mod support;

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use disrupt_engine::Engine;
use disrupt_machine::{Command, Connector, State};
use support::{FakeMachine, eventually};

const SOON: Duration = Duration::from_secs(15);

/// A fake board, an encoded `gpio` motor on it and the simulated motor under it.
const MOTOR: &str = r#"[
    { "name": "board1", "api": "rdk:component:board", "model": "rdk:builtin:fake" },
    { "name": "enc1", "api": "rdk:component:encoder", "model": "disrupt:sim:encoder",
      "attributes": { "board": "board1", "pins": { "dir": "11", "pwm": "13" },
        "ticks_per_rotation": 1000, "max_rpm": 120, "time_constant_ms": 80 },
      "depends_on": ["board1"] },
    { "name": "motor1", "api": "rdk:component:motor", "model": "rdk:builtin:gpio",
      "attributes": { "board": "board1", "pins": { "dir": "11", "pwm": "13" },
        "encoder": "enc1", "ticks_per_rotation": 1000, "max_rpm": 120 },
      "depends_on": ["board1", "enc1"] },
    { "name": "sensor1", "api": "rdk:component:sensor", "model": "rdk:builtin:fake" }
]"#;

/// The sampler reading the motor, its encoder and the sensor 1,000 times a second.
const SAMPLER: &str = r#"[
    { "name": "sampler", "api": "rdk:service:generic", "model": "disrupt:robot:sampler",
      "attributes": { "components": ["motor1", "enc1", "sensor1"], "rate_hz": 1000 } }
]"#;

fn now_ns() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("after 1970")
            .as_nanos(),
    )
    .expect("fits until 2262")
}

async fn sampled(machine: &FakeMachine) -> (Arc<Engine>, Connector) {
    let engine = Arc::new(Engine::new(1));
    let connector = Connector::new(Arc::clone(&engine), Duration::from_secs(60));
    connector.connect(&machine.address, None);
    assert!(
        eventually(SOON, || {
            let status = connector.status();
            status.state == State::Connected && status.sampling.is_some()
        })
        .await,
        "status is {:?}",
        connector.status()
    );
    (engine, connector)
}

/// The times of the samples of `name` kept over the last `seconds`.
fn recent_times(engine: &Engine, name: &str, seconds: f64) -> Vec<i64> {
    let Some(meta) = engine.catalog().into_iter().find(|s| s.name == name) else {
        return Vec::new();
    };
    let now = now_ns();
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a few seconds in nanoseconds"
    )]
    let since = now - (seconds * 1e9) as i64;
    engine
        .samples_between(meta.id, since, now, 1_000_000)
        .expect("a known signal")
        .iter()
        .map(|s| s.t_ns)
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sampler_on_the_machine_should_be_found_with_what_it_reads() {
    let machine = FakeMachine::start_with_module_and_services(SAMPLER, MOTOR);

    let (_engine, connector) = sampled(&machine).await;

    let sampling = connector.status().sampling.expect("found");
    assert_eq!(
        (
            sampling.service.as_str(),
            sampling.components,
            sampling.rate_hz
        ),
        (
            "sampler",
            vec!["motor1".to_owned(), "enc1".to_owned(), "sensor1".to_owned()],
            1000
        )
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sampled_signal_should_hold_a_sample_for_each_read_on_the_machine() {
    let machine = FakeMachine::start_with_module_and_services(SAMPLER, MOTOR);
    let (engine, _connector) = sampled(&machine).await;

    // A second's worth, once the sampler's samples are flowing.
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    let times = recent_times(&engine, "enc1/position", 1.0);

    // This app's own readers take 50 a second; the sampler 1,000, less what a busy
    // test machine delays.
    assert!(times.len() > 600, "{} samples in a second", times.len());
}

#[tokio::test(flavor = "multi_thread")]
async fn sampled_times_should_be_the_machines_spaced_as_it_read_them() {
    let machine = FakeMachine::start_with_module_and_services(SAMPLER, MOTOR);
    let (engine, _connector) = sampled(&machine).await;
    tokio::time::sleep(Duration::from_millis(2_500)).await;

    let times = recent_times(&engine, "enc1/position", 1.0);
    let mut gaps: Vec<i64> = times.windows(2).map(|w| w[1] - w[0]).collect();
    gaps.sort_unstable();

    // Read every millisecond on the machine: the middle gap is a millisecond, not the
    // 20 ms of this app's own readers, and not batches of 50 ms stamped together.
    let middle = gaps[gaps.len() / 2];
    assert!(
        (800_000..1_200_000).contains(&middle),
        "the middle gap is {middle} ns"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sampled_signal_should_carry_the_name_and_unit_this_app_gives_it() {
    let machine = FakeMachine::start_with_module_and_services(SAMPLER, MOTOR);
    let (engine, _connector) = sampled(&machine).await;
    let unit_of = |name: &str| {
        engine
            .catalog()
            .into_iter()
            .find(|s| s.name == name)
            .map(|s| s.unit)
    };

    assert!(
        eventually(SOON, || unit_of("enc1/position").is_some()
            && unit_of("motor1/position").is_some())
        .await
    );
    assert_eq!(
        (unit_of("enc1/position"), unit_of("motor1/position")),
        (Some("ticks".to_owned()), Some("rev".to_owned()))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sampled_motor_should_still_be_moved_and_show_it() {
    let machine = FakeMachine::start_with_module_and_services(SAMPLER, MOTOR);
    let (engine, connector) = sampled(&machine).await;

    connector
        .command("motor1", &Command::MotorPower { power: 0.5 })
        .await
        .expect("the motor answers");

    let newest = |name: &str| {
        let meta = engine.catalog().into_iter().find(|s| s.name == name)?;
        engine.latest_of(meta.id)?;
        engine
            .read(&[meta.id], 0, i64::MAX)
            .ok()?
            .remove(0)
            .at_end
            .map(|s| s.value)
    };
    assert!(eventually(SOON, || newest("motor1/power") == Some(0.5)).await);
    connector.stop_all().await.expect("stopped");
}

#[tokio::test(flavor = "multi_thread")]
async fn this_app_should_read_the_components_again_once_the_sampler_is_taken_out() {
    let mut machine = FakeMachine::start_with_module_and_services(SAMPLER, MOTOR);
    let (engine, connector) = sampled(&machine).await;

    machine.configure_services("[]", MOTOR);

    assert!(
        eventually(SOON, || connector.status().sampling.is_none()).await,
        "status is {:?}",
        connector.status()
    );
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let times = recent_times(&engine, "enc1/position", 1.0);
    assert!(
        (20..200).contains(&times.len()),
        "{} samples in a second",
        times.len()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_sampler_reads_should_follow_its_configuration_as_it_changes() {
    let only_the_sensor = r#"[
    { "name": "sampler", "api": "rdk:service:generic", "model": "disrupt:robot:sampler",
      "attributes": { "components": ["sensor1"], "rate_hz": 1000 } }
]"#;
    let mut machine = FakeMachine::start_with_module_and_services(only_the_sensor, MOTOR);
    let (engine, connector) = sampled(&machine).await;
    tokio::time::sleep(Duration::from_millis(500)).await;

    machine.configure_services(SAMPLER, MOTOR);

    assert!(
        eventually(SOON, || connector
            .status()
            .sampling
            .is_some_and(|s| s.components.len() == 3))
        .await,
        "status is {:?}",
        connector.status()
    );
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    let times = recent_times(&engine, "enc1/position", 1.0);
    // This app reads 50 a second itself; the sampler far more, though fewer than its
    // 1,000 when the computer is busy (443 at a load average of 67).
    assert!(times.len() > 200, "{} samples in a second", times.len());
}

/// A sensor that reads the machine's clock, and the sampler reading it.
const CLOCK: &str = r#"[
    { "name": "clock1", "api": "rdk:component:sensor", "model": "disrupt:sim:clock" }
]"#;
const CLOCK_SAMPLER: &str = r#"[
    { "name": "sampler", "api": "rdk:service:generic", "model": "disrupt:robot:sampler",
      "attributes": { "components": ["clock1"], "rate_hz": 1000 } }
]"#;

/// How far the times of the last two seconds of `clock1/unix_ms` are from when each
/// value was true, which the value itself says, on a machine on this computer: the
/// mean, the root mean square, the 99th percentile and the worst, in milliseconds,
/// and how many samples there were.
fn clock_error_ms(engine: &Engine) -> (f64, f64, f64, f64, usize) {
    let meta = engine
        .catalog()
        .into_iter()
        .find(|s| s.name == "clock1/unix_ms")
        .expect("read");
    let now = now_ns();
    let samples = engine
        .samples_between(meta.id, now - 2_000_000_000, now, 1_000_000)
        .expect("known");
    #[expect(clippy::cast_precision_loss, reason = "a difference of milliseconds")]
    let mut errors: Vec<f64> = samples
        .iter()
        .map(|s| s.t_ns as f64 / 1e6 - s.value)
        .collect();
    #[expect(clippy::cast_precision_loss, reason = "a few thousand samples")]
    let n = errors.len() as f64;
    let mean = errors.iter().sum::<f64>() / n;
    let rms = (errors.iter().map(|e| e * e).sum::<f64>() / n).sqrt();
    errors.sort_by(|a, b| a.abs().total_cmp(&b.abs()));
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "an index into the samples"
    )]
    let p99 = errors[((n * 0.99) as usize).min(errors.len() - 1)].abs();
    let worst = errors.last().map_or(0.0, |e| e.abs());
    (mean, rms, p99, worst, errors.len())
}

/// Measures how wrong sample times are with and without the sampler, against a sensor
/// that reads the machine's clock. Run with
/// `cargo test -p disrupt-machine --test sampler -- --ignored --nocapture`; the
/// numbers are in `docs/learnings.md` (2026-11-18).
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement, not a check"]
async fn measure_timing_error_with_and_without_the_sampler() {
    for round in 0..3 {
        let polled = FakeMachine::start_with_module(CLOCK);
        let engine = Arc::new(Engine::new(1));
        let connector = Connector::new(Arc::clone(&engine), Duration::from_secs(60));
        connector.connect(&polled.address, None);
        assert!(
            eventually(SOON, || connector
                .status()
                .resources
                .iter()
                .any(|r| r.name == "clock1"))
            .await
        );
        tokio::time::sleep(Duration::from_millis(3_000)).await;
        let (mean, rms, p99, worst, n) = clock_error_ms(&engine);
        println!(
            "round {round}, read by this app: {n} samples in 2 s, error mean {mean:.3} ms, rms {rms:.3}, p99 {p99:.3}, worst {worst:.3}"
        );
        drop(connector);
        drop(polled);

        let machine = FakeMachine::start_with_module_and_services(CLOCK_SAMPLER, CLOCK);
        let (engine, _connector) = sampled(&machine).await;
        tokio::time::sleep(Duration::from_millis(3_000)).await;
        let (mean, rms, p99, worst, n) = clock_error_ms(&engine);
        println!(
            "round {round}, sampled on the machine: {n} samples in 2 s, error mean {mean:.3} ms, rms {rms:.3}, p99 {p99:.3}, worst {worst:.3}"
        );
    }
}
