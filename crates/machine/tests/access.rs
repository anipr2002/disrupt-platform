//! A machine started elsewhere, with Disrupt's access service beside its viam-server:
//! its log and configuration reach this app through the service.

mod support;

use std::sync::Arc;
use std::time::Duration;

use disrupt_engine::Engine;
use disrupt_machine::{ConfigVersions, Connector, Source, State};
use support::{FakeMachine, eventually};

const SOON: Duration = Duration::from_secs(20);

const SENSOR: &str =
    r#"[{ "name": "sensor1", "api": "rdk:component:sensor", "model": "rdk:builtin:fake" }]"#;

async fn connected(machine: &FakeMachine, versions: &std::path::Path) -> Connector {
    let connector = Connector::new(Arc::new(Engine::new(1)), Duration::from_secs(10))
        .with_versions(ConfigVersions::at(versions));
    connector.connect(&machine.address, None);
    assert!(
        eventually(SOON, || connector.status().state == State::Connected).await,
        "status is {:?}",
        connector.status()
    );
    connector
}

async fn served(connector: &Connector) {
    assert!(
        eventually(SOON, || connector.status().access.is_some()).await,
        "status is {:?}",
        connector.status()
    );
}

fn names(connector: &Connector) -> Vec<String> {
    connector
        .status()
        .resources
        .into_iter()
        .map(|r| r.name)
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_access_service_should_be_found_and_say_what_it_serves() {
    let machine = FakeMachine::start_with_access(SENSOR);
    let versions = tempfile::tempdir().expect("temporary folder");
    let connector = connected(&machine, versions.path()).await;

    served(&connector).await;

    let access = connector.status().access.expect("found");
    assert_eq!(access.service, "disrupt");
    assert_eq!(
        access.config_file.as_deref(),
        machine.config_path().to_str()
    );
    assert_eq!(
        access.log_file.as_deref(),
        machine.log_file.as_ref().and_then(|log| log.to_str())
    );
    assert!(
        access.has_log() && access.has_config() && access.editable,
        "{access:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_machine_s_log_should_be_read_through_the_access_service() {
    let machine = FakeMachine::start_with_access(SENSOR);
    let versions = tempfile::tempdir().expect("temporary folder");
    let connector = connected(&machine, versions.path()).await;
    served(&connector).await;

    // viam-server logs building each resource; the sensor is one of them.
    assert!(
        eventually(SOON, || {
            let (entries, _) = connector.logs(0, i64::MAX, 10_000);
            entries
                .iter()
                .any(|e| e.fields.as_deref().is_some_and(|f| f.contains("sensor1")))
        })
        .await,
        "log {:?}",
        connector.logs(0, i64::MAX, 5).0
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_configuration_should_be_read_and_saved_through_the_access_service() {
    let machine = FakeMachine::start_with_access(SENSOR);
    let versions = tempfile::tempdir().expect("temporary folder");
    let connector = connected(&machine, versions.path()).await;
    served(&connector).await;

    let (path, text) = connector.config().await.expect("read");
    assert_eq!(&path, machine.config_path());
    let mut config: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    config["components"]
        .as_array_mut()
        .expect("components")
        .push(serde_json::json!({
            "name": "sensor2", "api": "rdk:component:sensor", "model": "rdk:builtin:fake"
        }));
    let saved = serde_json::to_string_pretty(&config).expect("JSON");

    connector.save_config(&saved).await.expect("saved");

    assert!(
        eventually(SOON, || names(&connector).contains(&"sensor2".to_owned())).await,
        "resources {:?}",
        names(&connector)
    );
    let (_, listed) = connector.config_versions().await.expect("listed");
    assert_eq!(
        listed.iter().map(|v| v.source).collect::<Vec<_>>(),
        [Source::Here, Source::File]
    );
    assert_eq!(
        connector
            .config_version(listed[0].t_ns)
            .await
            .expect("read"),
        saved
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_machine_without_the_access_service_should_have_neither_log_nor_configuration() {
    let machine = FakeMachine::start(SENSOR);
    let versions = tempfile::tempdir().expect("temporary folder");
    let connector = connected(&machine, versions.path()).await;
    tokio::time::sleep(Duration::from_secs(2)).await;

    assert_eq!(connector.status().access, None);
    assert!(connector.config().await.is_err());
}
