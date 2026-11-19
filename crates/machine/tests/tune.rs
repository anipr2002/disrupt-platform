//! Tuning a motor's control loop on a machine this app runs, with Disrupt's simulated
//! motor under a real viam-server.

mod simulated;
mod support;

use std::sync::Arc;
use std::time::Duration;

use disrupt_engine::Engine;
use disrupt_engine::step::{self, Speed};
use disrupt_machine::{Gains, MachineError};
use simulated::{Machine, TUNED, positions, true_speeds, until_sampled};

#[tokio::test(flavor = "multi_thread")]
async fn gains_should_be_read_from_the_configuration() {
    let machine = Machine::new(TUNED);
    let connector = machine.run().await;

    assert_eq!(connector.gains("motor1").await, Ok(Some(TUNED)));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_step_should_measure_how_a_tuned_loop_reaches_its_speed() {
    let machine = Machine::sampled(TUNED);
    let connector = machine.run().await;
    until_sampled(&connector).await;

    // Judged against what the motor truly did, not against how well the loop held it.
    // On a busy computer viam-server's loop and the simulation run less often, and the
    // motor itself then wanders off the speed: when this test asked the loop to settle
    // within 3 rpm it passed 9 of 9 runs below load 20 but 60 of 108 above, and the
    // true speed had not settled in 6 of 7 failures checked (`docs/learnings.md`,
    // 2026-11-19).
    //
    // Measured from readings sampled on the machine, the steady error was 0.01 to 0.90
    // rpm from the true one over 20 steps at load 17 to 23, with nothing else running.
    // Beside the other tests here it was 2.0 and 2.6 rpm off in 2 of 30 steps, each one
    // where the simulation stalled and its position then jumped, which a 50 ms speed
    // reads low; so the middle of three steps. Settling is left out: such a stall shows
    // as a dip the motor never had, and 5 of those 20 steps were judged settled
    // differently from the truth.
    let mut steps = Vec::new();
    for _ in 0..3 {
        let run = connector
            .step("motor1", 60.0, Duration::from_secs(2))
            .await
            .expect("the step runs");
        let truth = true_speeds(&connector).await;
        let truly = step::measure(
            &truth,
            60.0,
            run.from_ns,
            run.until_ns,
            step::SAMPLED_WINDOW_NS,
        );
        let off = run
            .measures
            .steady_error
            .zip(truly.steady_error)
            .map_or(f64::INFINITY, |(measured, true_error)| {
                (measured - true_error).abs()
            });
        steps.push((off, run.measures, truly));
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    steps.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (off, measured, truly) = &steps[1];
    assert!(
        measured.rise_ns.is_some() && *off < 1.5,
        "steady error {off} rpm from the motor's: measured {measured:?} against {truly:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_step_should_show_the_motor_at_rest_before_and_after() {
    let machine = Machine::new(TUNED);
    let connector = machine.run().await;

    let run = connector
        .step("motor1", 60.0, Duration::from_secs(1))
        .await
        .expect("the step runs");

    let at_rest = |s: &&disrupt_engine::Sample| s.value.abs() < 1.0;
    let before = run
        .speeds
        .iter()
        .filter(|s| s.t_ns < run.from_ns)
        .filter(at_rest);
    let last = run.speeds.last().expect("speeds");
    assert!(
        before.count() > 0 && last.value.abs() < 1.0,
        "{:?}",
        run.speeds
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn set_gains_should_be_used_by_the_next_step() {
    let machine = Machine::new(TUNED);
    let connector = machine.run().await;
    let weak = Gains {
        p: 0.001,
        i: 0.001,
        d: 0.0,
    };

    connector.set_gains("motor1", weak).await.expect("sets");
    let run = connector
        .step("motor1", 60.0, Duration::from_secs(1))
        .await
        .expect("the step runs");

    // Gains this weak never get near the speed in a second.
    assert_eq!(run.measures.rise_ns, None, "{:?}", run.measures);
    assert_eq!(machine.saved_gains(), Some(weak));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_should_end_a_step_at_once() {
    let machine = Machine::new(TUNED);
    let connector = Arc::new(machine.run().await);
    let stepping = {
        let connector = Arc::clone(&connector);
        tokio::spawn(async move {
            connector
                .step("motor1", 60.0, Duration::from_secs(10))
                .await
        })
    };
    tokio::time::sleep(Duration::from_millis(500)).await;

    connector.stop_all().await.expect("stops");

    let ended = tokio::time::timeout(Duration::from_secs(2), stepping)
        .await
        .expect("the step ends at once")
        .expect("the task finishes");
    assert!(
        matches!(ended, Err(MachineError::Stopped { .. })),
        "{ended:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_step_should_refuse_no_speed() {
    let machine = Machine::new(TUNED);
    let connector = machine.run().await;

    let refused = connector.step("motor1", 0.0, Duration::from_secs(1)).await;

    assert!(matches!(refused, Err(MachineError::InvalidCommand { .. })));
}

#[tokio::test(flavor = "multi_thread")]
async fn auto_tune_should_put_the_gains_it_found_into_the_configuration() {
    let machine = Machine::new(TUNED);
    let connector = machine.run().await;

    let found = connector.auto_tune("motor1").await.expect("tunes");

    assert!(found.p > 0.0 && found.i > 0.0, "{found:?}");
    assert_eq!(machine.saved_gains(), Some(found));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_asked_for_before_a_step_begins_should_end_it() {
    let machine = Machine::new(TUNED);
    let connector = machine.run().await;
    let mark = connector.mark_stops("motor1");

    connector.stop_all().await.expect("stops");
    let ended = connector
        .step_marked(mark, "motor1", 60.0, Duration::from_secs(5))
        .await;

    assert!(
        matches!(ended, Err(MachineError::Stopped { .. })),
        "{ended:?}"
    );
    tokio::time::sleep(Duration::from_millis(500)).await;
    let state = connector
        .do_command("enc1", &serde_json::json!({"state": true}))
        .await
        .expect("the simulated encoder answers");
    let rpm = state["speed_rpm"].as_f64().expect("a speed");
    assert!(rpm.abs() < 1.0, "turning at {rpm} rpm");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_step_should_say_whether_the_motor_was_sampled() {
    let polled = Machine::new(TUNED);
    let sampled = Machine::sampled(TUNED);
    let polled_connector = polled.run().await;
    let sampled_connector = sampled.run().await;
    until_sampled(&sampled_connector).await;

    let polled_run = polled_connector
        .step("motor1", 60.0, Duration::from_secs(1))
        .await
        .expect("the step runs");
    let sampled_run = sampled_connector
        .step("motor1", 60.0, Duration::from_secs(1))
        .await
        .expect("the step runs");

    assert_eq!((polled_run.sampled, sampled_run.sampled), (false, true));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sampled_step_should_be_measured_over_the_window_for_readings_timed_on_the_machine() {
    let machine = Machine::sampled(TUNED);
    let engine = Arc::new(Engine::new(1));
    let connector = machine.run_on(Arc::clone(&engine)).await;
    until_sampled(&connector).await;

    let run = connector
        .step("motor1", 60.0, Duration::from_secs(1))
        .await
        .expect("the step runs");

    // Readings timed on the machine need only outvote whole-tick counting, so their
    // speed is taken over 50 ms. The 200 ms that readings timed by this app need blurs
    // the rise and settling: against the simulated motor's true speed it put settling
    // up to 486 ms off where 50 ms kept within 37 ms (`docs/learnings.md`, 2026-11-18).
    // Positions read later than the step's own speeds were taken are left out.
    let held = |speeds: Vec<Speed>| -> Vec<Speed> {
        speeds
            .into_iter()
            .filter(|s| s.t_ns <= run.until_ns)
            .collect()
    };
    let positions = positions(
        &engine,
        run.from_ns - 200_000_000,
        run.until_ns + 500_000_000,
    );
    let over = |window| held(step::speeds(&positions, window));
    let measured = held(run.speeds.clone());
    assert!(
        measured == over(step::SAMPLED_WINDOW_NS),
        "a sampled step's {} speeds were not taken over 50 ms{}",
        measured.len(),
        if measured == over(step::POLLED_WINDOW_NS) {
            " but over 200 ms"
        } else {
            ""
        }
    );
}
