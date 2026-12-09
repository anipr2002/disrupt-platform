//! A bridge started beside a container running ROS, with real Docker: a talker of its
//! own on a network of its own and a ROS domain that is not the default, and the bridge
//! Disrupt starts beside it, which must list the talker's topic. This is what makes a
//! container's ROS reachable on a Mac, where a bridge in a container on its own sees
//! nothing. Starting beside a container adds one to its network and changes nothing in
//! the container itself.
//!
//! Needs Docker running and `ros:jazzy-ros-base`; builds `disrupt-bridge:jazzy` the
//! first time (a few minutes). Everything it starts is removed when it ends. With
//! `DISRUPT_SKIP_DOCKER=1` set, or no Docker answering, it passes without running.

#![allow(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use disrupt_engine::Engine;
use disrupt_live::launch::{Found, LaunchState, Launcher, find_docker};
use disrupt_live::{Protocol, Sources};

/// What this test started, removed however it ends.
struct Started {
    docker: std::path::PathBuf,
    talker: String,
    network: String,
}

impl Drop for Started {
    fn drop(&mut self) {
        let _ = Command::new(&self.docker)
            .args(["rm", "-f", &self.talker])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = Command::new(&self.docker)
            .args(["network", "rm", &self.network])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn docker_answers(docker: &std::path::Path) -> bool {
    Command::new(docker)
        .args(["info", "--format", "{{.ServerVersion}}"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bridge_beside_a_container_should_list_the_topics_of_the_ros_in_it() {
    if std::env::var_os("DISRUPT_SKIP_DOCKER").is_some_and(|v| v == "1") {
        return;
    }
    let Some(docker) = find_docker().filter(|d| docker_answers(d)) else {
        eprintln!("no Docker answering: skipped");
        return;
    };
    let id = std::process::id();
    let started = Started {
        docker: docker.clone(),
        talker: format!("disrupt-launch-talker-{id}"),
        network: format!("disrupt-launch-test-{id}"),
    };
    let made = Command::new(&docker)
        .args(["network", "create", &started.network])
        .stdout(Stdio::null())
        .status()
        .expect("docker");
    assert!(made.success(), "the network should be made");
    let ran = Command::new(&docker)
        .args([
            "run",
            "-d",
            "--rm",
            "--name",
            &started.talker,
            "--network",
            &started.network,
            "-e",
            "ROS_DOMAIN_ID=23",
            "ros:jazzy-ros-base",
            "ros2",
            "topic",
            "pub",
            "-r",
            "5",
            "/beside",
            "std_msgs/msg/String",
            "{data: hello}",
        ])
        .stdout(Stdio::null())
        .status()
        .expect("docker");
    assert!(ran.success(), "the talker should start");

    let client = docker.clone();
    let launcher = Launcher::new(Arc::new(move || Found {
        ros: Vec::new(),
        docker: Some(client.clone()),
        linux: cfg!(target_os = "linux"),
    }));
    let status = launcher.look_again().await;
    let way = status.offers[0]
        .groups
        .iter()
        .flat_map(|group| &group.ways)
        .find(|way| way.id.ends_with(&format!(":beside:{}", started.talker)))
        .unwrap_or_else(|| panic!("no way beside the talker: {:?}", status.offers[0].groups));
    assert_eq!(way.cannot, None, "{way:?}");
    assert!(
        way.detail
            .starts_with("ROS 2 Jazzy, ros:jazzy-ros-base, on disrupt-launch-test-"),
        "{}",
        way.detail
    );

    let sources = Arc::new(Sources::new(Arc::new(Engine::new(100))).expect("processors"));
    let connecting = Arc::clone(&sources);
    launcher
        .start(Protocol::Foxglove, Some(&way.id), None, move |url| {
            let _ = connecting.connect(Protocol::Foxglove, &url);
        })
        .expect("started");

    // Building the image the first time may take minutes; once the bridge listens, the
    // talker's topic comes within seconds or not at all.
    let began = Instant::now();
    let mut up: Option<Instant> = None;
    loop {
        let status = launcher.status();
        assert_ne!(
            status.state,
            LaunchState::Failed,
            "{:?}\n{}",
            status.problem,
            status.log.join("\n")
        );
        if sources.topics().iter().any(|t| t.topic == "/beside") {
            break;
        }
        if status.state == LaunchState::Running {
            up.get_or_insert_with(Instant::now);
        }
        let late = up.map_or(began.elapsed() > Duration::from_secs(600), |at| {
            at.elapsed() > Duration::from_secs(30)
        });
        assert!(
            !late,
            "the talker's topic never came: {:?}\n{}",
            status.state,
            status.log.join("\n")
        );
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let running = launcher.status();
    assert_eq!(running.state, LaunchState::Running);
    assert!(
        running
            .way
            .as_deref()
            .is_some_and(|w| w.ends_with(&format!("ROS 2 Jazzy beside {}", started.talker))),
        "{:?}",
        running.way
    );
    sources.close();
    launcher.stop();
    // The bridge's own container is gone with it.
    let bridge = running
        .url
        .as_deref()
        .and_then(|u| u.rsplit(':').next())
        .expect("a port");
    for _ in 0..40 {
        let out = Command::new(&docker)
            .args([
                "ps",
                "-q",
                "--filter",
                &format!("name=disrupt-bridge-{bridge}"),
            ])
            .output()
            .expect("docker");
        if out.stdout.is_empty() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    panic!("the bridge's container outlived its stop");
}
