//! A plain connection to a real viam-server with fake components.

mod support;

use std::time::{Duration, Instant};

use disrupt_machine::{ApiKey, Client, MachineError};
use support::{COMPONENTS, FakeMachine};

const TIMEOUT: Duration = Duration::from_secs(5);

#[tokio::test(flavor = "multi_thread")]
async fn resource_names_should_list_every_component() {
    let machine = FakeMachine::start(COMPONENTS);
    let client = Client::dial(&machine.address, TIMEOUT)
        .await
        .expect("dials");

    let names: Vec<String> = client
        .resource_names()
        .await
        .expect("lists resources")
        .into_iter()
        .filter(|r| r.api.starts_with("rdk:component:"))
        .map(|r| r.name)
        .collect();

    assert_eq!(
        names,
        // In order of kind (`motor` before `movement_sensor`), then name.
        [
            "arm1", "cam1", "encoder1", "gantry1", "ctl1", "motor1", "imu1", "power1", "sensor1",
            "servo1", "switch1"
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn dial_should_fail_when_nothing_is_listening() {
    let error = Client::dial("localhost:1", TIMEOUT).await.err();

    assert!(
        error.is_some_and(|e| e.to_string().contains("localhost:1")),
        "the error should name the address"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn start_session_should_give_a_heartbeat_window() {
    let machine = FakeMachine::start(COMPONENTS);
    let mut client = Client::dial(&machine.address, TIMEOUT)
        .await
        .expect("dials");

    let window = client.start_session("").await.expect("starts a session");

    assert!(window > Duration::ZERO, "window was {window:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_all_should_stop_a_running_motor() {
    let machine = FakeMachine::start(COMPONENTS);
    let client = Client::dial(&machine.address, TIMEOUT)
        .await
        .expect("dials");
    client
        .set_motor_power("motor1", 0.5)
        .await
        .expect("runs the motor");
    assert!(client.motor_is_moving("motor1").await.expect("asks"));

    client.stop_all().await.expect("stops everything");

    assert!(!client.motor_is_moving("motor1").await.expect("asks"));
}

/// The safety net the plan relies on: if this app goes quiet, viam-server stops what
/// the app set moving. Viam's documentation gives two different delays, so this
/// measures it.
#[tokio::test(flavor = "multi_thread")]
async fn a_motor_started_in_a_session_should_stop_once_heartbeats_stop() {
    let machine = FakeMachine::start(COMPONENTS);
    let mut quiet = Client::dial(&machine.address, TIMEOUT)
        .await
        .expect("dials");
    let window = quiet.start_session("").await.expect("starts a session");
    let watcher = Client::dial(&machine.address, TIMEOUT)
        .await
        .expect("dials");

    quiet
        .set_motor_power("motor1", 0.5)
        .await
        .expect("runs the motor");
    let silent_from = Instant::now();
    let mut stopped_after = None;
    while silent_from.elapsed() < window * 3 + Duration::from_secs(2) {
        if !watcher.motor_is_moving("motor1").await.expect("asks") {
            stopped_after = Some(silent_from.elapsed());
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    eprintln!("heartbeat window {window:?}; motor stopped after {stopped_after:?}");
    assert!(stopped_after.is_some(), "the motor was still running");
}

#[tokio::test(flavor = "multi_thread")]
async fn heartbeats_should_keep_a_motor_running() {
    let machine = FakeMachine::start(COMPONENTS);
    let mut client = Client::dial(&machine.address, TIMEOUT)
        .await
        .expect("dials");
    let window = client.start_session("").await.expect("starts a session");
    client
        .set_motor_power("motor1", 0.5)
        .await
        .expect("runs the motor");

    let until = Instant::now() + window * 3;
    while Instant::now() < until {
        client.heartbeat().await.expect("beats");
        tokio::time::sleep(window / 5).await;
    }

    assert!(client.motor_is_moving("motor1").await.expect("asks"));
}

fn key(secret: &str) -> ApiKey {
    ApiKey {
        id: "key-id-1".to_owned(),
        key: secret.to_owned(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_should_present_an_api_key_the_machine_accepts() {
    let machine = FakeMachine::start_with_key(COMPONENTS, "key-id-1", "s3cret");
    let client = Client::connect(&machine.address, Some(&key("s3cret")), TIMEOUT)
        .await
        .expect("connects with the key");

    let names = client.resource_names().await;

    assert!(names.is_ok_and(|names| !names.is_empty()));
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_should_say_the_machine_refused_a_wrong_key() {
    let machine = FakeMachine::start_with_key(COMPONENTS, "key-id-1", "s3cret");

    let error = Client::connect(&machine.address, Some(&key("wrong")), TIMEOUT)
        .await
        .err();

    assert_eq!(
        error,
        Some(MachineError::KeyRefused {
            address: machine.address.clone()
        })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn calls_should_say_the_machine_needs_a_key_when_none_was_given() {
    let machine = FakeMachine::start_with_key(COMPONENTS, "key-id-1", "s3cret");
    let client = Client::dial(&machine.address, TIMEOUT)
        .await
        .expect("dials");

    let error = client.resource_names().await.err();

    assert_eq!(
        error,
        Some(MachineError::NeedsKey {
            address: machine.address.clone()
        })
    );
}
