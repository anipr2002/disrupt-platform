//! What the tests against real ROS share: starting the containers in `scripts/ros/` once
//! per test binary, connecting to their bridges, and the bytes of the messages the fixture
//! nodes publish.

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
use disrupt_foxglove_ws::{
    Channel, Client, Event, Options, Schema, ServiceId, SubscriptionId, connect,
};
use tokio::sync::mpsc;

pub const JAZZY: &str = "ws://127.0.0.1:18765";
pub const NOETIC: &str = "ws://127.0.0.1:18766";
/// The ROS 2 bridge again, keeping up to 1,000 messages per topic instead of 25.
pub const JAZZY_DEEP: &str = "ws://127.0.0.1:18767";
/// Long enough for a node started beside the bridge to be found, and for DDS to match a
/// publisher made at a client's request with the node's subscriber.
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

pub fn start() -> Result<bool, String> {
    if std::env::var_os("DISRUPT_SKIP_ROS").is_some() {
        eprintln!("skipping the tests against ROS: DISRUPT_SKIP_ROS is set");
        return Ok(false);
    }
    let compose = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../scripts/ros/compose.yaml");
    let output = Command::new("docker")
        .arg("compose")
        .arg("-f")
        .arg(&compose)
        .args(["up", "-d", "--build", "--wait"])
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

pub struct Bridge {
    pub client: Client,
    pub events: mpsc::Receiver<Event>,
}

pub async fn bridge(url: &str) -> Bridge {
    bridge_with(url, Options::default()).await
}

/// A connection with options of its own, such as a small event queue.
pub async fn bridge_with(url: &str, options: Options) -> Bridge {
    let (client, events) = connect(url, options).await.expect("connects to the bridge");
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
                if let Some(it) = found(&self.client, event) {
                    return it;
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{what} within {WAIT:?}"))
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
        self.until(&format!("{topic} advertised"), |client, _| {
            client.channels().into_iter().find(|c| c.topic == topic)
        })
        .await
    }

    pub async fn service(&mut self, name: &str) -> ServiceId {
        if let Some(service) = self.client.services().into_iter().find(|s| s.name == name) {
            return service.id;
        }
        self.until(&format!("{name} advertised"), |client, _| {
            client
                .services()
                .into_iter()
                .find(|s| s.name == name)
                .map(|s| s.id)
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

pub fn string_schema(name: &str, encoding: &str) -> Schema {
    Schema {
        name: name.into(),
        encoding: encoding.into(),
        data: Bytes::from_static(b"string data"),
    }
}
