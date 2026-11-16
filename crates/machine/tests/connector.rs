//! The connector against a real viam-server with fake components.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

mod support;

use std::sync::Arc;
use std::time::Duration;

use disrupt_engine::{Engine, SignalMeta};
use disrupt_machine::{
    ApiKey, Client, Connector, KeyProblem, MachineError, READS_PER_SECOND, State,
};
use support::{COMPONENTS, FakeMachine, eventually};

const SOON: Duration = Duration::from_secs(10);

fn connected(machine: &FakeMachine) -> (Arc<Engine>, Connector) {
    let engine = Arc::new(Engine::new(1));
    let connector = Connector::new(Arc::clone(&engine), Duration::from_secs(60));
    connector.connect(&machine.address, None);
    (engine, connector)
}

fn signal(engine: &Engine, source: &str, name: &str) -> Option<SignalMeta> {
    engine
        .catalog()
        .into_iter()
        .find(|s| s.source == source && s.name == name)
}

/// How many samples `name` holds, and its newest value.
fn samples(engine: &Engine, source: &str, name: &str) -> (u64, Option<f64>) {
    let Some(meta) = signal(engine, source, name) else {
        return (0, None);
    };
    let reading = engine
        .read(&[meta.id], 0, i64::MAX)
        .expect("a known signal")
        .remove(0);
    (
        reading.summary.map_or(0, |s| s.count),
        reading.at_end.map(|s| s.value),
    )
}

async fn wait_for(connector: &Connector, state: State) {
    assert!(
        eventually(SOON, || connector.status().state == state).await,
        "expected {state:?}, status is {:?}",
        connector.status()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_should_list_what_is_on_the_machine() {
    let machine = FakeMachine::start(COMPONENTS);
    let (_engine, connector) = connected(&machine);

    wait_for(&connector, State::Connected).await;

    let status = connector.status();
    let components: Vec<(&str, bool)> = status
        .resources
        .iter()
        .filter(|r| r.api.starts_with("rdk:component:"))
        .map(|r| (r.name.as_str(), r.plotted))
        .collect();
    assert_eq!(
        components,
        [
            ("arm1", true),
            ("cam1", false),
            ("encoder1", true),
            ("gantry1", true),
            ("ctl1", true),
            ("motor1", true),
            ("imu1", true),
            ("power1", true),
            ("sensor1", true),
            ("servo1", true),
            ("switch1", true)
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_should_keep_a_session() {
    let machine = FakeMachine::start(COMPONENTS);
    let (_engine, connector) = connected(&machine);

    wait_for(&connector, State::Connected).await;

    assert!(connector.status().session);
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_should_feed_a_sensors_readings_into_the_engine() {
    let machine = FakeMachine::start(COMPONENTS);
    let (engine, connector) = connected(&machine);
    wait_for(&connector, State::Connected).await;

    let fed = eventually(SOON, || {
        samples(&engine, &machine.address, "sensor1/a").0 >= 5
    })
    .await;

    assert!(fed && samples(&engine, &machine.address, "sensor1/a").1 == Some(1.0));
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_should_name_nested_readings_by_path_with_their_unit() {
    let machine = FakeMachine::start(COMPONENTS);
    let (engine, connector) = connected(&machine);
    wait_for(&connector, State::Connected).await;

    let found = eventually(SOON, || {
        signal(&engine, &machine.address, "imu1/linear_velocity/y").is_some()
    })
    .await;

    assert!(found);
    assert_eq!(
        signal(&engine, &machine.address, "imu1/linear_velocity/y").map(|s| s.unit),
        Some("m/s".to_owned())
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_should_read_every_kind_it_knows() {
    let machine = FakeMachine::start(COMPONENTS);
    let (engine, connector) = connected(&machine);
    wait_for(&connector, State::Connected).await;
    let wanted = [
        "arm1/joint0",
        "arm1/end/x",
        "encoder1/position",
        "gantry1/axis0",
        "switch1/position",
        "ctl1/AbsoluteX",
        "imu1/compass",
        "motor1/power",
        "power1/volts",
        "sensor1/a",
        "servo1/position",
    ];

    let all = eventually(SOON, || {
        wanted
            .iter()
            .all(|name| signal(&engine, &machine.address, name).is_some())
    })
    .await;

    assert!(all, "catalog: {:?}", engine.catalog());
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_should_read_no_faster_than_its_limit() {
    let machine = FakeMachine::start(COMPONENTS);
    let (engine, connector) = connected(&machine);
    wait_for(&connector, State::Connected).await;
    assert!(
        eventually(SOON, || samples(&engine, &machine.address, "sensor1/a").0
            > 0)
        .await
    );
    let before = samples(&engine, &machine.address, "sensor1/a").0;

    tokio::time::sleep(Duration::from_secs(2)).await;

    let per_second = (samples(&engine, &machine.address, "sensor1/a").0 - before) as f64 / 2.0;
    assert!(
        (READS_PER_SECOND * 0.5..=READS_PER_SECOND * 1.1).contains(&per_second),
        "{per_second} reads a second"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_should_keep_trying_an_address_where_nothing_answers() {
    let engine = Arc::new(Engine::new(1));
    let connector = Connector::new(engine, Duration::from_secs(1));

    connector.connect("localhost:1", None);

    assert!(
        eventually(SOON, || connector.status().problem.is_some()).await,
        "no problem reported"
    );
    let status = connector.status();
    assert_eq!(
        (status.state, status.address.as_deref()),
        (State::Connecting, Some("localhost:1"))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn losing_the_machine_should_leave_a_gap_and_try_again() {
    let mut machine = FakeMachine::start(COMPONENTS);
    let (engine, connector) = connected(&machine);
    wait_for(&connector, State::Connected).await;
    assert!(
        eventually(SOON, || samples(&engine, &machine.address, "sensor1/a").0
            > 0)
        .await
    );

    machine.kill();

    wait_for(&connector, State::Reconnecting).await;
    let newest = samples(&engine, &machine.address, "sensor1/a").1;
    assert!(
        newest.is_some_and(f64::is_nan),
        "newest sample was {newest:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_machine_that_comes_back_should_carry_on_the_same_signals() {
    let mut machine = FakeMachine::start(COMPONENTS);
    let (engine, connector) = connected(&machine);
    wait_for(&connector, State::Connected).await;
    assert!(
        eventually(SOON, || samples(&engine, &machine.address, "sensor1/a").0
            > 0)
        .await
    );
    machine.kill();
    wait_for(&connector, State::Reconnecting).await;

    machine.resume();

    wait_for(&connector, State::Connected).await;
    assert!(
        eventually(SOON, || samples(&engine, &machine.address, "sensor1/a").1
            == Some(1.0))
        .await
    );
    let copies = engine
        .catalog()
        .iter()
        .filter(|s| s.name == "sensor1/a")
        .count();
    assert_eq!(copies, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn disconnect_should_stop_reading_and_leave_a_gap() {
    let machine = FakeMachine::start(COMPONENTS);
    let (engine, connector) = connected(&machine);
    wait_for(&connector, State::Connected).await;
    assert!(
        eventually(SOON, || samples(&engine, &machine.address, "sensor1/a").0
            > 0)
        .await
    );

    connector.disconnect();
    let after = samples(&engine, &machine.address, "sensor1/a");
    tokio::time::sleep(Duration::from_millis(300)).await;

    assert_eq!(connector.status().state, State::Idle);
    assert!(
        after.1.is_some_and(f64::is_nan),
        "newest sample was {:?}",
        after.1
    );
    assert_eq!(samples(&engine, &machine.address, "sensor1/a").0, after.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_should_notice_a_component_added_while_connected() {
    let machine = FakeMachine::start(
        r#"[{ "name": "sensor1", "api": "rdk:component:sensor", "model": "rdk:builtin:fake" }]"#,
    );
    let (engine, connector) = connected(&machine);
    wait_for(&connector, State::Connected).await;

    machine.configure(
        r#"[{ "name": "sensor1", "api": "rdk:component:sensor", "model": "rdk:builtin:fake" },
            { "name": "sensor2", "api": "rdk:component:sensor", "model": "rdk:builtin:fake" }]"#,
    );

    assert!(
        eventually(Duration::from_secs(20), || {
            signal(&engine, &machine.address, "sensor2/a").is_some()
        })
        .await,
        "status: {:?}",
        connector.status()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_all_should_stop_the_connected_machine() {
    let machine = FakeMachine::start(COMPONENTS);
    let (_engine, connector) = connected(&machine);
    wait_for(&connector, State::Connected).await;
    let other = Client::dial(&machine.address, SOON).await.expect("dials");
    other
        .set_motor_power("motor1", 0.5)
        .await
        .expect("runs the motor");

    connector.stop_all().await.expect("stops");

    assert!(!other.motor_is_moving("motor1").await.expect("asks"));
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_all_should_refuse_when_not_connected() {
    let connector = Connector::new(Arc::new(Engine::new(1)), Duration::from_secs(1));

    assert_eq!(connector.stop_all().await, Err(MachineError::NotConnected));
}

/// Every call carrying the session id counts as a heartbeat, so a machine with
/// nothing to read is the case where the heartbeats alone keep the session alive.
#[tokio::test(flavor = "multi_thread")]
async fn connect_should_keep_its_session_alive_when_there_is_nothing_to_read() {
    let machine = FakeMachine::start(
        r#"[{ "name": "cam1", "api": "rdk:component:camera", "model": "rdk:builtin:fake" }]"#,
    );
    let (_engine, connector) = connected(&machine);
    wait_for(&connector, State::Connected).await;
    let other = Client::dial(&machine.address, SOON).await.expect("dials");

    // Twice the heartbeat window, checked often enough to see a lapse.
    let mut lapsed = false;
    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(125)).await;
        lapsed |= other.sessions().await.expect("lists sessions").is_empty();
    }

    assert!(!lapsed, "the session lapsed");
}

fn key(secret: &str) -> ApiKey {
    ApiKey {
        id: "key-id-1".to_owned(),
        key: secret.to_owned(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_should_read_a_machine_that_wants_a_key_when_given_one() {
    let machine = FakeMachine::start_with_key(COMPONENTS, "key-id-1", "s3cret");
    let engine = Arc::new(Engine::new(1));
    let connector = Connector::new(Arc::clone(&engine), Duration::from_secs(60));

    connector.connect(&machine.address, Some(key("s3cret")));

    wait_for(&connector, State::Connected).await;
    assert!(
        eventually(SOON, || samples(&engine, &machine.address, "sensor1/a").0
            > 0)
        .await
    );
    assert_eq!(connector.status().key_id.as_deref(), Some("key-id-1"));
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_should_say_a_key_is_needed_when_none_was_given() {
    let machine = FakeMachine::start_with_key(COMPONENTS, "key-id-1", "s3cret");
    let (_engine, connector) = connected(&machine);

    assert!(
        eventually(SOON, || connector.status().problem.is_some()).await,
        "no problem reported"
    );
    assert_eq!(
        connector.status().problem,
        Some(format!("{} needs an API key", machine.address))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_should_mark_a_missing_key_as_needed() {
    let machine = FakeMachine::start_with_key(COMPONENTS, "key-id-1", "s3cret");
    let (_engine, connector) = connected(&machine);

    assert!(
        eventually(SOON, || connector.status().key_problem
            == Some(KeyProblem::Needed))
        .await,
        "key problem was {:?}",
        connector.status().key_problem
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_should_mark_a_wrong_key_as_refused() {
    let machine = FakeMachine::start_with_key(COMPONENTS, "key-id-1", "s3cret");
    let engine = Arc::new(Engine::new(1));
    let connector = Connector::new(Arc::clone(&engine), Duration::from_secs(60));

    connector.connect(&machine.address, Some(key("wrong")));

    assert!(
        eventually(SOON, || connector.status().key_problem
            == Some(KeyProblem::Refused))
        .await,
        "key problem was {:?}",
        connector.status().key_problem
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_should_clear_the_key_problem_once_the_right_key_is_given() {
    let machine = FakeMachine::start_with_key(COMPONENTS, "key-id-1", "s3cret");
    let engine = Arc::new(Engine::new(1));
    let connector = Connector::new(Arc::clone(&engine), Duration::from_secs(60));
    connector.connect(&machine.address, Some(key("wrong")));
    assert!(eventually(SOON, || connector.status().key_problem.is_some()).await);

    connector.connect(&machine.address, Some(key("s3cret")));

    wait_for(&connector, State::Connected).await;
    assert_eq!(connector.status().key_problem, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_should_not_call_an_unreachable_machine_a_key_problem() {
    let engine = Arc::new(Engine::new(1));
    let connector = Connector::new(Arc::clone(&engine), Duration::from_secs(60));

    connector.connect("127.0.0.1:1", None);

    assert!(eventually(SOON, || connector.status().problem.is_some()).await);
    assert_eq!(connector.status().key_problem, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_should_present_the_last_key_given_for_an_address_again() {
    let machine = FakeMachine::start_with_key(COMPONENTS, "key-id-1", "s3cret");
    let engine = Arc::new(Engine::new(1));
    let connector = Connector::new(Arc::clone(&engine), Duration::from_secs(60));
    connector.connect(&machine.address, Some(key("s3cret")));
    wait_for(&connector, State::Connected).await;
    connector.disconnect();

    connector.connect(&machine.address, None);

    wait_for(&connector, State::Connected).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn status_should_never_carry_the_key_itself() {
    let machine = FakeMachine::start_with_key(COMPONENTS, "key-id-1", "s3cret");
    let engine = Arc::new(Engine::new(1));
    let connector = Connector::new(Arc::clone(&engine), Duration::from_secs(60));

    connector.connect(&machine.address, Some(key("s3cret")));
    wait_for(&connector, State::Connected).await;

    assert!(!format!("{:?}", connector.status()).contains("s3cret"));
}
