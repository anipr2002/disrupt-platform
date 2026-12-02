//! Whether everything a ROS node publishes arrives, and, when it does not, whether the loss
//! is counted and reported. The fixture nodes in `scripts/ros/` publish numbered messages
//! on request and then say how many they sent (`/stress/start`), so what arrived can be
//! checked against what was sent, exactly.
//!
//! What was found (`docs/learnings.md`, 2026-11-28): ROS delivers every message to a deep
//! subscriber, but foxglove_bridge as installed loses bursts. On ROS 2 it keeps one message
//! per topic, since it sizes its subscriptions from a depth DDS does not announce; on ROS 1
//! it keeps ten. Neither says so. So the tests ask three things: that every loss, wherever
//! it happens, is counted exactly; that a bridge set to keep enough (`min_qos_depth`)
//! loses nothing to a reader that keeps up; and that when the reader falls behind, the loss
//! is counted exactly and the client says when it held the bridge back.

#![allow(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

mod support;

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use disrupt_foxglove_ws::{Event, Options, Stats, Status};
use disrupt_ledger::{Finding, Ledger, Tally};
use support::{
    Bridge, JAZZY, JAZZY_DEEP, NOETIC, WAIT, bridge, bridge_with, cdr_string, ros, ros1_string,
    string_schema,
};
use tokio::sync::Mutex;

/// One stress run at a time on each node: two at once would interleave their numbers.
static ROS2_NODE: Mutex<()> = Mutex::const_new(());
static ROS1_NODE: Mutex<()> = Mutex::const_new(());

#[derive(Clone, Copy, PartialEq)]
enum Ros {
    Two,
    One,
}

impl Ros {
    fn encode(self, text: &str) -> Vec<u8> {
        match self {
            Ros::Two => cdr_string(text),
            Ros::One => ros1_string(text),
        }
    }

    fn decode(self, data: &[u8]) -> String {
        // CDR: header, length counting the NUL, text, NUL. ROS 1: length, text.
        let (at, trim) = match self {
            Ros::Two => (4, 1),
            Ros::One => (0, 0),
        };
        let len = u32::from_le_bytes(data[at..at + 4].try_into().expect("a length")) as usize;
        String::from_utf8_lossy(&data[at + 4..at + 4 + len - trim]).into_owned()
    }

    /// Where the message's number sits in a `std_msgs/UInt8MultiArray`: after the layout's
    /// empty list of dimensions, its data offset and the data's length; CDR adds its 4-byte
    /// header in front.
    fn sequence(self, data: &[u8]) -> u64 {
        let at = match self {
            Ros::Two => 16,
            Ros::One => 12,
        };
        u64::from_le_bytes(data[at..at + 8].try_into().expect("a number"))
    }

    fn schemas(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Ros::Two => ("cdr", "std_msgs/msg/String", "ros2msg"),
            Ros::One => ("ros1", "std_msgs/String", "ros1msg"),
        }
    }
}

/// What one run showed.
struct Run {
    sent: u64,
    tally: Tally,
    findings: Vec<Finding>,
    first: u64,
    last: u64,
    held_back: Vec<Duration>,
    statuses: Vec<Status>,
    stats: Stats,
}

impl Run {
    /// Messages that arrived, each once: the ledger counts a duplicate as received too,
    /// and its sequence number was already counted when it first came.
    fn received(&self) -> u64 {
        self.tally.received.saturating_sub(self.tally.duplicates)
    }

    /// Lost before the first message that arrived and after the last: the ledger cannot see
    /// those, since nothing came after them, but the node's count of what it sent can.
    fn lost_at_the_ends(&self) -> u64 {
        (self.first - 1) + (self.sent - self.last)
    }

    fn summary(&self, what: &str) {
        eprintln!(
            "{what}: sent {}, received {}, missing {} inside and {} at the ends (first {}, last {}); late {}, duplicates {}, restarts {}, quiet {}; held back {} times for {:?} (longest {:?}); statuses {:?}",
            self.sent,
            self.received(),
            self.tally.missing,
            self.lost_at_the_ends(),
            self.first,
            self.last,
            self.tally.late,
            self.tally.duplicates,
            self.tally.restarts,
            self.tally.quiet,
            self.stats.held_back,
            self.stats.held_back_for,
            self.stats.longest_hold,
            self.statuses.iter().map(|s| &s.message).collect::<Vec<_>>()
        );
    }
}

/// Asks the node behind `ros` for `count` numbered messages of `size` bytes at `rate` Hz (0
/// for as fast as it can), stops reading for `pause` once they start, then reads until the
/// node says how many it sent.
async fn stress(
    mut ros: Bridge,
    kind: Ros,
    count: u64,
    size: usize,
    rate: u32,
    pause: Duration,
) -> Run {
    let numbered = ros.subscribe("/stress/sequence").await;
    let done = ros.subscribe("/stress/done").await;
    // A run before this one may still be draining through ROS; start once it is quiet.
    let mut quiet = tokio::time::Instant::now();
    while quiet.elapsed() < Duration::from_secs(1) {
        if let Ok(Some(Event::Message(m))) =
            tokio::time::timeout(Duration::from_millis(100), ros.events.recv()).await
            && m.subscription == numbered
        {
            quiet = tokio::time::Instant::now();
        }
    }
    let (encoding, schema, schema_encoding) = kind.schemas();
    let start = ros
        .client
        .advertise(
            "/stress/start",
            encoding,
            Some(string_schema(schema, schema_encoding)),
        )
        .await
        .expect("advertises");
    let run_id = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("after 1970")
        .as_nanos()
        .to_string();
    let command = kind.encode(&format!("{run_id} {count} {size} {rate}"));

    let mut ledger = Ledger::new();
    let mut findings = Vec::new();
    let (mut first, mut last) = (u64::MAX, 0);
    let mut held_back = Vec::new();
    let mut statuses = Vec::new();
    let mut sent = None;
    let mut started = false;
    let mut paused = false;

    // Messages arrive a little out of order, so the node's count can overtake its last few
    // messages: after the count, reading goes on until the numbers have been quiet a second.
    let mut since_number = tokio::time::Instant::now();
    tokio::time::timeout(WAIT * 2, async {
        while sent.is_none() || since_number.elapsed() < Duration::from_secs(1) {
            if !started {
                // The bridge's publisher for the command takes a moment to be matched, so
                // the command is repeated until the numbers start; the node ignores repeats.
                ros.client
                    .publish(start, &command)
                    .await
                    .expect("publishes");
            } else if !paused {
                paused = true;
                tokio::time::sleep(pause).await;
            }
            let wait = match (started, sent) {
                (false, _) => Duration::from_millis(300),
                (true, None) => WAIT,
                (true, Some(_)) => Duration::from_millis(100),
            };
            let Ok(event) = tokio::time::timeout(wait, ros.events.recv()).await else {
                continue;
            };
            match event.expect("the connection stays open") {
                Event::Message(message) if message.subscription == numbered => {
                    started = true;
                    since_number = tokio::time::Instant::now();
                    let number = kind.sequence(&message.data);
                    first = first.min(number);
                    last = last.max(number);
                    findings.extend(ledger.receive(
                        1,
                        message.log_time,
                        message.data.len(),
                        Some(number),
                    ));
                }
                Event::Message(message) if message.subscription == done => {
                    let text = kind.decode(&message.data);
                    if let Some(count) = text.strip_prefix(&format!("{run_id} sent ")) {
                        sent = Some(count.parse::<u64>().expect("a count"));
                    }
                }
                Event::HeldBack { waited, .. } => held_back.push(waited),
                Event::Status(status) => statuses.push(status),
                _ => {}
            }
        }
    })
    .await
    .expect("the run ends and the node says how many it sent");

    Run {
        sent: sent.expect("a count"),
        tally: ledger.tally(1).cloned().unwrap_or_default(),
        findings,
        first,
        last,
        held_back,
        statuses,
        stats: ros.client.stats(),
    }
}

/// Every message the node sent, accounted for: arrived, counted missing by the ledger, or
/// lost at the ends of the run where only the node's count shows it.
fn assert_accounted(run: &Run) {
    assert_eq!(
        run.received() + run.tally.missing + run.lost_at_the_ends(),
        run.sent,
        "received {} + missing {} + lost at the ends {} should be the {} sent",
        run.received(),
        run.tally.missing,
        run.lost_at_the_ends(),
        run.sent
    );
    // What the findings reported adds up to what the tally counts, corrections included.
    let reported: i128 = run
        .findings
        .iter()
        .map(|f| match f {
            Finding::Missing { first, last, .. } => i128::from(last - first + 1),
            Finding::Late { .. } => -1,
            Finding::SequenceUnusable { withdrawn, .. } => -i128::from(*withdrawn),
            _ => 0,
        })
        .sum();
    assert_eq!(
        reported,
        i128::from(run.tally.missing),
        "each loss is reported once"
    );
}

#[tokio::test]
async fn ros2_bridge_keeping_enough_should_deliver_every_message_at_1_khz() {
    if !ros().await {
        return;
    }
    let _node = ROS2_NODE.lock().await;

    let run = stress(
        bridge(JAZZY_DEEP).await,
        Ros::Two,
        3_000,
        1_024,
        1_000,
        Duration::ZERO,
    )
    .await;

    run.summary("ROS 2, bridge keeping 1,000, 3,000 x 1 KiB at 1 kHz");
    assert_eq!(
        (run.received(), run.first, run.last),
        (run.sent, 1, run.sent)
    );
    assert_accounted(&run);
}

#[tokio::test]
async fn ros2_bursts_the_installed_bridge_drops_should_each_be_counted() {
    if !ros().await {
        return;
    }
    let _node = ROS2_NODE.lock().await;

    let run = stress(
        bridge(JAZZY).await,
        Ros::Two,
        3_000,
        1_024,
        1_000,
        Duration::ZERO,
    )
    .await;

    run.summary("ROS 2, bridge as installed, 3,000 x 1 KiB at 1 kHz");
    assert_accounted(&run);
}

#[tokio::test]
async fn ros2_loss_at_a_bridge_held_back_should_be_counted_exactly_and_put_at_a_time() {
    if !ros().await {
        return;
    }
    let _node = ROS2_NODE.lock().await;
    let slow = Options {
        event_capacity: 4,
        ..Options::default()
    };

    // The bridge that keeps enough, so that what is lost is lost to holding it back.
    let run = stress(
        bridge_with(JAZZY_DEEP, slow).await,
        Ros::Two,
        20_000,
        1_024,
        0,
        Duration::from_secs(3),
    )
    .await;

    run.summary("ROS 2, bridge keeping 1,000, 20,000 x 1 KiB at full speed, reader paused 3 s");
    assert!(
        run.received() < run.sent,
        "nothing was lost, so nothing here tests reporting it; raise the load"
    );
    assert_accounted(&run);
    // The bridge says nothing about what it drops; the client says when it held it back.
    assert!(
        run.held_back
            .iter()
            .any(|waited| *waited >= Duration::from_secs(1)),
        "held back {:?}",
        run.held_back
    );
}

#[tokio::test]
async fn ros1_messages_at_100_hz_should_all_arrive() {
    if !ros().await {
        return;
    }
    let _node = ROS1_NODE.lock().await;

    let run = stress(
        bridge(NOETIC).await,
        Ros::One,
        500,
        1_024,
        100,
        Duration::ZERO,
    )
    .await;

    run.summary("ROS 1, 500 x 1 KiB at 100 Hz");
    assert_eq!(
        (run.received(), run.first, run.last),
        (run.sent, 1, run.sent)
    );
    assert_accounted(&run);
}

#[tokio::test]
async fn ros1_bursts_the_bridge_drops_should_each_be_counted() {
    if !ros().await {
        return;
    }
    let _node = ROS1_NODE.lock().await;

    let run = stress(
        bridge(NOETIC).await,
        Ros::One,
        3_000,
        1_024,
        1_000,
        Duration::ZERO,
    )
    .await;

    run.summary("ROS 1, 3,000 x 1 KiB at 1 kHz");
    assert_accounted(&run);
}

#[tokio::test]
async fn ros1_loss_at_a_bridge_held_back_should_be_counted_exactly_and_put_at_a_time() {
    if !ros().await {
        return;
    }
    let _node = ROS1_NODE.lock().await;
    let slow = Options {
        event_capacity: 4,
        ..Options::default()
    };

    let run = stress(
        bridge_with(NOETIC, slow).await,
        Ros::One,
        2_000,
        65_536,
        0,
        Duration::from_secs(3),
    )
    .await;

    run.summary("ROS 1, 2,000 x 64 KiB at full speed, reader paused 3 s");
    assert!(
        run.received() < run.sent,
        "nothing was lost, so nothing here tests reporting it; raise the load"
    );
    assert_accounted(&run);
    assert!(
        run.held_back
            .iter()
            .any(|waited| *waited >= Duration::from_secs(1)),
        "held back {:?}",
        run.held_back
    );
    // The ROS 1 bridge warns "Send buffer limit reached" only when its 10 MB buffer to this
    // client fills; here its ten-message ROS queue dropped first, so it may say nothing.
}
