//! Planned moves and what programs drew, recorded to real files and read back: plans
//! from a stand-in for the machine connection, drawings from the draw listener over a
//! real socket, with draw calls written out as Viam's client sends them.

#![expect(clippy::expect_used, reason = "tests")]

use std::io::{Read as _, Write as _};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use disrupt_agent::Desk;
use disrupt_draw::Drawings;
use disrupt_engine::Engine;
use disrupt_engine::cloud::KEPT_POINTS;
use disrupt_machine::{OPERATOR, Plan, PlanEvent, PlanHappened, PlanRun, RunState};
use disrupt_recorder::{Machine, Recordings, Replay};

const BENCH: &str = "bench:8080";

/// A machine connection whose address and plan events the test sets.
#[derive(Default)]
struct Bench {
    address: Mutex<Option<String>>,
    events: Mutex<Vec<PlanEvent>>,
    plans: Mutex<Vec<Arc<Plan>>>,
}

impl Machine for Bench {
    fn address(&self) -> Option<String> {
        self.address.lock().expect("lock").clone()
    }

    fn logs(&self, _: i64, _: i64, _: usize) -> (Vec<disrupt_machine::LogEntry>, usize) {
        (Vec::new(), 0)
    }

    fn plan_events(&self, after: u64) -> Vec<PlanEvent> {
        self.events
            .lock()
            .expect("lock")
            .iter()
            .filter(|e| e.seq > after)
            .cloned()
            .collect()
    }

    fn planned(&self, plan: u64) -> Option<Arc<Plan>> {
        self.plans
            .lock()
            .expect("lock")
            .iter()
            .find(|p| p.plan == plan)
            .cloned()
    }
}

/// A recorder, a draw listener feeding it, and the folder they write to.
struct Rig {
    _folder: tempfile::TempDir,
    bench: Arc<Bench>,
    recordings: Recordings,
    drawings: Arc<Drawings>,
    draw_port: u16,
    _runtime: tokio::runtime::Runtime,
}

fn rig() -> Rig {
    let folder = tempfile::tempdir().expect("temporary folder");
    let bench = Arc::new(Bench::default());
    let recordings = Recordings::start(
        folder.path(),
        u64::MAX,
        Arc::new(Engine::new(100)),
        Arc::new(Desk::default()),
        Arc::clone(&bench) as Arc<dyn Machine>,
    )
    .expect("recording starts");
    let drawings = Arc::new(Drawings::default());
    recordings.watch_drawings(&drawings);
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let listeners = runtime
        .block_on(disrupt_draw::listen(0))
        .expect("a free port");
    let draw_port = disrupt_draw::port_of(&listeners).expect("a port");
    runtime.spawn(disrupt_draw::serve(Arc::clone(&drawings), listeners));
    Rig {
        _folder: folder,
        bench,
        recordings,
        drawings,
        draw_port,
        _runtime: runtime,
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

/// The moment between two things done one after the other, so a change made by the
/// first is before it and one made by the second after.
fn moment() -> i64 {
    std::thread::sleep(Duration::from_millis(5));
    let t = now_ns();
    std::thread::sleep(Duration::from_millis(5));
    t
}

impl Rig {
    fn connect(&self) {
        *self.bench.address.lock().expect("lock") = Some(BENCH.to_owned());
        wait_for("a recording to start", || {
            self.recordings.status().auto.is_some()
        });
    }

    fn disconnect(&self) {
        // Plans are read four times a second: let the last be read before the end.
        std::thread::sleep(Duration::from_millis(400));
        *self.bench.address.lock().expect("lock") = None;
        wait_for("the recording to finish", || {
            self.recordings.status().auto.is_none()
        });
    }

    fn only_recording(&self) -> Replay {
        let listed = self.recordings.list().expect("listed");
        assert_eq!(listed.len(), 1, "one recording: {listed:?}");
        self.recordings.open(&listed[0].file).expect("opens")
    }

    /// Sends a draw call as Viam's client does, and checks it was taken.
    fn draw(&self, method: &str, message: &[u8]) {
        let mut stream = TcpStream::connect(("127.0.0.1", self.draw_port)).expect("connects");
        let head = format!(
            "POST /draw.v1.DrawService/{method} HTTP/1.1\r\nHost: localhost:{}\r\n\
             Content-Type: application/proto\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            self.draw_port,
            message.len()
        );
        stream.write_all(head.as_bytes()).expect("writes");
        stream.write_all(message).expect("writes");
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).expect("reads");
        let status = String::from_utf8_lossy(&answer)
            .split(' ')
            .nth(1)
            .map(str::to_owned);
        assert_eq!(status.as_deref(), Some("200"), "{method} was taken");
    }

    /// Writes down that `what` happened to a plan at `t_ns`, as the connection does.
    fn plan_event(&self, t_ns: i64, what: PlanHappened) {
        let mut events = self.bench.events.lock().expect("lock");
        let seq = events.len() as u64 + 1;
        events.push(PlanEvent { seq, t_ns, what });
    }

    /// Makes plan `number`, asked for by `by`, at `t_ns`, as the connection does.
    fn make_plan(&self, number: u64, by: &str, t_ns: i64) -> Arc<Plan> {
        let plan = Arc::new(plan(number, by, t_ns));
        self.bench
            .plans
            .lock()
            .expect("lock")
            .push(Arc::clone(&plan));
        self.plan_event(t_ns, PlanHappened::Made(Arc::clone(&plan)));
        plan
    }

    fn run(&self, plan: u64, by: &str, t_ns: i64, state: RunState, reason: Option<&str>) {
        self.plan_event(
            t_ns,
            PlanHappened::Run(PlanRun {
                plan,
                by: by.to_owned(),
                state,
                reason: reason.map(str::to_owned),
            }),
        );
    }
}

/// A plan of two steps for `arm1`, as viam-server's motion service gives one.
fn plan(number: u64, by: &str, t_ns: i64) -> Plan {
    serde_json::from_value(serde_json::json!({
        "plan": number, "component": "arm1",
        "goal": { "frame": "world", "pose": { "x": 300.0, "y": 0.0, "z": 400.0,
            "o_x": 0.0, "o_y": 0.0, "o_z": -1.0, "theta": 0.0 } },
        "steps": [[0.0, 0.0, 0.0, 0.0, 0.0, 0.0], [10.0, -20.0, 30.0, 0.0, 45.0, 0.0]],
        "units": ["deg", "deg", "deg", "deg", "deg", "deg"],
        "travel": [10.0, 20.0, 30.0, 0.0, 45.0, 0.0],
        "path_mm": 125.5, "touching": [], "unchecked": [], "unplanned": ["crate"],
        "planned_ms": 21.0, "t_ns": t_ns.to_string(), "by": by,
    }))
    .expect("a plan")
}

// Draw calls, written out field by field as protobuf.

fn varint(mut n: usize) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let byte = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(byte);
            return out;
        }
        out.push(byte | 0x80);
    }
}

/// Field `field` holding `bytes`, length-delimited.
fn field(field: u8, bytes: &[u8]) -> Vec<u8> {
    let mut out = vec![(field << 3) | 2];
    out.extend(varint(bytes.len()));
    out.extend(bytes);
    out
}

/// `PoseInFrame { reference_frame: "world", pose: Pose { x } }`.
fn at_x(x: f64) -> Vec<u8> {
    let mut pose = vec![0x09];
    pose.extend(x.to_le_bytes());
    let mut in_frame = field(1, b"world");
    in_frame.extend(field(2, &pose));
    in_frame
}

/// `AddEntityRequest` of a drawing called `name` with id `[id; 16]`, at `x` mm along
/// the world's x, of the points given in millimetres.
fn dots(name: &str, id: u8, x: f64, points: &[[f32; 3]]) -> Vec<u8> {
    let positions: Vec<u8> = points
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    // Shape { points = 5 { positions = 1 } }
    let shape = field(5, &field(1, &positions));
    // Drawing { reference_frame = 1, pose_in_observer_frame = 2, physical_object = 3,
    // uuid = 4 }
    let mut drawing = field(1, name.as_bytes());
    drawing.extend(field(2, &at_x(x)));
    drawing.extend(field(3, &shape));
    drawing.extend(field(4, &[id; 16]));
    // AddEntityRequest { drawing = 2 }
    field(2, &drawing)
}

/// `AddEntityRequest` of a frame called `name`, with id `[id; 16]`, at `x` mm.
fn frame(name: &str, id: u8, x: f64) -> Vec<u8> {
    // Transform { reference_frame = 1, pose_in_observer_frame = 2, uuid = 4 }
    let mut transform = field(1, name.as_bytes());
    transform.extend(field(2, &at_x(x)));
    transform.extend(field(4, &[id; 16]));
    // AddEntityRequest { transform = 1 }
    field(1, &transform)
}

/// `RemoveEntityRequest { uuid: [id; 16] }`.
fn remove(id: u8) -> Vec<u8> {
    field(1, &[id; 16])
}

fn uuid(id: u8) -> String {
    format!("{id:02x}").repeat(16)
}

/// `count` points along a line, in millimetres.
fn line(count: usize) -> Vec<[f32; 3]> {
    (0..count).map(|i| [i as f32, 0.0, 0.0]).collect()
}

/// What was drawn at `at_ns`, as (name, x in millimetres).
fn drawn_at(replay: &Replay, at_ns: i64) -> Vec<(String, f64)> {
    replay
        .drawn()
        .at(at_ns)
        .entities
        .into_iter()
        .map(|e| (e.name, e.pose.x))
        .collect()
}

fn named(list: &[(&str, f64)]) -> Vec<(String, f64)> {
    list.iter().map(|(n, x)| ((*n).to_owned(), *x)).collect()
}

#[test]
fn a_drawing_should_be_played_back_as_it_stood_at_each_moment() {
    let rig = rig();
    rig.connect();
    rig.draw("AddEntity", &dots("dots", 1, 0.0, &line(3)));
    let first = moment();
    rig.draw("AddEntity", &frame("goal", 2, 250.0));
    let second = moment();
    rig.draw("AddEntity", &dots("dots", 1, 500.0, &line(3)));
    let third = moment();
    rig.draw("RemoveEntity", &remove(2));
    let fourth = moment();

    rig.disconnect();

    let replay = rig.only_recording();
    assert_eq!(
        [first, second, third, fourth].map(|t| drawn_at(&replay, t)),
        [
            named(&[("dots", 0.0)]),
            named(&[("dots", 0.0), ("goal", 250.0)]),
            named(&[("dots", 500.0), ("goal", 250.0)]),
            named(&[("dots", 500.0)]),
        ]
    );
}

#[test]
fn nothing_should_be_played_back_as_drawn_before_the_first_draw_call() {
    let rig = rig();
    rig.connect();
    let before = moment();
    rig.draw("AddEntity", &frame("goal", 2, 250.0));

    rig.disconnect();

    let replay = rig.only_recording();
    assert!(!replay.drawn().is_empty());
    assert_eq!(drawn_at(&replay, before), Vec::new());
}

#[test]
fn the_operators_clear_should_be_played_back_with_when_it_was() {
    let rig = rig();
    rig.connect();
    rig.draw("AddEntity", &frame("goal", 2, 250.0));
    let drawn = moment();
    rig.drawings.clear();
    let cleared = moment();

    rig.disconnect();

    let replay = rig.only_recording();
    let (then, after) = (replay.drawn().at(drawn), replay.drawn().at(cleared));
    assert_eq!((then.entities.len(), then.cleared_ns), (1, None));
    assert_eq!(after.entities.len(), 0);
    let at = after.cleared_ns.expect("said when it was cleared");
    assert!(drawn < at && at < cleared, "{drawn} < {at} < {cleared}");
}

#[test]
fn what_was_drawn_before_the_recording_started_should_be_in_it_from_its_start() {
    let rig = rig();
    rig.draw("AddEntity", &dots("dots", 1, 120.0, &line(4)));
    rig.connect();
    let started = moment();

    rig.disconnect();

    let replay = rig.only_recording();
    let points = replay
        .drawn_cloud(&uuid(1), started)
        .expect("readable")
        .expect("its points");
    assert_eq!(
        (drawn_at(&replay, started), points.cloud.len()),
        (named(&[("dots", 120.0)]), 4)
    );
}

#[test]
fn a_drawn_cloud_should_be_played_back_with_the_points_it_had_then() {
    let rig = rig();
    rig.connect();
    rig.draw("AddEntity", &dots("dots", 1, 0.0, &line(3)));
    let small = moment();
    // Past the half second after which new points are written at once.
    std::thread::sleep(Duration::from_millis(600));
    rig.draw("AddEntity", &dots("dots", 1, 0.0, &line(7)));
    let large = moment();
    // Moved, with the same points: none are written again, and the newest still hold.
    rig.draw("AddEntity", &dots("dots", 1, 40.0, &line(7)));
    let moved = moment();

    rig.disconnect();

    let replay = rig.only_recording();
    let count = |t| {
        replay
            .drawn_cloud(&uuid(1), t)
            .expect("readable")
            .map(|c| c.cloud.len())
    };
    assert_eq!(
        [small, large, moved].map(count),
        [Some(3), Some(7), Some(7)]
    );
}

#[test]
fn points_redrawn_within_half_a_second_should_be_kept_only_as_the_newest_of_them() {
    let rig = rig();
    rig.connect();
    rig.draw("AddEntity", &dots("dots", 1, 0.0, &line(3)));
    rig.draw("AddEntity", &dots("dots", 1, 0.0, &line(5)));
    let between = moment();
    rig.draw("AddEntity", &dots("dots", 1, 0.0, &line(7)));
    let after = moment();

    rig.disconnect();

    let replay = rig.only_recording();
    let count = |t| {
        replay
            .drawn_cloud(&uuid(1), t)
            .expect("readable")
            .map(|c| c.cloud.len())
    };
    assert_eq!([between, after].map(count), [Some(3), Some(7)]);
}

#[test]
fn a_large_drawn_cloud_should_be_kept_thinned_as_a_cameras_is() {
    let rig = rig();
    rig.connect();
    let grid: Vec<[f32; 3]> = (0..120_000)
        .map(|i| [(i % 400) as f32 * 5.0, (i / 400) as f32 * 5.0, 0.0])
        .collect();
    rig.draw("AddEntity", &dots("floor", 1, 0.0, &grid));
    let drawn = moment();

    rig.disconnect();

    let kept = rig
        .only_recording()
        .drawn_cloud(&uuid(1), drawn)
        .expect("readable")
        .expect("its points")
        .cloud
        .len();
    assert!(
        kept <= KEPT_POINTS && kept > KEPT_POINTS / 4,
        "kept {kept} of 120,000"
    );
}

#[test]
fn no_points_should_be_played_back_for_a_thing_before_it_was_drawn() {
    let rig = rig();
    rig.connect();
    let before = moment();
    rig.draw("AddEntity", &dots("dots", 1, 0.0, &line(3)));

    rig.disconnect();

    assert!(
        rig.only_recording()
            .drawn_cloud(&uuid(1), before)
            .expect("readable")
            .is_none()
    );
}

#[test]
fn keeping_the_recording_being_written_should_start_the_next_file_with_what_is_drawn() {
    let rig = rig();
    rig.connect();
    rig.draw("AddEntity", &dots("dots", 1, 60.0, &line(5)));
    let current = rig.recordings.status().auto.expect("recording").file;
    // The change reaches the recorder on its own thread.
    std::thread::sleep(Duration::from_millis(100));

    let kept = rig.recordings.keep(&current).expect("kept");
    let after_keeping = moment();
    rig.disconnect();

    let next = rig
        .recordings
        .list()
        .expect("listed")
        .into_iter()
        .find(|l| l.file != kept)
        .expect("the one carrying on");
    let next = rig.recordings.open(&next.file).expect("opens");
    let points = next
        .drawn_cloud(&uuid(1), after_keeping)
        .expect("readable")
        .map(|c| c.cloud.len());
    assert_eq!(
        (drawn_at(&next, after_keeping), points),
        (named(&[("dots", 60.0)]), Some(5))
    );
}

#[test]
fn a_plan_should_be_played_back_with_who_asked_and_what_became_of_it() {
    let rig = rig();
    rig.connect();
    let t = now_ns();
    rig.make_plan(4, "Claude Code", t);
    rig.run(4, "Claude Code", t + 1_000, RunState::Started, None);
    rig.run(
        4,
        "Claude Code",
        t + 2_000,
        RunState::Stopped,
        Some("MoveThroughJointPositions was stopped"),
    );

    rig.disconnect();

    let replay = rig.only_recording();
    let plans = replay.plans();
    assert_eq!(plans.len(), 1);
    let recorded = &plans[0];
    let runs: Vec<(i64, RunState, &str, Option<&str>)> = recorded
        .runs
        .iter()
        .map(|r| {
            (
                r.t_ns - t,
                r.run.state,
                r.run.by.as_str(),
                r.run.reason.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        (
            recorded.plan.by.as_str(),
            recorded.recorded_ns,
            recorded.plan.steps.len()
        ),
        ("Claude Code", t, 2)
    );
    assert_eq!(
        runs,
        [
            (1_000, RunState::Started, "Claude Code", None),
            (
                2_000,
                RunState::Stopped,
                "Claude Code",
                Some("MoveThroughJointPositions was stopped")
            ),
        ]
    );
}

#[test]
fn a_plan_refused_before_running_should_be_played_back_as_refused() {
    let rig = rig();
    rig.connect();
    let t = now_ns();
    rig.make_plan(1, OPERATOR, t);
    rig.run(
        1,
        OPERATOR,
        t + 5,
        RunState::Refused,
        Some("arm1 has moved since the plan was made"),
    );

    rig.disconnect();

    let replay = rig.only_recording();
    let runs = &replay.plans()[0].runs;
    assert_eq!(
        runs.iter().map(|r| r.run.state).collect::<Vec<_>>(),
        [RunState::Refused]
    );
}

#[test]
fn a_plan_made_before_the_recording_should_be_in_it_from_when_it_ran() {
    let rig = rig();
    let t = now_ns();
    rig.make_plan(1, OPERATOR, t);
    rig.make_plan(2, OPERATOR, t + 1);
    rig.connect();
    let ran_at = now_ns();
    rig.run(2, OPERATOR, ran_at, RunState::Started, None);
    rig.run(2, OPERATOR, ran_at + 10, RunState::Ran, None);

    rig.disconnect();

    let replay = rig.only_recording();
    let plans: Vec<(u64, i64, usize)> = replay
        .plans()
        .iter()
        .map(|p| (p.plan.plan, p.recorded_ns, p.runs.len()))
        .collect();
    assert_eq!(plans, [(2, ran_at, 2)]);
}

#[test]
fn a_recording_without_plans_or_drawings_should_play_back_with_none() {
    let rig = rig();
    rig.connect();

    rig.disconnect();

    let replay = rig.only_recording();
    assert!(replay.plans().is_empty() && replay.drawn().is_empty());
    assert_eq!(drawn_at(&replay, now_ns()), Vec::new());
}
