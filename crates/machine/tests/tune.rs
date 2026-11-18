//! Tuning a motor's control loop on a machine this app runs, with Disrupt's simulated
//! motor under a real viam-server.

mod simulated;
mod support;

use std::sync::Arc;
use std::time::Duration;

use disrupt_machine::{Gains, MachineError};
use simulated::{Machine, TUNED, until_sampled};

#[tokio::test(flavor = "multi_thread")]
async fn gains_should_be_read_from_the_configuration() {
    let machine = Machine::new(TUNED);
    let connector = machine.run().await;

    assert_eq!(connector.gains("motor1").await, Ok(Some(TUNED)));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_step_should_measure_how_a_tuned_loop_reaches_its_speed() {
    let machine = Machine::new(TUNED);
    let connector = machine.run().await;

    let run = connector
        .step("motor1", 60.0, Duration::from_secs(2))
        .await
        .expect("the step runs");

    let m = &run.measures;
    for s in &run.speeds {
        eprintln!(
            "{:>6} ms {:8.2}",
            (s.t_ns - run.from_ns) / 1_000_000,
            s.value
        );
    }
    assert!(
        m.rise_ns.is_some()
            && m.settling_ns.is_some()
            && m.steady_error.is_some_and(|e| e.abs() < 3.0),
        "{m:?}"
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
