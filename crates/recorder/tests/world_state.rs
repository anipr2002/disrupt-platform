//! What a machine's world state stores held, followed by the machine connection,
//! recorded by the recorder's own thread to a real file, and played back: against a
//! real viam-server with its own fake store, whose sphere moves up and down ten times
//! a second, each move sent as only the field that changed.
//!
//! Needs `viam-server` on the `PATH`, or its path in `VIAM_SERVER`.

#![expect(clippy::expect_used, reason = "tests")]

use std::collections::BTreeSet;
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use disrupt_agent::Desk;
use disrupt_engine::Engine;
use disrupt_machine::{Connector, Following, State};
use disrupt_recorder::{Machine, Recordings};

/// viam-server with only its own fake world state store, called `world`. Stopped when
/// dropped.
struct FakeStore {
    address: String,
    config: std::path::PathBuf,
    process: Child,
}

impl FakeStore {
    fn start() -> Self {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .expect("a free port")
            .port();
        let config = std::env::temp_dir().join(format!("disrupt-world-state-{port}.json"));
        std::fs::write(
            &config,
            format!(
                r#"{{ "network": {{ "bind_address": "localhost:{port}" }},
                      "services": [ {{ "name": "world", "api": "rdk:service:world_state_store",
                                       "model": "rdk:builtin:fake" }} ] }}"#
            ),
        )
        .expect("the configuration is written");
        let program = std::env::var("VIAM_SERVER").unwrap_or_else(|_| "viam-server".to_owned());
        let process = Command::new(&program)
            .arg("-config")
            .arg(&config)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("viam-server starts; these tests need it on the PATH");
        let deadline = Instant::now() + Duration::from_secs(30);
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(Instant::now() < deadline, "viam-server did not listen");
            std::thread::sleep(Duration::from_millis(50));
        }
        Self {
            address: format!("localhost:{port}"),
            config,
            process,
        }
    }
}

impl Drop for FakeStore {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
        let _ = std::fs::remove_file(&self.config);
    }
}

fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .expect("after 1970")
        .as_nanos()
        .try_into()
        .expect("fits")
}

fn wait_for(what: &str, limit: Duration, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + limit;
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_recording_should_play_back_a_store_as_it_was_at_each_moment() {
    let machine = FakeStore::start();
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let _entered = runtime.enter();
    let connector = Arc::new(Connector::new(
        Arc::new(Engine::new(1)),
        Duration::from_secs(60),
    ));
    connector.connect(&machine.address, None);
    wait_for("the store to stream", Duration::from_secs(30), || {
        connector.status().state == State::Connected
            && connector
                .visuals()
                .now()
                .stores
                .iter()
                .any(|s| s.store == "world" && s.following == Following::Streaming)
    });
    let folder = tempfile::tempdir().expect("temporary folder");
    let recordings = Recordings::start(
        folder.path(),
        u64::MAX,
        Arc::new(Engine::new(1)),
        Arc::new(Desk::default()),
        Arc::clone(&connector) as Arc<dyn Machine>,
    )
    .expect("recording starts");
    wait_for("a recording to start", Duration::from_secs(5), || {
        recordings.status().auto.is_some()
    });
    let started = now_ns();
    std::thread::sleep(Duration::from_millis(1500));
    let ended = now_ns();
    connector.disconnect();
    wait_for("the recording to finish", Duration::from_secs(5), || {
        recordings.status().auto.is_none()
    });

    let listed = recordings.list().expect("listed");
    let replay = recordings.open(&listed[0].file).expect("opens");
    let timeline = replay.world_state();

    // The file starts with all four of the fake's shapes, each in its colour.
    let first = timeline.at(started);
    let names: Vec<&str> = first.obstacles.iter().map(|o| o.name.as_str()).collect();
    assert!(
        ["static-box", "static-capsule", "static-sphere"]
            .iter()
            .all(|n| names.contains(n)),
        "{names:?}"
    );
    assert_eq!(
        first
            .stores
            .iter()
            .map(|s| &s.following)
            .collect::<Vec<_>>(),
        [&Following::Streaming]
    );
    // And the sphere is where it was at each moment: somewhere else every tenth of a
    // second, with the rest of its place and its colour as they were.
    let mut ys = BTreeSet::new();
    let mut t = started;
    while t < ended {
        let then = timeline.at(t);
        let sphere = then
            .obstacles
            .iter()
            .find(|o| o.name == "static-sphere")
            .expect("the sphere");
        assert_eq!(
            (sphere.placement.x, sphere.colour),
            (0.0, Some([0, 0, 255]))
        );
        ys.insert(sphere.placement.y.round() as i64);
        t += 50_000_000;
    }
    assert!(
        ys.len() >= 8,
        "the sphere did not move in the recording: {ys:?}"
    );
}
