//! Whether everything a ROS node publishes arrives through rosbridge, and, when it does
//! not, whether the loss is counted. The fixture nodes in `scripts/ros/` publish numbered
//! messages on request and then say how many they sent (`/stress/start`), so what arrived
//! can be checked against what was sent, exactly, as `crates/foxglove-ws/tests/ros_loss.rs`
//! does for foxglove_bridge.
//!
//! These drive the containers hard and share their nodes with every checkout, so run them
//! in turn: `scripts/agents/slot.sh ros -- cargo test -p disrupt-rosbridge --test ros_loss`.
//! What they found is in `docs/learnings.md`.

#![allow(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

mod support;

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use disrupt_ledger::{Finding, Ledger, Tally};
use disrupt_rosbridge::{Event, Level, Options, Qos, Stats, SubscribeOptions};
use serde_json::json;
use support::{Bridge, ROS1, ROS2, WAIT, bridge, bridge_with, ros};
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

    fn string_type(self) -> &'static str {
        match self {
            Ros::Two => "std_msgs/msg/String",
            Ros::One => "std_msgs/String",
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
    bridge_logs: Vec<(Level, String)>,
    stats: Stats,
    took: Duration,
}

impl Run {
    fn received(&self) -> u64 {
        self.tally.received
    }

    /// Lost before the first message that arrived and after the last: the ledger cannot see
    /// those, since nothing came after them, but the node's count of what it sent can.
    fn lost_at_the_ends(&self) -> u64 {
        if self.received() == 0 {
            return self.sent;
        }
        (self.first - 1) + (self.sent - self.last)
    }

    fn summary(&self, what: &str) {
        eprintln!(
            "{what}: sent {}, received {}, missing {} inside and {} at the ends (first {}, last {}); late {}, duplicates {}, restarts {}, quiet {}; held back {} times for {:?} (longest {:?}); took {:?}; rosbridge said {:?}",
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
            self.took,
            self.bridge_logs,
        );
    }
}

/// Asks the node behind `ros` for `count` numbered messages of `size` bytes at `rate` Hz (0
/// for as fast as it can), subscribed as `how`, stops reading for `pause` once they start,
/// then reads until the node says how many it sent.
async fn stress(
    mut ros: Bridge,
    kind: Ros,
    how: &SubscribeOptions,
    (count, size, rate): (u64, usize, u32),
    pause: Duration,
) -> Run {
    let sequence = ros.topic("/stress/sequence").await;
    let numbered = ros
        .client
        .subscribe_with(&[sequence.id], how)
        .await
        .expect("subscribes")[0];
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
    let start = ros
        .client
        .advertise("/stress/start", kind.string_type())
        .await
        .expect("advertises");
    let run_id = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("after 1970")
        .as_nanos()
        .to_string();
    let command = json!({"data": format!("{run_id} {count} {size} {rate}")});

    let mut ledger = Ledger::new();
    let mut findings = Vec::new();
    let (mut first, mut last) = (u64::MAX, 0);
    let mut held_back = Vec::new();
    let mut bridge_logs = Vec::new();
    let mut sent = None;
    let mut started = None;
    let mut paused = false;

    // Messages may arrive out of order, so the node's count can overtake its last few: after
    // the count, reading goes on until the numbers have been quiet a second.
    let mut since_number = tokio::time::Instant::now();
    tokio::time::timeout(WAIT * 4, async {
        while sent.is_none() || since_number.elapsed() < Duration::from_secs(1) {
            if started.is_none() {
                // rosbridge's publisher for the command takes a moment to be matched, so the
                // command is repeated until the numbers start; the node ignores repeats.
                ros.client
                    .publish(start, &command)
                    .await
                    .expect("publishes");
            } else if !paused {
                paused = true;
                tokio::time::sleep(pause).await;
            }
            let wait = match (started, sent) {
                (None, _) => Duration::from_millis(300),
                (Some(_), None) => WAIT,
                (Some(_), Some(_)) => Duration::from_millis(100),
            };
            let Ok(event) = tokio::time::timeout(wait, ros.events.recv()).await else {
                continue;
            };
            match event.expect("the connection stays open") {
                Event::Message(message) if message.subscription == numbered => {
                    started.get_or_insert_with(tokio::time::Instant::now);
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
                Event::BridgeLog { level, text } => bridge_logs.push((level, text)),
                Event::Refused { request, reason } => panic!("{request:?} refused: {reason}"),
                Event::Closed(why) => panic!("closed: {why:?}"),
                _ => {}
            }
        }
    })
    .await
    .expect("the run ends and the node says how many it sent");

    let run = Run {
        sent: sent.expect("a count"),
        tally: ledger.tally(1).cloned().unwrap_or_default(),
        findings,
        first,
        last,
        held_back,
        bridge_logs,
        stats: ros.client.stats(),
        took: started.map(|s| s.elapsed()).unwrap_or_default(),
    };
    ros.client.close().await;
    run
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

/// What a ROS 2 subscription keeps to hold a burst: 1,000 messages, reliably. The fixture
/// publishes reliably, so a reliable subscription is matched with it.
fn deep() -> SubscribeOptions {
    SubscribeOptions {
        qos: Some(Qos {
            depth: Some(1_000),
            reliability: Some("reliable".into()),
            durability: None,
        }),
        ..SubscribeOptions::default()
    }
}

#[tokio::test]
async fn ros2_bursts_lost_by_rosbridges_default_subscription_should_each_be_counted() {
    if !ros().await {
        return;
    }
    let _node = ROS2_NODE.lock().await;

    let run = stress(
        bridge(ROS2).await,
        Ros::Two,
        &SubscribeOptions::default(),
        (3_000, 1_024, 1_000),
        Duration::ZERO,
    )
    .await;

    run.summary("ROS 2, rosbridge's default subscription, 3,000 x 1 KiB at 1 kHz");
    assert_accounted(&run);
}

#[tokio::test]
async fn ros2_deep_reliable_subscription_should_be_counted_at_1_khz() {
    if !ros().await {
        return;
    }
    let _node = ROS2_NODE.lock().await;

    let run = stress(
        bridge(ROS2).await,
        Ros::Two,
        &deep(),
        (3_000, 1_024, 1_000),
        Duration::ZERO,
    )
    .await;

    run.summary("ROS 2, subscription 1,000 deep and reliable, 3,000 x 1 KiB at 1 kHz");
    assert_eq!(
        (run.received(), run.first, run.last),
        (run.sent, 1, run.sent)
    );
    assert_accounted(&run);
}

#[tokio::test]
async fn ros2_loss_while_held_back_should_be_counted_and_put_at_a_time() {
    if !ros().await {
        return;
    }
    let _node = ROS2_NODE.lock().await;
    let slow = Options {
        event_capacity: 4,
        ..Options::default()
    };

    // A rate rosbridge keeps up with, so that what is lost is lost to the pause: 3 s of
    // 64 KiB messages is more than its queue of 1,000 and the sockets' buffers hold.
    let run = stress(
        bridge_with(ROS2, slow).await,
        Ros::Two,
        &deep(),
        (4_000, 65_536, 1_000),
        Duration::from_secs(3),
    )
    .await;

    run.summary("ROS 2, subscription 1,000 deep, 4,000 x 64 KiB at 1 kHz, reader paused 3 s");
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
}

#[tokio::test]
async fn ros2_messages_rosbridge_throttles_should_each_be_counted() {
    if !ros().await {
        return;
    }
    let _node = ROS2_NODE.lock().await;
    let throttled = SubscribeOptions {
        throttle_rate_ms: 10,
        ..deep()
    };

    let run = stress(
        bridge(ROS2).await,
        Ros::Two,
        &throttled,
        (1_000, 1_024, 1_000),
        Duration::ZERO,
    )
    .await;

    run.summary("ROS 2, throttle_rate 10 ms, 1,000 x 1 KiB at 1 kHz");
    assert!(run.received() < run.sent / 2, "{} arrived", run.received());
    assert_accounted(&run);
}

#[tokio::test]
async fn ros2_a_queue_rosbridge_holds_while_throttling_should_drop_its_oldest() {
    if !ros().await {
        return;
    }
    let _node = ROS2_NODE.lock().await;
    let queued = SubscribeOptions {
        throttle_rate_ms: 10,
        queue_length: 100,
        ..deep()
    };

    let run = stress(
        bridge(ROS2).await,
        Ros::Two,
        &queued,
        (1_000, 1_024, 1_000),
        Duration::ZERO,
    )
    .await;

    run.summary("ROS 2, throttle_rate 10 ms and queue_length 100, 1,000 x 1 KiB at 1 kHz");
    // The queue keeps the newest, so the run ends with an unbroken stretch of them.
    assert_eq!(run.last, run.sent);
    assert_accounted(&run);
}

#[tokio::test]
async fn ros1_messages_at_1_khz_should_be_counted() {
    if !ros().await {
        return;
    }
    let _node = ROS1_NODE.lock().await;

    let run = stress(
        bridge(ROS1).await,
        Ros::One,
        &SubscribeOptions::default(),
        (3_000, 1_024, 1_000),
        Duration::ZERO,
    )
    .await;

    run.summary("ROS 1, 3,000 x 1 KiB at 1 kHz");
    assert_eq!(
        (run.received(), run.first, run.last),
        (run.sent, 1, run.sent)
    );
    assert_accounted(&run);
}

#[tokio::test]
async fn ros1_a_reader_held_back_should_be_counted_and_put_at_a_time() {
    if !ros().await {
        return;
    }
    let _node = ROS1_NODE.lock().await;
    let slow = Options {
        event_capacity: 4,
        ..Options::default()
    };

    let run = stress(
        bridge_with(ROS1, slow).await,
        Ros::One,
        &SubscribeOptions::default(),
        (2_000, 65_536, 500),
        Duration::from_secs(3),
    )
    .await;

    run.summary("ROS 1, 2,000 x 64 KiB at 500 Hz, reader paused 3 s");
    assert_accounted(&run);
    assert!(
        run.held_back
            .iter()
            .any(|waited| *waited >= Duration::from_secs(1)),
        "held back {:?}",
        run.held_back
    );
}

#[tokio::test]
async fn ros1_messages_at_500_hz_of_64_kib_should_be_counted() {
    if !ros().await {
        return;
    }
    let _node = ROS1_NODE.lock().await;

    let run = stress(
        bridge(ROS1).await,
        Ros::One,
        &SubscribeOptions::default(),
        (2_000, 65_536, 500),
        Duration::ZERO,
    )
    .await;

    run.summary("ROS 1, 2,000 x 64 KiB at 500 Hz, reader keeping up");
    assert_eq!(run.received(), run.sent);
    assert_accounted(&run);
}

#[tokio::test]
async fn ros2_messages_faster_than_rosbridge_takes_them_should_each_be_counted() {
    if !ros().await {
        return;
    }
    let _node = ROS2_NODE.lock().await;

    let run = stress(
        bridge(ROS2).await,
        Ros::Two,
        &deep(),
        (20_000, 1_024, 0),
        Duration::ZERO,
    )
    .await;

    run.summary("ROS 2, subscription 1,000 deep, 20,000 x 1 KiB at full speed, reader keeping up");
    assert_accounted(&run);
}

#[tokio::test]
async fn ros2_a_short_pause_should_lose_nothing_at_1_khz_of_1_kib() {
    if !ros().await {
        return;
    }
    let _node = ROS2_NODE.lock().await;
    let slow = Options {
        event_capacity: 4,
        ..Options::default()
    };

    let run = stress(
        bridge_with(ROS2, slow).await,
        Ros::Two,
        &deep(),
        (8_000, 1_024, 1_000),
        Duration::from_secs(3),
    )
    .await;

    // rosbridge's queue of 1,000 and the sockets' buffers (OrbStack's forwarding among
    // them) held 3 s of this every time; not asserted, since the buffers are this Mac's.
    run.summary("ROS 2, subscription 1,000 deep, 8,000 x 1 KiB at 1 kHz, reader paused 3 s");
    assert_accounted(&run);
}

#[tokio::test]
async fn ros1_messages_faster_than_rosbridge_takes_them_should_each_be_counted() {
    if !ros().await {
        return;
    }
    let _node = ROS1_NODE.lock().await;

    let run = stress(
        bridge(ROS1).await,
        Ros::One,
        &SubscribeOptions::default(),
        (2_000, 65_536, 0),
        Duration::ZERO,
    )
    .await;

    run.summary("ROS 1, 2,000 x 64 KiB at full speed, reader keeping up");
    assert_accounted(&run);
}

#[tokio::test]
async fn ros1_a_client_held_back_should_stall_the_topic_for_every_client() {
    if !ros().await {
        return;
    }
    let _node = ROS1_NODE.lock().await;
    // Another client of the same rosbridge, subscribed to the same topic, that stops
    // reading: rosbridge on ROS 1 writes to each client under a lock held until the write
    // is done, from the one thread that serves the topic for all of them.
    let mut stuck = bridge_with(
        ROS1,
        Options {
            event_capacity: 1,
            ..Options::default()
        },
    )
    .await;
    let sequence = stuck.topic("/stress/sequence").await;
    stuck
        .client
        .subscribe(&[sequence.id])
        .await
        .expect("subscribes");

    let run = stress(
        bridge(ROS1).await,
        Ros::One,
        &SubscribeOptions::default(),
        (2_000, 65_536, 1_000),
        Duration::ZERO,
    )
    .await;

    run.summary("ROS 1, 2,000 x 64 KiB at 1 kHz, beside a client that reads nothing");
    assert_accounted(&run);
    assert!(
        run.received() < run.sent / 2,
        "{} of {} arrived: rosbridge on ROS 1 no longer stalls a topic for every client \
         when one stops reading, so docs/learnings.md is out of date",
        run.received(),
        run.sent
    );
    drop(stuck);
}

#[tokio::test]
async fn ros2_a_client_that_keeps_up_beside_one_held_back_should_be_counted() {
    if !ros().await {
        return;
    }
    let _node = ROS2_NODE.lock().await;
    let mut stuck = bridge_with(
        ROS2,
        Options {
            event_capacity: 1,
            ..Options::default()
        },
    )
    .await;
    let sequence = stuck.topic("/stress/sequence").await;
    stuck
        .client
        .subscribe(&[sequence.id])
        .await
        .expect("subscribes");

    let run = stress(
        bridge(ROS2).await,
        Ros::Two,
        &deep(),
        (3_000, 65_536, 1_000),
        Duration::ZERO,
    )
    .await;

    run.summary("ROS 2, 3,000 x 64 KiB at 1 kHz, beside a client that reads nothing");
    assert_accounted(&run);
    // rosbridge warns of the other client's full queue, without saying whose; the warning
    // reaches this client because its own queue has room.
    assert!(
        run.bridge_logs
            .iter()
            .any(|(level, text)| *level == Level::Warning && text.starts_with("Write queue full")),
        "{:?}",
        run.bridge_logs
    );
    drop(stuck);
}

#[tokio::test]
async fn ros2_a_message_longer_than_rosbridges_limit_should_never_arrive() {
    if !ros().await {
        return;
    }
    let _node = ROS2_NODE.lock().await;
    // rosbridge 2.7 cannot split a cbor-raw message longer than its max_message_size (10 MB
    // as launched): it drops it and logs the message's bytes as text. The log is not watched
    // here, since a raw subscription to it turns that line into ever longer ones
    // (docs/learnings.md).
    let unwatched = Options {
        watch_log: false,
        ..Options::default()
    };

    let run = stress(
        bridge_with(ROS2, unwatched).await,
        Ros::Two,
        &deep(),
        (2, 11_000_000, 1),
        Duration::ZERO,
    )
    .await;

    run.summary("ROS 2, 2 x 11 MB");
    assert_eq!(run.received(), 0);
    assert_accounted(&run);
}

#[tokio::test]
async fn ros1_a_message_longer_than_10_mb_should_arrive_whole() {
    if !ros().await {
        return;
    }
    let _node = ROS1_NODE.lock().await;

    let run = stress(
        bridge(ROS1).await,
        Ros::One,
        &SubscribeOptions::default(),
        (2, 11_000_000, 1),
        Duration::ZERO,
    )
    .await;

    run.summary("ROS 1, 2 x 11 MB");
    assert_eq!(run.received(), run.sent);
    assert_accounted(&run);
}
