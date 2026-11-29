//! What the tests against real ROS share: starting the containers in `scripts/ros/` once
//! per test binary, connecting to their rosbridge, and the bytes of the messages the
//! fixture nodes publish.

#![allow(dead_code, reason = "each test binary uses only some of these")]
#![allow(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use bytes::Bytes;
use disrupt_rosbridge::{Channel, Client, Event, Options, SubscriptionId, connect};
use tokio::sync::mpsc;

/// rosbridge on ROS 2 Jazzy, in the `jazzy` container.
pub const ROS2: &str = "ws://127.0.0.1:19090";
/// rosbridge on ROS 1 Noetic, in the `noetic-rosbridge` container, joined to the master
/// in `noetic`.
pub const ROS1: &str = "ws://127.0.0.1:19091";
/// Long enough for a node started beside rosbridge to be found, and for ROS to match a
/// publisher rosbridge makes with the node's subscriber.
pub const WAIT: Duration = Duration::from_secs(30);

/// Starts the containers once for every test here. False only when skipping was asked for.
pub async fn ros() -> bool {
    static UP: OnceLock<Result<bool, String>> = OnceLock::new();
    let up = tokio::task::spawn_blocking(|| UP.get_or_init(start).clone())
        .await
        .expect("the start ran");
    match up {
        Ok(up) => up,
        Err(why) => panic!("{why}"),
    }
}

pub fn compose_file() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../scripts/ros/compose.yaml")
}

fn start() -> Result<bool, String> {
    if std::env::var_os("DISRUPT_SKIP_ROS").is_some() {
        eprintln!("skipping the tests against ROS: DISRUPT_SKIP_ROS is set");
        return Ok(false);
    }
    let compose = compose_file();
    // `--no-recreate` leaves containers other checkouts started alone, even when their copy
    // of this folder differs from this one.
    let output = Command::new("docker")
        .arg("compose")
        .arg("-f")
        .arg(&compose)
        .args(["up", "-d", "--build", "--wait", "--no-recreate"])
        .output()
        .map_err(|error| {
            format!(
                "could not run docker ({error}). These tests run ROS in containers: start \
                 Docker (OrbStack or Docker Desktop on macOS), or set DISRUPT_SKIP_ROS=1 to skip them"
            )
        })?;
    if output.status.success() {
        Ok(true)
    } else {
        Err(format!(
            "`docker compose up` for {} failed:\n{}",
            compose.display(),
            String::from_utf8_lossy(&output.stderr)
        ))
    }
}

/// Runs `script` with bash in one of the containers (`jazzy`, `noetic`), detached, after
/// sourcing ROS. For starting a publisher a test needs only while it runs.
pub fn run_in(service: &str, script: &str) {
    let distro = if service == "jazzy" {
        "jazzy"
    } else {
        "noetic"
    };
    let status = Command::new("docker")
        .arg("compose")
        .arg("-f")
        .arg(compose_file())
        .args(["exec", "-d", service, "bash", "-c"])
        .arg(format!("source /opt/ros/{distro}/setup.bash && {script}"))
        .status()
        .expect("runs docker");
    assert!(status.success(), "`{script}` in {service}: {status}");
}

pub struct Bridge {
    pub client: Client,
    pub events: mpsc::Receiver<Event>,
}

pub async fn bridge(url: &str) -> Bridge {
    bridge_with(url, Options::default()).await
}

/// A connection with options of its own, such as a small event queue.
pub async fn bridge_with(url: &str, options: Options) -> Bridge {
    let (client, events) = connect(url, options).await.expect("connects to rosbridge");
    Bridge { client, events }
}

impl Bridge {
    /// Reads events until `found` finds something, for at most [`WAIT`].
    pub async fn until<T>(
        &mut self,
        what: &str,
        mut found: impl FnMut(&Client, Event) -> Option<T>,
    ) -> T {
        tokio::time::timeout(WAIT, async {
            loop {
                let event = self.events.recv().await.expect("the connection stays open");
                if let Event::Closed(why) = &event {
                    panic!("the connection closed: {why:?}");
                }
                if let Some(it) = found(&self.client, event) {
                    return it;
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{what} within {WAIT:?}"))
    }

    /// Waits, for at most [`WAIT`], until rosbridge's log has been heard, so that a refusal
    /// asked for next is not logged before this client is listening. `connect` waits only a
    /// few seconds, which a loaded computer can outlast.
    pub async fn until_log_live(&mut self, what: &str) {
        let deadline = tokio::time::Instant::now() + WAIT;
        while !self.client.log_live() {
            assert!(
                tokio::time::Instant::now() < deadline,
                "{what}: rosbridge's log heard within {WAIT:?}"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    pub async fn topic(&mut self, topic: &str) -> Arc<Channel> {
        if let Some(channel) = self
            .client
            .channels()
            .into_iter()
            .find(|c| c.topic == topic)
        {
            return channel;
        }
        self.until(&format!("{topic} listed"), |client, _| {
            client.channels().into_iter().find(|c| c.topic == topic)
        })
        .await
    }

    pub async fn subscribe(&mut self, topic: &str) -> SubscriptionId {
        let channel = self.topic(topic).await;
        self.client
            .subscribe(&[channel.id])
            .await
            .expect("subscribes")[0]
    }

    pub async fn message(&mut self, subscription: SubscriptionId) -> Bytes {
        self.until("a message", |_, event| match event {
            Event::Message(message) if message.subscription == subscription => Some(message.data),
            _ => None,
        })
        .await
    }
}

/// `std_msgs/String` as CDR writes it: the encapsulation header (little-endian CDR), the
/// length counting the closing NUL, the text and the NUL.
pub fn cdr_string(text: &str) -> Vec<u8> {
    let mut bytes = vec![0x00, 0x01, 0x00, 0x00];
    bytes.extend_from_slice(&(text.len() as u32 + 1).to_le_bytes());
    bytes.extend_from_slice(text.as_bytes());
    bytes.push(0);
    bytes
}

/// `std_msgs/String` as ROS 1 writes it: the length, then the text.
pub fn ros1_string(text: &str) -> Vec<u8> {
    let mut bytes = (text.len() as u32).to_le_bytes().to_vec();
    bytes.extend_from_slice(text.as_bytes());
    bytes
}

/// The fixture's pose after its header's stamp and frame: position (1, 2, 3) and the
/// identity orientation (0, 0, 0, 1), as packed little-endian doubles.
pub fn pose_values() -> Vec<u8> {
    [1.0f64, 2.0, 3.0, 0.0, 0.0, 0.0, 1.0]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect()
}

/// CDR may pad a message to a multiple of four bytes. Padding holds whatever was in the
/// serializer's memory, not zeros, so it is counted and never compared.
pub fn assert_cdr_message(data: &[u8], expected: &[u8]) {
    assert!(
        data.len() >= expected.len() && data[..expected.len()] == *expected,
        "expected {expected:02x?}\n     got {data:02x?}"
    );
    let padding = data.len() - expected.len();
    assert!(
        padding < 4,
        "{padding} bytes after the message, more than padding: {data:02x?}"
    );
}
