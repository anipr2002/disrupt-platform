//! Machines this app starts itself: a real viam-server, its log, and its configuration.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

mod support;

use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use disrupt_engine::Engine;
use disrupt_machine::{ConfigVersions, Connector, Level, MachineError, Source, State};
use support::eventually;

const SOON: Duration = Duration::from_secs(15);

/// A configuration file in a folder of its own, removed when dropped.
struct Config {
    dir: PathBuf,
    path: PathBuf,
    port: u16,
}

impl Config {
    fn new(components: &str) -> Self {
        Self::on(free_port(), components)
    }

    fn on(port: u16, components: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("disrupt-run-{port}"));
        std::fs::create_dir_all(&dir).expect("the temporary folder is writable");
        let path = dir.join("machine.json");
        let config = Self { dir, path, port };
        std::fs::write(&config.path, config.text(port, components)).expect("writes");
        config
    }

    fn text(&self, port: u16, components: &str) -> String {
        format!(
            r#"{{ "network": {{ "bind_address": "localhost:{port}" }}, "components": {components} }}"#
        )
    }

    fn address(&self) -> String {
        format!("localhost:{}", self.port)
    }
}

impl Drop for Config {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
    listener.local_addr().expect("an address").port()
}

fn listening(port: u16) -> bool {
    TcpStream::connect(("127.0.0.1", port)).is_ok()
}

const SENSOR: &str =
    r#"[{ "name": "sensor1", "api": "rdk:component:sensor", "model": "rdk:builtin:fake" }]"#;

fn connector() -> Connector {
    Connector::new(Arc::new(Engine::new(1)), Duration::from_secs(10))
}

async fn started(config: &Config) -> Connector {
    let connector = connector();
    connector
        .run(&config.path)
        .await
        .expect("starts viam-server");
    assert!(
        eventually(SOON, || connector.status().state == State::Connected).await,
        "status is {:?}",
        connector.status()
    );
    connector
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
async fn run_should_start_viam_server_and_connect_to_it() {
    let config = Config::new(SENSOR);

    let connector = started(&config).await;

    let status = connector.status();
    assert_eq!(status.address, Some(config.address()));
    assert!(
        status
            .run
            .is_some_and(|run| run.running && run.config == config.path)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn run_should_keep_the_log_viam_server_writes() {
    let config = Config::new(SENSOR);
    let connector = started(&config).await;

    let (entries, total) = connector.logs(0, i64::MAX, 1_000);

    assert!(total > 0);
    let first = entries
        .iter()
        .find(|e| e.message == "viam-server")
        .expect("viam-server says its version first");
    assert!(
        first.level == Level::Info
            && first
                .fields
                .as_deref()
                .is_some_and(|f| f.contains("version")),
        "{first:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn logs_should_be_on_this_computers_clock() {
    let config = Config::new(SENSOR);
    let before = now_ns();
    let connector = started(&config).await;
    let after = now_ns();

    let (entries, _) = connector.logs(0, i64::MAX, 1_000);

    assert!(
        entries
            .iter()
            .all(|e| e.t_ns >= before - 1_000_000_000 && e.t_ns <= after),
        "times {:?} not between {before} and {after}",
        entries.iter().map(|e| e.t_ns).collect::<Vec<_>>()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn disconnect_should_stop_the_viam_server_it_started() {
    let config = Config::new(SENSOR);
    let connector = started(&config).await;
    assert!(listening(config.port));

    connector.disconnect();

    assert!(eventually(SOON, || !listening(config.port)).await);
    assert_eq!(connector.status().run, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn dropping_the_connector_should_stop_the_viam_server_it_started() {
    let config = Config::new(SENSOR);
    let connector = started(&config).await;

    drop(connector);

    assert!(eventually(SOON, || !listening(config.port)).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn connecting_elsewhere_should_stop_the_viam_server_it_started() {
    let config = Config::new(SENSOR);
    let connector = started(&config).await;

    connector.connect("localhost:1", None);

    assert!(eventually(SOON, || !listening(config.port)).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn run_should_start_the_same_machine_again() {
    let config = Config::new(SENSOR);
    let connector = started(&config).await;

    connector.run(&config.path).await.expect("starts it again");

    assert!(
        eventually(SOON, || connector.status().state == State::Connected).await,
        "status is {:?}",
        connector.status()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn run_should_say_when_viam_server_stops_by_itself() {
    // Components that are not a list, which viam-server cannot start with.
    let config = Config::new(r#""not a list""#);
    let connector = connector();

    connector
        .run(&config.path)
        .await
        .expect("starts viam-server");

    assert!(
        eventually(Duration::from_secs(30), || connector
            .status()
            .run
            .is_some_and(|run| !run.running && run.exit.is_some()))
        .await,
        "status is {:?}",
        connector.status()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn run_should_refuse_a_file_that_is_not_there() {
    let error = connector()
        .run(std::path::Path::new("/nowhere/machine.json"))
        .await
        .err();

    assert!(
        matches!(&error, Some(MachineError::BadConfig { reason }) if reason.contains("/nowhere/machine.json")),
        "{error:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn run_should_refuse_an_address_something_else_answers_at() {
    // Another program, listening on every address as a dev server does.
    let other = std::net::TcpListener::bind("[::]:0").expect("a free port");
    let port = other.local_addr().expect("bound").port();
    let config = Config::on(port, SENSOR);

    let error = connector().run(&config.path).await.err();

    assert!(
        matches!(&error, Some(MachineError::CannotRun { reason })
            if reason.starts_with(&format!("something else already answers at localhost:{port}"))),
        "{error:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn config_should_give_back_the_file_and_what_it_says() {
    let config = Config::new(SENSOR);
    let connector = started(&config).await;

    let (path, text) = connector.config().await.expect("reads it");

    assert_eq!(
        (path, text),
        (config.path.clone(), config.text(config.port, SENSOR))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn config_should_refuse_a_machine_this_app_did_not_start() {
    assert_eq!(connector().config().await.err(), Some(MachineError::NotRun));
}

#[tokio::test(flavor = "multi_thread")]
async fn save_config_should_let_viam_server_apply_the_change() {
    let config = Config::new(SENSOR);
    let connector = started(&config).await;
    let more = r#"[
        { "name": "sensor1", "api": "rdk:component:sensor", "model": "rdk:builtin:fake" },
        { "name": "sensor2", "api": "rdk:component:sensor", "model": "rdk:builtin:fake" }
    ]"#;

    connector
        .save_config(&config.text(config.port, more))
        .await
        .expect("saves");

    assert!(
        eventually(SOON, || names(&connector).contains(&"sensor2".to_owned())).await,
        "resources {:?}",
        names(&connector)
    );
}

/// A connector keeping versions of the files it runs in `folder`, running `config`.
async fn started_keeping_versions(config: &Config, folder: &std::path::Path) -> Connector {
    let connector = connector().with_versions(ConfigVersions::at(folder));
    connector
        .run(&config.path)
        .await
        .expect("starts viam-server");
    assert!(
        eventually(SOON, || connector.status().state == State::Connected).await,
        "status is {:?}",
        connector.status()
    );
    connector
}

#[tokio::test(flavor = "multi_thread")]
async fn save_config_should_keep_the_file_as_it_was_and_as_saved() {
    let config = Config::new(SENSOR);
    let versions = tempfile::tempdir().expect("temporary folder");
    let connector = started_keeping_versions(&config, versions.path()).await;
    let first = config.text(config.port, SENSOR);
    let saved = config.text(config.port, "[]");

    connector.save_config(&saved).await.expect("saves");

    let (kept, listed) = connector.config_versions().await.expect("listed");
    assert!(kept);
    assert_eq!(
        listed.iter().map(|v| v.source).collect::<Vec<_>>(),
        [Source::Here, Source::File]
    );
    assert_eq!(
        connector
            .config_version(listed[1].t_ns)
            .await
            .expect("read"),
        first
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
async fn config_should_keep_a_change_made_by_something_else() {
    let config = Config::new(SENSOR);
    let versions = tempfile::tempdir().expect("temporary folder");
    let connector = started_keeping_versions(&config, versions.path()).await;
    let edited = config.text(config.port, "[]");
    std::fs::write(&config.path, &edited).expect("writes");

    connector.config().await.expect("reads it");

    let (_, listed) = connector.config_versions().await.expect("listed");
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].source, Source::File);
    assert_eq!(
        connector
            .config_version(listed[0].t_ns)
            .await
            .expect("read"),
        edited
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn config_versions_should_say_none_are_kept_without_a_folder() {
    let config = Config::new(SENSOR);
    let connector = started(&config).await;

    assert_eq!(
        connector.config_versions().await.expect("listed"),
        (false, Vec::new())
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn save_config_should_start_viam_server_again_on_a_new_address() {
    let config = Config::new(SENSOR);
    let connector = started(&config).await;
    let port = free_port();

    connector
        .save_config(&config.text(port, SENSOR))
        .await
        .expect("saves");

    assert!(
        eventually(SOON, || connector.status().state == State::Connected
            && connector.status().address == Some(format!("localhost:{port}")))
        .await,
        "status is {:?}",
        connector.status()
    );
    assert!(eventually(SOON, || !listening(config.port)).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn save_config_should_refuse_what_is_not_a_configuration() {
    let config = Config::new(SENSOR);
    let connector = started(&config).await;

    let error = connector.save_config("{ not json").await.err();

    assert!(
        matches!(error, Some(MachineError::BadConfig { .. })),
        "{error:?}"
    );
    let (_, text) = connector.config().await.expect("reads it");
    assert_eq!(text, config.text(config.port, SENSOR));
}

fn now_ns() -> i64 {
    i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("after 1970")
            .as_nanos(),
    )
    .expect("fits")
}
