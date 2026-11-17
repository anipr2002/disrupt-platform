//! How each part of a real viam-server stands, as the connector reads it: parts that
//! cannot be built, modules that will not start, and modules that crash once running.

mod support;

use std::sync::Arc;
use std::time::Duration;

use disrupt_engine::Engine;
use disrupt_machine::{
    Change, Connector, ModuleHealth, ModuleState, PartHealth, PartState, State, Subject,
};
use support::{FakeMachine, eventually, robot_module};

const SOON: Duration = Duration::from_secs(20);

/// A sensor that works, and a motor whose encoder is not in the configuration.
const BROKEN: &str = r#"[
    { "name": "sensor1", "api": "rdk:component:sensor", "model": "rdk:builtin:fake" },
    { "name": "motor1", "api": "rdk:component:motor", "model": "rdk:builtin:fake",
      "attributes": { "encoder": "encoder1", "ticks_per_rotation": 1 } }
]"#;

/// The same, with the encoder put in.
const FIXED: &str = r#"[
    { "name": "sensor1", "api": "rdk:component:sensor", "model": "rdk:builtin:fake" },
    { "name": "encoder1", "api": "rdk:component:encoder", "model": "rdk:builtin:fake" },
    { "name": "motor1", "api": "rdk:component:motor", "model": "rdk:builtin:fake",
      "attributes": { "encoder": "encoder1", "ticks_per_rotation": 1 } }
]"#;

async fn connected(machine: &FakeMachine) -> Connector {
    let connector = Connector::new(Arc::new(Engine::new(1)), Duration::from_secs(10));
    connector.connect(&machine.address, None);
    assert!(
        eventually(SOON, || connector.status().state == State::Connected).await,
        "status is {:?}",
        connector.status()
    );
    connector
}

fn part(connector: &Connector, name: &str) -> Option<PartHealth> {
    connector
        .status()
        .health?
        .parts
        .into_iter()
        .find(|p| p.name.name == name)
}

fn module(connector: &Connector, name: &str) -> Option<ModuleHealth> {
    connector
        .status()
        .health?
        .modules
        .into_iter()
        .find(|m| m.name == name)
}

fn changes_of(connector: &Connector, name: &str) -> Vec<Change> {
    connector
        .health_changes(i64::MIN, i64::MAX, usize::MAX)
        .0
        .into_iter()
        .filter(|c| match &c.subject {
            Subject::Part(part) => part.name == name,
            Subject::Module(module) => module == name,
        })
        .map(|c| c.change)
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_part_that_cannot_be_built_should_be_unhealthy_with_why() {
    let machine = FakeMachine::start(BROKEN);
    let connector = connected(&machine).await;

    assert!(
        eventually(SOON, || part(&connector, "motor1")
            .is_some_and(|p| p.state == PartState::Unhealthy))
        .await,
        "health {:?}",
        connector.status().health
    );

    let motor = part(&connector, "motor1").expect("listed");
    assert!(
        motor
            .error
            .as_deref()
            .is_some_and(|e| e.contains("encoder1")),
        "{motor:?}"
    );
    assert_eq!(
        part(&connector, "sensor1").map(|p| p.state),
        Some(PartState::Ready)
    );
    // viam-server leaves a part it could not build out of the machine's resources.
    assert!(
        !connector
            .status()
            .resources
            .iter()
            .any(|r| r.name == "motor1")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_part_fixed_in_its_configuration_should_recover_and_both_changes_be_kept() {
    let machine = FakeMachine::start(BROKEN);
    let connector = connected(&machine).await;
    assert!(
        eventually(SOON, || part(&connector, "motor1")
            .is_some_and(|p| p.state == PartState::Unhealthy))
        .await
    );

    machine.configure(FIXED);

    assert!(
        eventually(SOON, || part(&connector, "motor1")
            .is_some_and(|p| p.state == PartState::Ready))
        .await,
        "health {:?}",
        connector.status().health
    );
    assert_eq!(
        changes_of(&connector, "motor1"),
        [Change::Failed, Change::Recovered]
    );
    assert_eq!(part(&connector, "motor1").and_then(|p| p.error), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_that_will_not_start_should_be_unhealthy_with_why() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let missing = folder.path().join("not-there");
    let machine = FakeMachine::start_with_modules(
        &format!(r#"[ {{ "type": "local", "name": "gone", "executable_path": {missing:?} }} ]"#),
        "[]",
    );
    let connector = connected(&machine).await;

    assert!(
        eventually(SOON, || module(&connector, "gone")
            .is_some_and(|m| m.state == ModuleState::Unhealthy))
        .await,
        "health {:?}",
        connector.status().health
    );
    let gone = module(&connector, "gone").expect("listed");
    assert!(
        gone.error
            .as_deref()
            .is_some_and(|e| e.contains("not-there")),
        "{gone:?}"
    );
    assert!(gone.failures >= 1, "{gone:?}");
    assert_eq!(changes_of(&connector, "gone"), [Change::Failed]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_that_crashes_once_running_should_be_counted_as_restarted() {
    // Disrupt's own module, killed three seconds after each start. viam-server
    // restarts it within a tenth of a second, so it is seldom seen unhealthy.
    let folder = tempfile::tempdir().expect("temporary folder");
    let script = folder.path().join("crashes.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\n{:?} \"$@\" &\nsleep 3\nkill -9 $!\nexit 1\n",
            robot_module()
        ),
    )
    .expect("written");
    let made = std::process::Command::new("chmod")
        .arg("+x")
        .arg(&script)
        .status()
        .expect("chmod ran");
    assert!(made.success());
    let machine = FakeMachine::start_with_modules(
        &format!(r#"[ {{ "type": "local", "name": "crashes", "executable_path": {script:?} }} ]"#),
        "[]",
    );
    let connector = connected(&machine).await;

    assert!(
        eventually(SOON, || module(&connector, "crashes")
            .is_some_and(|m| m.restarts >= 1))
        .await,
        "health {:?}",
        connector.status().health
    );
    assert!(changes_of(&connector, "crashes").contains(&Change::Restarted));
}

#[tokio::test(flavor = "multi_thread")]
async fn health_should_be_forgotten_while_the_machine_cannot_be_asked() {
    let mut machine = FakeMachine::start(BROKEN);
    let connector = connected(&machine).await;
    assert!(eventually(SOON, || connector.status().health.is_some()).await);

    machine.kill();

    assert!(
        eventually(SOON, || connector.status().state == State::Reconnecting).await,
        "status {:?}",
        connector.status()
    );
    assert_eq!(connector.status().health, None);
}
