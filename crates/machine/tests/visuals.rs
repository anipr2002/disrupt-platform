//! Following what world state stores hold as it changes, against a real viam-server
//! with Disrupt's simulated store (`disrupt:sim:obstacles`) and viam-server's own fake.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

mod support;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use disrupt_engine::Engine;
use disrupt_machine::{Connector, Following, Obstacle, State, VisualChange};
use support::{FakeMachine, eventually};

/// Long enough for viam-server to start the module and build its stores.
const SOON: Duration = Duration::from_secs(30);

/// A world state store of Disrupt's module called `name`, with `attributes` (JSON).
fn store(name: &str, attributes: &str) -> String {
    format!(
        r#"{{ "name": "{name}", "api": "rdk:service:world_state_store", "model": "disrupt:sim:obstacles",
              "attributes": {attributes} }}"#
    )
}

/// A ball that steps between x = 0 and x = 500 every `every_ms`, coloured indigo and
/// half seen through.
fn stepping_ball(every_ms: u64) -> String {
    format!(
        r#"{{ "name": "ball", "parent": "world", "translation": {{ "x": 0, "y": 0, "z": 0 }},
             "geometry": {{ "type": "sphere", "r": 40 }},
             "color": {{ "r": 79, "g": 70, "b": 229 }}, "opacity": 0.5,
             "path": [ {{ "x": 0, "y": 0, "z": 300 }}, {{ "x": 500, "y": 0, "z": 300 }} ],
             "every_ms": {every_ms} }}"#
    )
}

async fn connected(machine: &FakeMachine) -> Connector {
    let connector = Connector::new(Arc::new(Engine::new(1)), Duration::from_secs(60));
    connector.connect(&machine.address, None);
    assert!(eventually(SOON, || connector.status().state == State::Connected).await);
    connector
}

fn state_of(connector: &Connector, store: &str) -> Option<Following> {
    connector
        .visuals()
        .now()
        .stores
        .into_iter()
        .find(|s| s.store == store)
        .map(|s| s.following)
}

fn held(connector: &Connector, name: &str) -> Option<Obstacle> {
    connector
        .visuals()
        .now()
        .obstacles
        .into_iter()
        .find(|o| o.name == name)
}

/// The places along x the thing called `name` is seen at, over `how_long`.
async fn xs_seen(connector: &Connector, name: &str, how_long: Duration) -> BTreeSet<i64> {
    let mut seen = BTreeSet::new();
    let until = Instant::now() + how_long;
    while Instant::now() < until {
        if let Some(o) = held(connector, name) {
            seen.insert(o.placement.x.round() as i64);
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    seen
}

#[tokio::test(flavor = "multi_thread")]
async fn connector_should_follow_a_store_that_streams_its_changes() {
    let services = format!(
        "[ {} ]",
        store(
            "seen",
            &format!(r#"{{ "obstacles": [ {} ] }}"#, stepping_ball(300))
        )
    );
    let machine = FakeMachine::start_with_module_and_services(&services, "[]");
    let connector = connected(&machine).await;

    assert!(
        eventually(SOON, || state_of(&connector, "seen")
            == Some(Following::Streaming))
        .await,
        "{:?}",
        connector.visuals().now().stores
    );
    let seen = xs_seen(&connector, "ball", Duration::from_secs(2)).await;

    assert_eq!(seen, BTreeSet::from([0, 500]));
    let ball = held(&connector, "ball").expect("the ball is held");
    assert_eq!(
        (ball.service.as_str(), ball.colour, ball.opacity),
        ("seen", Some([79, 70, 229]), Some(0.5))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn connector_should_poll_a_store_that_cannot_stream() {
    let services = format!(
        "[ {} ]",
        store(
            "old",
            &format!(
                r#"{{ "obstacles": [ {} ], "stream": false }}"#,
                stepping_ball(700)
            )
        )
    );
    let machine = FakeMachine::start_with_module_and_services(&services, "[]");
    let connector = connected(&machine).await;

    assert!(
        eventually(SOON, || matches!(
            state_of(&connector, "old"),
            Some(Following::Polling { .. })
        ))
        .await,
        "{:?}",
        connector.visuals().now().stores
    );
    let seen = xs_seen(&connector, "ball", Duration::from_secs(3)).await;

    assert_eq!(seen, BTreeSet::from([0, 500]));
    let Some(Following::Polling { why }) = state_of(&connector, "old") else {
        unreachable!("polled, as checked above")
    };
    assert!(why.contains("not to stream"), "{why}");
}

#[tokio::test(flavor = "multi_thread")]
async fn connector_should_name_a_store_that_does_not_answer() {
    let services = format!(
        "[ {} ]",
        store("hung", r#"{ "obstacles": [], "silent": true }"#)
    );
    let machine = FakeMachine::start_with_module_and_services(&services, "[]");
    let connector = connected(&machine).await;

    assert!(
        eventually(SOON, || matches!(
            state_of(&connector, "hung"),
            Some(Following::Silent { .. })
        ))
        .await,
        "{:?}",
        connector.visuals().now().stores
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn connector_should_name_a_failed_store_with_viam_servers_reason() {
    let broken = store(
        "broken",
        r#"{ "obstacles": [ { "name": "scan", "geometry": { "type": "mesh" } } ] }"#,
    );
    let machine = FakeMachine::start_with_module_and_services(&format!("[ {broken} ]"), "[]");
    let connector = connected(&machine).await;

    assert!(
        eventually(SOON, || matches!(
            state_of(&connector, "broken"),
            Some(Following::Failed { reason }) if reason.contains("mesh")
        ))
        .await,
        "{:?}",
        connector.visuals().now().stores
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn connector_should_apply_the_partial_changes_viam_servers_fake_store_sends() {
    let machine = FakeMachine::start_with_services(
        r#"[ { "name": "world", "api": "rdk:service:world_state_store", "model": "rdk:builtin:fake" } ]"#,
        "[]",
    );
    let connector = connected(&machine).await;
    assert!(
        eventually(SOON, || state_of(&connector, "world")
            == Some(Following::Streaming))
        .await,
        "{:?}",
        connector.visuals().now().stores
    );

    // The fake's sphere goes up and down along y, ten changes a second, each giving
    // only its new y by its JSON name. The rest of its place, and its colour, stay.
    let mut ys = BTreeSet::new();
    let until = Instant::now() + Duration::from_secs(2);
    while Instant::now() < until {
        let sphere = held(&connector, "static-sphere").expect("the fake's sphere");
        assert_eq!(
            (sphere.placement.x, sphere.parent.as_str(), sphere.colour),
            (0.0, "world", Some([0, 0, 255]))
        );
        ys.insert(sphere.placement.y.round() as i64);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(ys.len() > 3, "the sphere did not move: {ys:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn connector_should_let_go_of_a_store_taken_off_the_machine() {
    let services = format!(
        "[ {} ]",
        store(
            "seen",
            &format!(r#"{{ "obstacles": [ {} ] }}"#, stepping_ball(1000))
        )
    );
    let mut machine = FakeMachine::start_with_module_and_services(&services, "[]");
    let connector = connected(&machine).await;
    assert!(eventually(SOON, || held(&connector, "ball").is_some()).await);

    machine.configure_services("[]", "[]");

    assert!(
        eventually(SOON, || {
            let now = connector.visuals().now();
            now.obstacles.is_empty() && now.stores.is_empty()
        })
        .await
    );
    let gone = connector.visuals().events_after(0).into_iter().any(|e| {
        e.what
            == VisualChange::Gone {
                store: "seen".to_owned(),
            }
    });
    assert!(gone);
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// CPU time a process has used, in seconds, as `ps` says.
fn cpu_seconds(pid: u32) -> f64 {
    let out = std::process::Command::new("ps")
        .args(["-o", "time=", "-p", &pid.to_string()])
        .output()
        .expect("ps runs");
    let text = String::from_utf8_lossy(&out.stdout);
    // [[dd-]hh:]mm:ss.cc
    text.trim().split(':').fold(0.0, |total, part| {
        total * 60.0 + part.parse::<f64>().unwrap_or(0.0)
    })
}

/// The delay from a change in a store to the connector having it, and what following
/// costs, streaming and polling. A measurement, run by hand:
/// `cargo test --release -p disrupt-machine --test visuals cost_of_following_a_store -- --ignored --nocapture`.
///
/// A ball steps every 1130 ms at whole multiples of it by the Unix clock, so each
/// change's own time is known; the delay is from then to when the connector holds it.
/// 1130 ms is no multiple of the half second between polls, so the polls fall at every
/// point of a step. The cost is the CPU time viam-server and its module used, and this
/// test process, over 20 s, with 20 balls stepping every 37 ms, which is 540 changes a
/// second.
const STEP_MS: u64 = 1130;
const STEP_MS_I: i64 = 1130;

#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement, run by hand"]
async fn cost_of_following_a_store() {
    for stream in [true, false] {
        let services = format!(
            "[ {} ]",
            store(
                "seen",
                &format!(
                    r#"{{ "obstacles": [ {} ], "stream": {stream} }}"#,
                    stepping_ball(STEP_MS)
                )
            )
        );
        let machine = FakeMachine::start_with_module_and_services(&services, "[]");
        let connector = connected(&machine).await;
        assert!(eventually(SOON, || held(&connector, "ball").is_some()).await);
        let mut delays = Vec::new();
        let mut last = held(&connector, "ball").map(|b| b.placement.x);
        let until = Instant::now() + Duration::from_secs(60);
        while Instant::now() < until {
            let x = held(&connector, "ball").map(|b| b.placement.x);
            if x != last {
                let arrived = now_ms();
                delays.push(arrived - arrived / STEP_MS_I * STEP_MS_I);
                last = x;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        delays.sort_unstable();
        let at = |q: f64| delays[((delays.len() - 1) as f64 * q).round() as usize];
        println!(
            "{}: {} changes, delay p50 {} ms, p95 {} ms, most {} ms",
            if stream { "streaming" } else { "polling" },
            delays.len(),
            at(0.5),
            at(0.95),
            at(1.0)
        );
        drop(connector);
        drop(machine);

        let balls: Vec<String> = (0..20)
            .map(|i| stepping_ball(37).replace("\"ball\"", &format!("\"ball {i}\"")))
            .collect();
        let services = format!(
            "[ {} ]",
            store(
                "seen",
                &format!(
                    r#"{{ "obstacles": [ {} ], "stream": {stream} }}"#,
                    balls.join(",")
                )
            )
        );
        let machine = FakeMachine::start_with_module_and_services(&services, "[]");
        let idle = connected(&machine).await;
        assert!(eventually(SOON, || held(&idle, "ball 0").is_some()).await);
        drop(idle);
        let pid = machine.pid().expect("viam-server runs");
        let me = std::process::id();
        // viam-server alone, nothing following its store.
        let (server0, at0) = (cpu_seconds(pid), Instant::now());
        tokio::time::sleep(Duration::from_secs(20)).await;
        let unwatched = (cpu_seconds(pid) - server0) / at0.elapsed().as_secs_f64();
        let connector = connected(&machine).await;
        assert!(eventually(SOON, || held(&connector, "ball 0").is_some()).await);
        let (server, mine, revision, at) = (
            cpu_seconds(pid),
            cpu_seconds(me),
            connector.visuals().revision(),
            Instant::now(),
        );
        tokio::time::sleep(Duration::from_secs(20)).await;
        let seconds = at.elapsed().as_secs_f64();
        println!(
            "  20 balls every 37 ms: viam-server {:.1}% of a core unwatched, {:.1}% followed; this process {:.1}%; {:.0} changes a second taken",
            unwatched * 100.0,
            (cpu_seconds(pid) - server) / seconds * 100.0,
            (cpu_seconds(me) - mine) / seconds * 100.0,
            (connector.visuals().revision() - revision) as f64 / seconds,
        );
    }
}
