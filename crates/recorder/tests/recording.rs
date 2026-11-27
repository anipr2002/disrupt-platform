//! Recording to real files and playing them back, with a stand-in for the machine
//! connection.

#![expect(clippy::expect_used, reason = "tests")]

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use disrupt_agent::{CallKind, Desk, EpisodeBook, EpisodeMark};
use disrupt_engine::{Engine, SignalId};
use disrupt_machine::{
    Detection, Frame, FrameSystem, Image, Level, LogEntry, LogFilter, Placement, Seen, WORLD,
};
use disrupt_recorder::{
    ALERT, Listing, Machine, RecordError, RecordedSignal, Recordings, Replay, Side, Stretch, Wanted,
};

const BENCH: &str = "bench:8080";

/// A machine connection whose address and log the test sets.
#[derive(Default)]
struct Bench {
    address: Mutex<Option<String>>,
    log: Mutex<Vec<LogEntry>>,
    frames: Mutex<Option<(u64, Arc<FrameSystem>)>>,
    /// What it was told of recordings by hand, in order.
    cameras_recorded: Mutex<Vec<bool>>,
}

impl Bench {
    fn connect(&self) {
        *self.address.lock().expect("lock") = Some(BENCH.to_owned());
    }

    fn disconnect(&self) {
        *self.address.lock().expect("lock") = None;
    }
}

impl Machine for Bench {
    fn address(&self) -> Option<String> {
        self.address.lock().expect("lock").clone()
    }

    fn logs(&self, t0_ns: i64, t1_ns: i64, limit: usize) -> (Vec<LogEntry>, usize) {
        let log = self.log.lock().expect("lock");
        let within: Vec<LogEntry> = log
            .iter()
            .filter(|e| e.t_ns >= t0_ns && e.t_ns <= t1_ns)
            .cloned()
            .collect();
        let total = within.len();
        (within.into_iter().take(limit).collect(), total)
    }

    fn frame_system(&self) -> Option<(u64, Arc<FrameSystem>)> {
        self.frames.lock().expect("lock").clone()
    }

    fn record_cameras(&self, recording: bool) {
        self.cameras_recorded.lock().expect("lock").push(recording);
    }
}

/// A frame system of one camera, `x` millimetres along from the world's origin.
fn camera_at(x: f64) -> FrameSystem {
    FrameSystem {
        frames: vec![Frame {
            name: "cam1".to_owned(),
            parent: WORLD.to_owned(),
            offset: Placement {
                x,
                ..Placement::ORIGIN
            },
            geometry: None,
            model: None,
            inputs: Vec::new(),
            placed_by: None,
        }],
    }
}

struct Rig {
    folder: tempfile::TempDir,
    engine: Arc<Engine>,
    desk: Arc<Desk>,
    bench: Arc<Bench>,
    recordings: Recordings,
    signal: SignalId,
}

fn rig() -> Rig {
    rig_keeping(u64::MAX)
}

/// A rig whose recordings made on their own may take `limit_bytes` in all.
fn rig_keeping(limit_bytes: u64) -> Rig {
    let folder = tempfile::tempdir().expect("temporary folder");
    let engine = Arc::new(Engine::new(1_000));
    let signal = engine.signal(BENCH, "motor1/position", "rev", 1_000);
    let desk = Arc::new(Desk::default());
    let bench = Arc::new(Bench::default());
    let recordings = Recordings::start(
        folder.path(),
        limit_bytes,
        Arc::clone(&engine),
        Arc::clone(&desk),
        Arc::clone(&bench) as Arc<dyn Machine>,
    )
    .expect("recording starts");
    Rig {
        folder,
        engine,
        desk,
        bench,
        recordings,
        signal,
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

/// Waits up to five seconds for `done`.
fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

impl Rig {
    /// Connects the machine and waits until its recording has started.
    fn connect(&self) {
        self.bench.connect();
        wait_for("a recording to start", || {
            self.recordings.status().auto.is_some()
        });
    }

    /// Disconnects the machine and waits until its recording is finished.
    fn disconnect(&self) {
        self.bench.disconnect();
        wait_for("the recording to finish", || {
            self.recordings.status().auto.is_none()
        });
    }

    fn append(&self, t_ns: i64, value: f64) {
        self.engine
            .append(self.signal, &[t_ns], &[value])
            .expect("in order");
    }

    fn list(&self) -> Vec<Listing> {
        self.recordings.list().expect("listed")
    }

    fn only_recording(&self) -> Replay {
        let listed = self.list();
        assert_eq!(listed.len(), 1, "one recording: {listed:?}");
        self.recordings.open(&listed[0].file).expect("opens")
    }
}

/// The samples of the signal `name` in `replay`, as (time, value).
fn samples(replay: &Replay, name: &str) -> Vec<(i64, f64)> {
    let engine = replay.engine();
    let Some(meta) = engine.catalog().into_iter().find(|m| m.name == name) else {
        return Vec::new();
    };
    engine
        .samples_after(meta.id, 0, 1_000)
        .expect("known signal")
        .samples
        .into_iter()
        .map(|s| (s.t_ns, s.value))
        .collect()
}

#[test]
fn a_connected_machine_should_be_recorded_and_played_back() {
    let rig = rig();
    rig.connect();
    rig.append(100, 1.5);
    rig.append(200, 2.5);

    rig.disconnect();

    assert_eq!(
        samples(&rig.only_recording(), "motor1/position"),
        vec![(100, 1.5), (200, 2.5)]
    );
}

#[test]
fn samples_from_before_the_recording_started_should_not_be_in_it() {
    let rig = rig();
    rig.append(10, 9.0);
    rig.connect();
    rig.append(100, 1.0);

    rig.disconnect();

    assert_eq!(
        samples(&rig.only_recording(), "motor1/position"),
        vec![(100, 1.0)]
    );
}

#[test]
fn a_gap_should_be_played_back_as_a_gap() {
    let rig = rig();
    rig.connect();
    rig.append(100, f64::NAN);

    rig.disconnect();

    let played = samples(&rig.only_recording(), "motor1/position");
    assert!(played.len() == 1 && played[0].1.is_nan(), "{played:?}");
}

#[test]
fn a_signal_should_keep_its_unit_and_source_in_the_recording() {
    let rig = rig();
    rig.connect();
    rig.append(100, 1.0);

    rig.disconnect();

    let replay = rig.only_recording();
    let meta = replay
        .engine()
        .catalog()
        .into_iter()
        .find(|m| m.name == "motor1/position")
        .expect("recorded");
    assert_eq!((meta.unit.as_str(), meta.source.as_str()), ("rev", BENCH));
}

#[test]
fn nothing_should_be_recorded_while_no_machine_is_connected() {
    let rig = rig();
    rig.append(100, 1.0);

    std::thread::sleep(Duration::from_millis(600));

    assert_eq!(rig.list(), Vec::new());
}

#[test]
fn a_finished_recording_should_be_listed_with_its_machine_and_times() {
    let rig = rig();
    rig.connect();
    rig.append(100, 1.0);
    rig.append(300, 1.0);

    rig.disconnect();

    let listed = &rig.list()[0];
    assert_eq!(
        (
            listed.machine.as_deref(),
            listed.t0_ns,
            listed.t1_ns,
            listed.kept,
            listed.writing
        ),
        (Some(BENCH), Some(100), Some(300), false, false)
    );
}

#[test]
fn the_recording_being_written_should_be_listed_with_when_it_started() {
    let rig = rig();
    let before = now_ns();
    rig.connect();

    let listed = &rig.list()[0];

    assert!(
        listed.t0_ns.is_some_and(|t0| t0 >= before) && listed.machine.as_deref() == Some(BENCH),
        "{listed:?}"
    );
}

#[test]
fn the_recording_being_written_should_be_listed_as_writing() {
    let rig = rig();
    rig.connect();

    let listed = rig.list();

    assert_eq!(listed.iter().map(|l| l.writing).collect::<Vec<_>>(), [true]);
}

#[test]
fn a_recording_started_by_hand_should_be_kept_under_its_name() {
    let rig = rig();
    rig.connect();
    let file = rig.recordings.record("arm test").expect("starts");
    rig.append(100, 1.0);

    let ended = rig.recordings.end().expect("ends");

    let listed = rig.list();
    let mine = listed.iter().find(|l| l.kept).expect("kept");
    assert_eq!(
        (ended.as_deref(), mine.file.as_str(), mine.name.as_str()),
        (Some(file.as_str()), "kept/arm test.mcap", "arm test")
    );
}

#[test]
fn a_recording_started_by_hand_should_hold_what_happened_while_it_ran() {
    let rig = rig();
    rig.connect();
    rig.append(100, 1.0);
    let file = rig.recordings.record("run").expect("starts");
    rig.append(200, 2.0);
    rig.recordings.end().expect("ends");
    rig.append(300, 3.0);

    let replay = rig.recordings.open(&file).expect("opens");

    assert_eq!(samples(&replay, "motor1/position"), vec![(200, 2.0)]);
}

#[test]
fn recording_by_hand_should_be_refused_with_no_machine_connected() {
    let rig = rig();

    let refused = rig.recordings.record("run");

    assert!(
        matches!(refused, Err(RecordError::NothingToRecord)),
        "{refused:?}"
    );
}

#[test]
fn recording_by_hand_should_be_refused_while_one_is_going() {
    let rig = rig();
    rig.connect();
    rig.recordings.record("first").expect("starts");

    let refused = rig.recordings.record("second");

    assert!(
        matches!(refused, Err(RecordError::AlreadyRecording { ref name }) if name == "first"),
        "{refused:?}"
    );
}

#[test]
fn a_recording_started_by_hand_should_end_when_the_machine_disconnects() {
    let rig = rig();
    rig.connect();
    rig.recordings.record("run").expect("starts");

    rig.disconnect();

    wait_for("the recording to end", || {
        rig.recordings.status().named.is_none()
    });
}

impl Rig {
    /// What the machine was told of recordings by hand, in order.
    fn cameras_recorded(&self) -> Vec<bool> {
        self.bench.cameras_recorded.lock().expect("lock").clone()
    }
}

#[test]
fn a_recording_by_hand_should_have_every_camera_taken_while_it_runs() {
    let rig = rig();
    rig.connect();
    rig.recordings.record("run").expect("starts");
    wait_for("the machine to be told it is on", || {
        rig.cameras_recorded() == [true]
    });

    rig.recordings.end().expect("ends");

    wait_for("the machine to be told it is off", || {
        rig.cameras_recorded() == [true, false]
    });
}

#[test]
fn a_recording_by_hand_ended_by_a_disconnect_should_stop_taking_every_camera() {
    let rig = rig();
    rig.connect();
    rig.recordings.record("run").expect("starts");

    rig.disconnect();

    wait_for("the machine to be told", || {
        rig.cameras_recorded() == [true, false]
    });
}

#[test]
fn recording_on_its_own_should_not_take_every_camera() {
    let rig = rig();
    rig.connect();

    rig.disconnect();

    assert_eq!(rig.cameras_recorded(), Vec::<bool>::new());
}

#[test]
fn keeping_the_recording_being_written_should_lose_and_repeat_nothing() {
    let rig = rig();
    rig.connect();
    rig.append(100, 1.0);
    let current = rig.recordings.status().auto.expect("recording").file;

    let kept = rig.recordings.keep(&current).expect("kept");
    rig.append(200, 2.0);
    rig.disconnect();

    let before = rig.recordings.open(&kept).expect("opens");
    let after_file = rig
        .list()
        .into_iter()
        .find(|l| !l.kept)
        .expect("the one carrying on")
        .file;
    let after = rig.recordings.open(&after_file).expect("opens");
    assert_eq!(
        (
            samples(&before, "motor1/position"),
            samples(&after, "motor1/position")
        ),
        (vec![(100, 1.0)], vec![(200, 2.0)])
    );
}

#[test]
fn keeping_a_finished_recording_should_move_it_to_the_kept_ones() {
    let rig = rig();
    rig.connect();
    rig.append(100, 1.0);
    rig.disconnect();
    let file = rig.list()[0].file.clone();

    let kept = rig.recordings.keep(&file).expect("kept");

    assert_eq!(
        (kept.starts_with("kept/"), rig.list()[0].kept),
        (true, true)
    );
}

#[test]
fn keeping_should_refuse_a_recording_that_is_already_kept() {
    let rig = rig();
    rig.connect();
    let file = rig.recordings.record("mine").expect("starts");
    rig.recordings.end().expect("ends");

    assert!(matches!(
        rig.recordings.keep(&file),
        Err(RecordError::NoSuchRecording { .. })
    ));
}

#[test]
fn an_agents_call_should_be_played_back() {
    let rig = rig();
    rig.connect();
    let call = rig.desk.begin(
        "claude",
        "control",
        "Set motor1's power to 30 %".to_owned(),
        serde_json::json!({"component": "motor1"}),
        None,
    );
    rig.desk.finish(call, Ok("Done".to_owned()));

    rig.disconnect();

    let (calls, _) = rig.only_recording().calls(0, i64::MAX, 10);
    assert_eq!(
        calls
            .iter()
            .map(|c| (c.words.as_str(), c.outcome.as_str()))
            .collect::<Vec<_>>(),
        vec![("Set motor1's power to 30 %", "Done")]
    );
}

#[test]
fn the_operator_holding_agents_and_allowing_them_again_should_be_played_back() {
    let rig = rig();
    rig.connect();
    rig.desk.hold();
    rig.desk.allow_again();

    rig.disconnect();

    let (calls, _) = rig.only_recording().calls(0, i64::MAX, 10);
    assert_eq!(
        calls
            .iter()
            .map(|c| (c.kind, c.agent.as_str()))
            .collect::<Vec<_>>(),
        vec![
            (CallKind::Hold, disrupt_agent::OPERATOR),
            (CallKind::Allow, disrupt_agent::OPERATOR)
        ]
    );
}

#[test]
fn the_machines_log_should_be_played_back() {
    let rig = rig();
    rig.connect();
    rig.bench.log.lock().expect("lock").push(LogEntry {
        t_ns: now_ns(),
        level: Level::Warn,
        logger: "rdk".to_owned(),
        caller: "motor.go:10".to_owned(),
        message: "motor1 is hot".to_owned(),
        fields: None,
    });

    rig.disconnect();

    let (entries, total) = rig.only_recording().logs(0, i64::MAX, 10);
    assert_eq!(
        (total, entries[0].message.as_str(), entries[0].level),
        (1, "motor1 is hot", Level::Warn)
    );
}

#[test]
fn a_played_back_log_should_be_searched_like_a_live_one() {
    let rig = rig();
    rig.connect();
    {
        let mut log = rig.bench.log.lock().expect("lock");
        for (level, message) in [
            (Level::Info, "built motor1"),
            (Level::Warn, "motor1 is hot"),
            (Level::Error, "board gone"),
        ] {
            log.push(LogEntry {
                t_ns: now_ns(),
                level,
                logger: "rdk".to_owned(),
                caller: "motor.go:10".to_owned(),
                message: message.to_owned(),
                fields: None,
            });
        }
    }

    rig.disconnect();

    let filter = LogFilter {
        min_level: Some(Level::Warn),
        text: "MOTOR".to_owned(),
    };
    let (entries, total) = rig.only_recording().logs_matching(0, i64::MAX, 10, &filter);
    assert_eq!((total, entries[0].message.as_str()), (1, "motor1 is hot"));
}

fn picture(source: &str, bytes: &[u8]) -> Image {
    Image {
        source: source.to_owned(),
        mime: "image/jpeg".to_owned(),
        bytes: bytes.to_vec(),
    }
}

#[test]
fn a_picture_should_be_played_back_at_the_time_it_was_taken() {
    let rig = rig();
    rig.connect();
    rig.recordings
        .picture("cam1", 1_000, &picture("color", b"one"));
    rig.recordings
        .picture("cam1", 2_000, &picture("color", b"two"));

    rig.disconnect();

    let shown = rig
        .only_recording()
        .picture("cam1", None, 1_500)
        .expect("readable")
        .expect("a picture that old");
    assert_eq!((shown.t_ns, shown.image.bytes), (1_000, b"one".to_vec()));
}

#[test]
fn no_picture_should_be_played_back_before_the_first() {
    let rig = rig();
    rig.connect();
    rig.recordings
        .picture("cam1", 1_000, &picture("color", b"one"));

    rig.disconnect();

    assert_eq!(
        rig.only_recording()
            .picture("cam1", None, 999)
            .expect("readable"),
        None
    );
}

#[test]
fn a_picture_should_be_played_back_from_the_sensor_asked_for() {
    let rig = rig();
    rig.connect();
    rig.recordings
        .picture("cam1", 1_000, &picture("color", b"c"));
    rig.recordings
        .picture("cam1", 1_001, &picture("depth", b"d"));

    rig.disconnect();

    let shown = rig
        .only_recording()
        .picture("cam1", Some("color"), 2_000)
        .expect("readable")
        .expect("a picture");
    assert_eq!(
        (shown.image.bytes, shown.sources),
        (b"c".to_vec(), vec!["color".to_owned(), "depth".to_owned()])
    );
}

fn seen(label: &str) -> Seen {
    Seen {
        service: "finder".to_owned(),
        detections: vec![Detection {
            label: label.to_owned(),
            confidence: 0.92,
            pixels: Some([80, 120, 239, 279]),
            fractions: Some([0.125, 0.25, 0.375, 0.5]),
        }],
        classifications: Vec::new(),
        problem: None,
    }
}

#[test]
fn a_picture_should_be_played_back_with_what_a_vision_service_found_in_it() {
    let rig = rig();
    rig.connect();
    rig.recordings
        .seen_picture("cam1", 1_000, &picture("color", b"one"), &seen("cup"));
    rig.recordings
        .seen_picture("cam1", 2_000, &picture("color", b"two"), &seen("bowl"));

    rig.disconnect();

    let replay = rig.only_recording();
    let first = replay.picture("cam1", None, 1_999).expect("readable");
    let second = replay.picture("cam1", None, 2_000).expect("readable");
    assert_eq!(
        first.map(|p| (p.image.bytes, p.seen)),
        Some((b"one".to_vec(), Some(seen("cup"))))
    );
    assert_eq!(
        second.map(|p| (p.image.bytes, p.seen)),
        Some((b"two".to_vec(), Some(seen("bowl"))))
    );
}

#[test]
fn a_picture_taken_without_a_vision_service_should_be_played_back_with_nothing_found() {
    let rig = rig();
    rig.connect();
    rig.recordings
        .seen_picture("cam1", 1_000, &picture("color", b"one"), &seen("cup"));
    rig.recordings
        .picture("cam1", 2_000, &picture("color", b"two"));

    rig.disconnect();

    let shown = rig
        .only_recording()
        .picture("cam1", None, 2_500)
        .expect("readable")
        .expect("a picture");
    assert_eq!((shown.image.bytes, shown.seen), (b"two".to_vec(), None));
}

#[test]
fn what_a_vision_service_found_should_not_count_as_a_camera() {
    let rig = rig();
    rig.connect();
    rig.recordings
        .seen_picture("cam1", 1_000, &picture("", b"x"), &seen("cup"));

    rig.disconnect();

    assert_eq!(rig.only_recording().cameras(), vec!["cam1".to_owned()]);
}

#[test]
fn a_recording_should_name_its_cameras() {
    let rig = rig();
    rig.connect();
    rig.recordings.picture("cam1", 1_000, &picture("", b"x"));

    rig.disconnect();

    assert_eq!(rig.only_recording().cameras(), vec!["cam1".to_owned()]);
}

#[test]
fn finishing_should_finish_the_recording_being_written() {
    let rig = rig();
    rig.connect();
    rig.append(100, 1.0);

    rig.recordings.finish();

    let reopened = Recordings::start(
        rig.folder.path(),
        u64::MAX,
        Arc::clone(&rig.engine),
        Arc::clone(&rig.desk),
        Arc::new(Bench::default()) as Arc<dyn Machine>,
    )
    .expect("starts again");
    let listed = reopened.list().expect("listed");
    assert_eq!(
        (listed.len(), listed[0].problem.as_deref(), listed[0].t0_ns),
        (1, None, Some(100))
    );
}

#[test]
fn recording_turned_off_should_refuse_to_list() {
    assert!(matches!(Recordings::off().list(), Err(RecordError::Off)));
}

#[test]
fn opening_should_refuse_a_name_that_is_not_a_recording() {
    let rig = rig();

    assert!(matches!(
        rig.recordings.open("../../etc/passwd"),
        Err(RecordError::NoSuchRecording { .. })
    ));
}

/// The topics of the messages in the recording `file`, in the order they are stored.
fn topics_in(rig: &Rig, file: &str) -> Vec<(String, serde_json::Value)> {
    let bytes = std::fs::read(rig.folder.path().join(file)).expect("readable");
    mcap::MessageStream::new(&bytes)
        .expect("a recording")
        .map(|message| {
            let message = message.expect("a message");
            (
                message.channel.topic.clone(),
                serde_json::from_slice(&message.data).expect("JSON"),
            )
        })
        .collect()
}

#[test]
fn the_operators_commands_and_stops_should_be_in_the_recording() {
    let rig = rig();
    rig.connect();
    rig.recordings.command(
        "motor1",
        &disrupt_machine::Command::MotorPower { power: 0.25 },
    );
    rig.recordings
        .do_command("generic1", &serde_json::json!({"ping": 1}));
    rig.recordings.stop();
    let file = rig.recordings.status().auto.expect("recording").file;

    rig.disconnect();

    let found: Vec<(String, serde_json::Value)> = topics_in(&rig, &file)
        .into_iter()
        .filter(|(topic, _)| topic.starts_with("/machine/"))
        .collect();
    assert_eq!(
        found
            .iter()
            .map(|(topic, message)| (topic.as_str(), message["method"].as_str()))
            .collect::<Vec<_>>(),
        vec![
            ("/machine/commands", Some("SetPower")),
            ("/machine/commands", Some("DoCommand")),
            ("/machine/stops", None),
        ]
    );
}

#[test]
fn signals_should_be_played_back_in_the_order_they_were_first_recorded() {
    let rig = rig();
    let names = ["b/one", "a/two", "d/three", "c/four", "e/five"];
    let ids: Vec<SignalId> = names
        .iter()
        .map(|name| rig.engine.signal(BENCH, name, "", 100))
        .collect();
    rig.connect();
    for (t, id) in ids.iter().enumerate() {
        rig.engine
            .append(*id, &[t as i64 * 10], &[1.0])
            .expect("in order");
        // One tick each, so each signal's channel is added after the one before.
        std::thread::sleep(Duration::from_millis(300));
    }

    rig.disconnect();

    let played: Vec<String> = rig
        .only_recording()
        .engine()
        .catalog()
        .into_iter()
        .map(|meta| meta.name)
        .filter(|name| names.contains(&name.as_str()))
        .collect();
    assert_eq!(played, names);
}

#[test]
fn an_episode_should_be_listed_with_the_finished_recording_that_holds_it() {
    let rig = rig();
    rig.connect();
    rig.append(100, 1.0);
    rig.append(300, 1.0);
    rig.disconnect();

    let marked = rig
        .recordings
        .mark_episode(BENCH, "overshoot", 150, 250)
        .expect("marked");

    assert_eq!(rig.list()[0].episodes, vec![marked]);
}

#[test]
fn an_episode_outside_a_recording_should_not_be_listed_with_it() {
    let rig = rig();
    rig.connect();
    rig.append(100, 1.0);
    rig.append(300, 1.0);
    rig.disconnect();

    rig.recordings
        .mark_episode(BENCH, "later", 400, 500)
        .expect("marked");
    rig.recordings
        .mark_episode("other:8080", "elsewhere", 150, 250)
        .expect("marked");

    assert!(rig.list()[0].episodes.is_empty());
}

#[test]
fn an_episode_should_be_listed_with_the_recording_being_written() {
    let rig = rig();
    rig.connect();
    let now = now_ns();

    let marked = rig
        .recordings
        .mark_episode(BENCH, "", now, now + 1)
        .expect("marked");

    assert_eq!(rig.list()[0].episodes, vec![marked]);
}

#[test]
fn an_episode_begun_should_show_as_open_until_it_is_ended() {
    let rig = rig();
    rig.connect();
    let before = now_ns();

    let open = rig.recordings.begin_episode("grasp").expect("begun");
    let shown = rig.recordings.status().episode;
    let ended = rig.recordings.end_episode().expect("ended");

    assert_eq!(shown, Some(open));
    assert_eq!(rig.recordings.status().episode, None);
    assert!(
        ended.name == "grasp"
            && ended.machine == BENCH
            && ended.t0_ns >= before
            && ended.t1_ns > ended.t0_ns,
        "{ended:?}"
    );
    assert_eq!(
        rig.recordings.episodes(BENCH, before, now_ns()),
        vec![ended]
    );
}

#[test]
fn an_episode_should_not_be_begun_with_no_machine_connected() {
    let rig = rig();

    assert!(matches!(
        rig.recordings.begin_episode("grasp"),
        Err(RecordError::NoMachine)
    ));
}

#[test]
fn an_episode_left_open_should_end_when_the_machine_disconnects() {
    let rig = rig();
    rig.connect();
    let open = rig.recordings.begin_episode("").expect("begun");

    rig.disconnect();

    wait_for("the episode to end", || {
        rig.recordings.status().episode.is_none()
    });
    let kept = rig.recordings.episodes(BENCH, 0, i64::MAX);
    assert_eq!(
        kept.iter().map(|e| (e.id, e.t0_ns)).collect::<Vec<_>>(),
        vec![(open.id, open.started_ns)]
    );
}

#[test]
fn an_episode_left_open_should_end_when_the_app_closes() {
    let rig = rig();
    rig.connect();
    let open = rig.recordings.begin_episode("").expect("begun");

    rig.recordings.finish();

    assert_eq!(
        rig.recordings
            .episodes(BENCH, 0, i64::MAX)
            .iter()
            .map(|e| e.id)
            .collect::<Vec<_>>(),
        vec![open.id]
    );
}

#[test]
fn a_recording_with_no_episode_should_be_deleted_to_make_room() {
    let rig = rig_keeping(0);
    rig.connect();
    rig.append(100, 1.0);

    rig.disconnect();

    assert!(rig.list().is_empty());
}

#[test]
fn a_recording_that_holds_an_episode_should_not_be_deleted_to_make_room() {
    let rig = rig_keeping(0);
    rig.connect();
    let open = rig.recordings.begin_episode("keep me").expect("begun");
    // Inside the episode, by this computer's clock, as real samples are.
    rig.append(open.started_ns + 1, 1.0);
    rig.recordings.end_episode().expect("ended");

    rig.disconnect();

    let listed = rig.list();
    assert_eq!(
        listed
            .iter()
            .map(|l| (l.kept, l.episodes.len()))
            .collect::<Vec<_>>(),
        vec![(false, 1)]
    );
}

#[test]
fn deleting_an_episode_should_let_its_recording_be_deleted_to_make_room() {
    let rig = rig_keeping(0);
    rig.connect();
    let open = rig.recordings.begin_episode("").expect("begun");
    rig.append(open.started_ns + 1, 1.0);
    let episode = rig.recordings.end_episode().expect("ended");
    rig.disconnect();

    rig.recordings.delete_episode(episode.id).expect("deleted");
    // Room is made again when the next recording finishes.
    rig.connect();
    rig.disconnect();

    assert!(rig.list().is_empty());
}

#[test]
fn an_episode_should_be_renamed_where_it_is_listed() {
    let rig = rig();
    rig.connect();
    rig.append(100, 1.0);
    rig.append(300, 1.0);
    rig.disconnect();
    let marked = rig
        .recordings
        .mark_episode(BENCH, "", 150, 250)
        .expect("marked");

    rig.recordings
        .rename_episode(marked.id, "stall")
        .expect("renamed");

    assert_eq!(rig.list()[0].episodes[0].name, "stall");
}

#[test]
fn episodes_should_be_refused_while_recording_is_turned_off() {
    let off = Recordings::off();

    assert!(matches!(
        off.mark_episode(BENCH, "", 1, 2),
        Err(RecordError::Off)
    ));
    assert!(off.episodes(BENCH, 0, 10).is_empty());
}

#[test]
fn an_agent_should_mark_an_episode_with_a_note_and_find_it_again() {
    let rig = rig();
    let book: &dyn EpisodeBook = &rig.recordings;

    let booked = book
        .mark(EpisodeMark {
            machine: BENCH.to_owned(),
            name: "attempt 3".to_owned(),
            note: "overshot by 4%".to_owned(),
            by: "Claude Code".to_owned(),
            t0_ns: 150,
            t1_ns: 250,
        })
        .expect("marked");

    assert_eq!(book.within(BENCH, 0, 1_000), vec![booked.clone()]);
    let kept = &rig.recordings.episodes(BENCH, 0, 1_000)[0];
    assert_eq!(
        (kept.note.as_str(), kept.by.as_str()),
        ("overshot by 4%", "Claude Code")
    );
}

#[test]
fn an_agent_should_be_told_why_an_episode_was_not_marked() {
    let rig = rig();
    let book: &dyn EpisodeBook = &rig.recordings;

    let refused = book.mark(EpisodeMark {
        machine: BENCH.to_owned(),
        name: String::new(),
        note: String::new(),
        by: "Claude Code".to_owned(),
        t0_ns: 250,
        t1_ns: 150,
    });

    assert_eq!(
        refused,
        Err("an episode must end after it begins".to_owned())
    );
}

fn above(value: f64) -> Wanted {
    Wanted {
        signal: "motor1/position".to_owned(),
        side: Side::Above,
        value,
    }
}

impl Rig {
    /// Records one connection during which the signal took `samples`.
    fn record(&self, samples: &[(i64, f64)]) {
        self.connect();
        for &(t_ns, value) in samples {
            self.append(t_ns, value);
        }
        self.disconnect();
    }
}

#[test]
fn finding_should_give_each_stretch_above_the_value_in_a_recording() {
    let rig = rig();
    rig.record(&[(100, 1.0), (200, 2.5), (300, 3.5), (400, 1.0), (500, 2.2)]);

    let search = rig.recordings.find(&above(2.0), 10).expect("searched");

    let found = &search.found[0];
    assert_eq!(
        (found.file.as_str(), found.unit.as_str(), found.more),
        (rig.list()[0].file.as_str(), "rev", 0)
    );
    assert_eq!(
        found.stretches,
        vec![
            Stretch {
                t0_ns: 200,
                t1_ns: 400,
                extreme: 3.5
            },
            Stretch {
                t0_ns: 500,
                t1_ns: 500,
                extreme: 2.2
            },
        ]
    );
}

#[test]
fn finding_should_look_below_the_value_when_asked() {
    let rig = rig();
    rig.record(&[(100, 1.0), (200, -2.0), (300, 1.0)]);
    let wanted = Wanted {
        side: Side::Below,
        ..above(0.0)
    };

    let search = rig.recordings.find(&wanted, 10).expect("searched");

    assert_eq!(
        search.found[0].stretches,
        vec![Stretch {
            t0_ns: 200,
            t1_ns: 300,
            extreme: -2.0
        }]
    );
}

#[test]
fn finding_should_search_every_recording_newest_first() {
    let rig = rig();
    rig.record(&[(100, 3.0), (200, 1.0)]);
    rig.record(&[(300, 1.0), (400, 1.0)]);
    rig.record(&[(500, 1.0), (600, 4.0)]);

    let search = rig.recordings.find(&above(2.0), 10).expect("searched");

    let firsts: Vec<i64> = search
        .found
        .iter()
        .map(|found| found.stretches[0].t0_ns)
        .collect();
    assert_eq!(
        (firsts, search.searched, search.unread),
        (vec![600, 100], 3, 0)
    );
}

#[test]
fn finding_should_count_the_stretches_past_the_limit() {
    let rig = rig();
    rig.record(&[(100, 3.0), (200, 1.0), (300, 3.0), (400, 1.0), (500, 3.0)]);

    let search = rig.recordings.find(&above(2.0), 2).expect("searched");

    assert_eq!(
        (search.found[0].stretches.len(), search.found[0].more),
        (2, 1)
    );
}

#[test]
fn finding_should_not_search_a_recording_without_the_signal() {
    let rig = rig();
    rig.record(&[(100, 3.0)]);
    let wanted = Wanted {
        signal: "motor2/position".to_owned(),
        ..above(2.0)
    };

    let search = rig.recordings.find(&wanted, 10).expect("searched");

    assert_eq!(
        (search.found.len(), search.searched, search.unread),
        (0, 0, 0)
    );
}

#[test]
fn finding_should_say_the_recording_being_written_was_not_searched() {
    let rig = rig();
    rig.connect();
    rig.append(100, 3.0);

    let search = rig.recordings.find(&above(2.0), 10).expect("searched");

    assert_eq!(
        (
            search.found.len(),
            search.searched,
            search.writing,
            search.unread
        ),
        (0, 0, 1, 0)
    );
}

#[test]
fn finding_should_be_refused_with_recording_turned_off() {
    let result = Recordings::off().find(&above(2.0), 10);

    assert!(matches!(result, Err(RecordError::Off)), "{result:?}");
}

#[test]
fn the_signals_recorded_should_be_named_with_their_units() {
    let rig = rig();
    rig.record(&[(100, 3.0)]);

    let signals = rig.recordings.recorded_signals().expect("listed");

    assert_eq!(
        signals,
        vec![RecordedSignal {
            name: "motor1/position".to_owned(),
            unit: "rev".to_owned()
        }]
    );
}

/// One second, in the nanoseconds samples are timed in.
const S: i64 = 1_000_000_000;

impl Rig {
    fn append_all(&self, samples: &[(i64, f64)]) {
        for &(t_ns, value) in samples {
            self.append(t_ns, value);
        }
    }

    /// Every episode of the machine.
    fn episodes(&self) -> Vec<disrupt_recorder::Episode> {
        self.recordings.episodes(BENCH, 0, i64::MAX)
    }
}

#[test]
fn an_alert_should_mark_an_episode_once_the_signal_has_come_back_for_a_second() {
    let rig = rig();
    rig.connect();
    rig.recordings.add_alert(BENCH, &above(2.0)).expect("set");

    rig.append_all(&[
        (S, 1.0),
        (2 * S, 3.0),
        (3 * S, 4.0),
        (4 * S, 1.0),
        (6 * S, 1.0),
    ]);

    wait_for("the alert to mark an episode", || {
        !rig.episodes().is_empty()
    });
    let episode = &rig.episodes()[0];
    assert_eq!(
        (
            episode.name.as_str(),
            episode.note.as_str(),
            episode.by.as_str(),
            episode.t0_ns,
            episode.t1_ns
        ),
        (
            "motor1/position above 2 rev",
            "peak 4 rev",
            ALERT,
            2 * S,
            4 * S
        )
    );
}

#[test]
fn an_alert_should_say_since_when_its_signal_has_been_past_the_value() {
    let rig = rig();
    rig.connect();
    let alert = rig.recordings.add_alert(BENCH, &above(2.0)).expect("set");

    rig.append_all(&[(S, 1.0), (2 * S, 3.0)]);

    wait_for("the alert to trip", || {
        rig.recordings.alerts(BENCH)[0].since_ns.is_some()
    });
    let watching = &rig.recordings.alerts(BENCH)[0];
    assert_eq!((&watching.alert, watching.since_ns), (&alert, Some(2 * S)));
}

#[test]
fn an_alert_should_not_look_at_samples_from_before_it_was_set() {
    let rig = rig();
    rig.connect();
    rig.append_all(&[(S, 3.0), (2 * S, 1.0), (4 * S, 1.0)]);

    rig.recordings.add_alert(BENCH, &above(2.0)).expect("set");
    rig.append_all(&[(5 * S, 1.0), (7 * S, 1.0)]);

    // Several ticks of the recorder, which would have marked it by now.
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(rig.episodes(), Vec::new());
}

#[test]
fn an_alert_should_mark_the_stretch_under_way_when_the_machine_disconnects() {
    let rig = rig();
    rig.connect();
    rig.recordings.add_alert(BENCH, &above(2.0)).expect("set");
    rig.append_all(&[(S, 3.0), (2 * S, 4.0)]);
    wait_for("the alert to trip", || {
        rig.recordings.alerts(BENCH)[0].since_ns.is_some()
    });

    rig.disconnect();

    wait_for("the alert to mark an episode", || {
        !rig.episodes().is_empty()
    });
    let episode = &rig.episodes()[0];
    assert_eq!((episode.t0_ns, episode.t1_ns), (S, 2 * S));
    assert_eq!(rig.recordings.alerts(BENCH)[0].since_ns, None);
}

#[test]
fn an_alert_deleted_should_mark_nothing_more() {
    let rig = rig();
    rig.connect();
    let alert = rig.recordings.add_alert(BENCH, &above(2.0)).expect("set");

    rig.recordings.delete_alert(alert.id).expect("deleted");
    rig.append_all(&[(S, 3.0), (2 * S, 1.0), (4 * S, 1.0)]);

    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(
        (rig.episodes(), rig.recordings.alerts(BENCH)),
        (Vec::new(), Vec::new())
    );
}

#[test]
fn an_alert_should_not_be_set_with_recording_turned_off() {
    let off = Recordings::off();

    let result = off.add_alert(BENCH, &above(2.0));

    assert!(matches!(result, Err(RecordError::Off)), "{result:?}");
    assert!(off.alerts(BENCH).is_empty());
}

/// A cloud of `count` points along a line, coloured by their place on it.
fn line_of(count: usize) -> Arc<disrupt_engine::cloud::Cloud> {
    let points = disrupt_engine::cloud::Points {
        positions: (0..count).map(|i| [i as f32 * 0.01, 0.5, 1.0]).collect(),
        colours: Some((0..count).map(|i| [i as u8, 0, 255]).collect()),
    };
    Arc::new(disrupt_engine::cloud::Cloud::new(points).expect("one colour per point"))
}

#[test]
fn a_cloud_should_be_played_back_at_the_time_it_was_taken() {
    let rig = rig();
    rig.connect();
    let first = line_of(10);
    rig.recordings.cloud("cam1", 1_000, &first);
    rig.recordings.cloud("cam1", 2_000, &line_of(20));

    rig.disconnect();

    let shown = rig
        .only_recording()
        .cloud("cam1", 1_500)
        .expect("readable")
        .expect("a cloud that old");
    assert_eq!((shown.t_ns, shown.cloud.points()), (1_000, first.points()));
}

#[test]
fn no_cloud_should_be_played_back_before_the_first() {
    let rig = rig();
    rig.connect();
    rig.recordings.cloud("cam1", 1_000, &line_of(10));

    rig.disconnect();

    assert!(
        rig.only_recording()
            .cloud("cam1", 999)
            .expect("readable")
            .is_none()
    );
}

#[test]
fn a_recording_should_name_the_cameras_it_holds_clouds_of() {
    let rig = rig();
    rig.connect();
    rig.recordings.picture("cam1", 1_000, &picture("", b"x"));
    rig.recordings.cloud("depth1", 1_000, &line_of(3));

    rig.disconnect();

    let replay = rig.only_recording();
    assert_eq!(
        (replay.clouds(), replay.cameras()),
        (vec!["depth1".to_owned()], vec!["cam1".to_owned()])
    );
}

#[test]
fn a_recording_should_keep_the_machines_frame_system() {
    let rig = rig();
    *rig.bench.frames.lock().expect("lock") = Some((1, Arc::new(camera_at(500.0))));
    rig.connect();
    rig.append(100, 1.0);

    rig.disconnect();

    assert_eq!(rig.only_recording().frame_system(), Some(&camera_at(500.0)));
}

#[test]
fn a_recording_should_keep_the_frame_system_the_machine_had_last() {
    let rig = rig();
    *rig.bench.frames.lock().expect("lock") = Some((1, Arc::new(camera_at(500.0))));
    rig.connect();
    rig.append(100, 1.0);
    // Long enough for the recorder to have written the first one.
    std::thread::sleep(Duration::from_millis(400));
    *rig.bench.frames.lock().expect("lock") = Some((2, Arc::new(camera_at(900.0))));
    std::thread::sleep(Duration::from_millis(400));

    rig.disconnect();

    assert_eq!(rig.only_recording().frame_system(), Some(&camera_at(900.0)));
}

#[test]
fn a_recording_of_a_machine_with_no_frames_should_keep_no_frame_system() {
    let rig = rig();
    rig.connect();
    rig.append(100, 1.0);

    rig.disconnect();

    assert_eq!(rig.only_recording().frame_system(), None);
}

/// What a segmenter found: a crate of `points` points along a line and a ball with
/// none, in `cam1`'s frame, the crate's box `height` millimetres high.
fn segments_of(points: usize, height: f64) -> Arc<disrupt_machine::Segments> {
    use disrupt_engine::segments::Segment;
    use disrupt_machine::{Geometry, Rotation, Shape};
    let shape = |label: &str, shape| Geometry {
        label: label.to_owned(),
        center: Placement {
            x: 0.0,
            y: 0.0,
            z: 600.0,
            rotation: Rotation::NONE,
        },
        shape,
    };
    let empty = disrupt_engine::cloud::Points {
        positions: Vec::new(),
        colours: None,
    };
    Arc::new(disrupt_machine::Segments {
        service: "segmenter".to_owned(),
        objects: vec![
            Segment {
                label: "crate".to_owned(),
                frame: "cam1".to_owned(),
                geometries: vec![shape(
                    "crate",
                    Shape::Box {
                        x: 200.0,
                        y: 100.0,
                        z: height,
                    },
                )],
                cloud: line_of(points),
            },
            Segment {
                label: "ball".to_owned(),
                frame: "cam1".to_owned(),
                geometries: vec![shape("ball", Shape::Sphere { radius: 40.0 })],
                cloud: Arc::new(disrupt_engine::cloud::Cloud::new(empty).expect("no colours")),
            },
        ],
    })
}

#[test]
fn segments_should_be_played_back_as_they_were_at_the_moment_asked() {
    let rig = rig();
    rig.connect();
    let first = segments_of(10, 40.0);
    rig.recordings.segments("cam1", 1_000, &first);
    rig.recordings
        .segments("cam1", 2_000, &segments_of(20, 80.0));

    rig.disconnect();

    let replay = rig.only_recording();
    let shown = replay
        .segments("cam1", 1_500)
        .expect("readable")
        .expect("segments that old");
    assert_eq!((shown.t_ns, &shown.segments), (1_000, &*first));
    let later = replay
        .segments("cam1", 2_000)
        .expect("readable")
        .expect("segments that old");
    assert_eq!(
        (later.t_ns, later.segments.objects[0].cloud.len()),
        (2_000, 20)
    );
}

#[test]
fn no_segments_should_be_played_back_before_the_first() {
    let rig = rig();
    rig.connect();
    rig.recordings
        .segments("cam1", 1_000, &segments_of(10, 40.0));

    rig.disconnect();

    let replay = rig.only_recording();
    assert_eq!(
        (
            replay.segments("cam1", 999).expect("readable"),
            replay.segments("cam2", 1_000).expect("readable")
        ),
        (None, None)
    );
}

#[test]
fn a_recording_should_name_the_cameras_it_holds_segments_of() {
    let rig = rig();
    rig.connect();
    rig.recordings.cloud("depth1", 1_000, &line_of(3));
    rig.recordings
        .segments("cam1", 1_000, &segments_of(3, 40.0));

    rig.disconnect();

    let replay = rig.only_recording();
    assert_eq!(
        (replay.segmented(), replay.clouds()),
        (vec!["cam1".to_owned()], vec!["depth1".to_owned()])
    );
}
