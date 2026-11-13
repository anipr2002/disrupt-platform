//! A simulated robot's telemetry: what the app is tested against when 24 sine waves
//! are too easy.
//!
//! An arm, a wheeled base, a gripper, a camera, an IMU, a battery, a lidar and a
//! network link, each sampled at its own rate, from 1 kHz down to 1 Hz. Joints make
//! smooth moves between set points and draw current as they do; the gripper opens and
//! closes in steps; the battery drains; the lidar and the network drop out now and
//! then, which the engine sees as a `NaN` followed by silence, the way a real source
//! reports an interruption.
//!
//! Like [`crate::synthetic`], every value is a pure function of the signal, the sample
//! number and the time, so runs are repeatable and tests can predict what is stored.

use std::f64::consts::{PI, TAU};

use std::sync::Arc;
use std::time::Duration;

use crate::synthetic::{Source, SyntheticHandle, drive, start_for, unit_noise};
use crate::{Engine, EngineError, SignalId};

/// Times during which a signal sends nothing, as a source that lost its connection.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dropout {
    /// One dropout starts every this many seconds.
    pub every_s: f64,
    /// And lasts this long.
    pub for_s: f64,
}

impl Dropout {
    /// Which dropout, counting from zero, `t_s` falls in, if any.
    fn window(&self, t_s: f64) -> Option<u64> {
        let into = t_s.rem_euclid(self.every_s);
        (t_s >= 0.0 && into >= self.every_s - self.for_s).then(|| (t_s / self.every_s) as u64)
    }
}

/// How a signal's value moves over time, before noise.
///
/// Joint shapes share their fields: `reach` is how far from zero a set point can be,
/// `every_s` how often a new set point is chosen, `move_s` how long the move to it
/// takes.
#[derive(Debug, Clone, Copy, PartialEq)]
#[expect(
    missing_docs,
    reason = "the fields are described on each variant and above"
)]
pub enum Shape {
    /// A joint's angle: holds a set point, then eases to the next over `move_s`, a new
    /// set point every `every_s`, all within `±reach`.
    JointPosition {
        reach: f64,
        every_s: f64,
        move_s: f64,
    },
    /// The rate of change of the matching [`Shape::JointPosition`].
    JointVelocity {
        reach: f64,
        every_s: f64,
        move_s: f64,
    },
    /// Current drawn by a joint: a base load plus a share of its speed.
    JointCurrent {
        reach: f64,
        every_s: f64,
        move_s: f64,
        idle: f64,
    },
    /// Switches between `levels`, holding each for `hold_s`, with a linear change over
    /// `ramp_s` (zero for an instant step).
    Steps {
        levels: &'static [f64],
        hold_s: f64,
        ramp_s: f64,
    },
    /// `offset + amplitude * sin(2π f t + phase)`.
    Sine {
        offset: f64,
        amplitude: f64,
        frequency_hz: f64,
        phase: f64,
    },
    /// Starts at `start` and changes by `per_hour` every hour.
    Drift { start: f64, per_hour: f64 },
    /// Holds `level` but sags to `dip` for `dip_s` every `every_s`.
    Dips {
        level: f64,
        dip: f64,
        every_s: f64,
        dip_s: f64,
    },
}

/// The set point a joint moves to in segment `segment`, within `±reach`.
fn set_point(salt: u64, segment: i64, reach: f64) -> f64 {
    (unit_noise(salt, segment as u64) * 2.0 - 1.0) * reach
}

/// Where a joint is, and how fast it moves, at `t_s`.
fn joint(salt: u64, t_s: f64, reach: f64, every_s: f64, move_s: f64) -> (f64, f64) {
    let segment = (t_s / every_s).floor() as i64;
    let from = set_point(salt, segment - 1, reach);
    let to = set_point(salt, segment, reach);
    let u = (t_s - segment as f64 * every_s) / move_s;
    if u >= 1.0 {
        return (to, 0.0);
    }
    // Eased so that it starts and stops gently, as a planned move does.
    let position = from + (to - from) * (1.0 - (PI * u).cos()) / 2.0;
    let velocity = (to - from) * PI / (2.0 * move_s) * (PI * u).sin();
    (position, velocity)
}

impl Shape {
    /// The value at `t_s` seconds; `salt` makes signals with the same shape differ.
    pub fn at(&self, salt: u64, t_s: f64) -> f64 {
        match *self {
            Shape::JointPosition {
                reach,
                every_s,
                move_s,
            } => joint(salt, t_s, reach, every_s, move_s).0,
            Shape::JointVelocity {
                reach,
                every_s,
                move_s,
            } => joint(salt, t_s, reach, every_s, move_s).1,
            Shape::JointCurrent {
                reach,
                every_s,
                move_s,
                idle,
            } => idle + 1.5 * joint(salt, t_s, reach, every_s, move_s).1.abs(),
            Shape::Steps {
                levels,
                hold_s,
                ramp_s,
            } => {
                if levels.is_empty() {
                    return 0.0;
                }
                let step = (t_s / hold_s).floor() as i64;
                let level = |k: i64| levels[k.rem_euclid(levels.len() as i64) as usize];
                let into = t_s - step as f64 * hold_s;
                if ramp_s > 0.0 && into < ramp_s {
                    let (from, to) = (level(step - 1), level(step));
                    from + (to - from) * into / ramp_s
                } else {
                    level(step)
                }
            }
            Shape::Sine {
                offset,
                amplitude,
                frequency_hz,
                phase,
            } => offset + amplitude * (TAU * frequency_hz * t_s + phase).sin(),
            Shape::Drift { start, per_hour } => start + per_hour * t_s / 3600.0,
            Shape::Dips {
                level,
                dip,
                every_s,
                dip_s,
            } => {
                if t_s.rem_euclid(every_s) < dip_s {
                    dip
                } else {
                    level
                }
            }
        }
    }
}

/// One signal of the simulated robot.
#[derive(Debug, Clone, PartialEq)]
pub struct Spec {
    /// Slash-separated, as Viam names a component's readings.
    pub name: String,
    /// Unit of measurement, or empty for a plain number such as a state.
    pub unit: &'static str,
    /// Samples a second.
    pub rate_hz: f64,
    /// How the value moves before noise.
    pub shape: Shape,
    /// Peak-to-peak size of the noise added to every sample.
    pub noise: f64,
    /// When the signal goes silent, if it ever does.
    pub dropout: Option<Dropout>,
    /// Seeds the shape. Signals that describe the same thing share one, so a joint's
    /// velocity is the rate of change of that same joint's position.
    pub seed: u64,
}

impl Spec {
    fn new(name: String, unit: &'static str, rate_hz: f64, shape: Shape, noise: f64) -> Self {
        Self {
            name,
            unit,
            rate_hz,
            shape,
            noise,
            dropout: None,
            seed: 0,
        }
    }

    fn seeded(mut self, seed: u64) -> Self {
        self.seed = seed;
        self
    }

    fn dropping_out(mut self, every_s: f64, for_s: f64) -> Self {
        self.dropout = Some(Dropout { every_s, for_s });
        self
    }

    /// The `n`th sample's time in seconds after the start.
    fn time_of(&self, n: u64) -> f64 {
        n as f64 / self.rate_hz
    }

    /// The `n`th sample: its value, `NaN` for the first sample time inside a dropout,
    /// or `None` for every later one, which is never sent. `salt` keeps the noise of
    /// different signals apart.
    pub fn sample(&self, salt: u64, n: u64) -> Option<f64> {
        let t_s = self.time_of(n);
        if let Some(dropout) = self.dropout
            && let Some(window) = dropout.window(t_s)
        {
            let previous = n.checked_sub(1).map(|p| dropout.window(self.time_of(p)));
            return (previous != Some(Some(window))).then_some(f64::NAN);
        }
        let noise = (unit_noise(salt, n) - 0.5) * self.noise;
        Some(self.shape.at(self.seed, t_s) + noise)
    }
}

const GRIPPER_LEVELS: &[f64] = &[0.08, 0.0];
const GRIPPER_STATES: &[f64] = &[0.0, 1.0];

/// The signals of one robot, each name starting with `prefix`.
pub fn specs(prefix: &str) -> Vec<Spec> {
    let name = |rest: &str| format!("{prefix}{rest}");
    let mut specs = Vec::new();
    for j in 0..6 {
        let (reach, every_s, move_s) = (1.2 + 0.3 * j as f64, 4.0 + 0.7 * j as f64, 1.5);
        specs.push(
            Spec::new(
                name(&format!("arm/joint{j}/position")),
                "rad",
                1_000.0,
                Shape::JointPosition {
                    reach,
                    every_s,
                    move_s,
                },
                0.002,
            )
            .seeded(j),
        );
        specs.push(
            Spec::new(
                name(&format!("arm/joint{j}/velocity")),
                "rad/s",
                1_000.0,
                Shape::JointVelocity {
                    reach,
                    every_s,
                    move_s,
                },
                0.01,
            )
            .seeded(j),
        );
        specs.push(
            Spec::new(
                name(&format!("arm/joint{j}/current")),
                "A",
                1_000.0,
                Shape::JointCurrent {
                    reach,
                    every_s,
                    move_s,
                    idle: 0.4,
                },
                0.08,
            )
            .seeded(j),
        );
        specs.push(Spec::new(
            name(&format!("arm/joint{j}/temperature")),
            "°C",
            1.0,
            Shape::Sine {
                offset: 38.0 + j as f64,
                amplitude: 2.0,
                frequency_hz: 1.0 / 600.0,
                phase: j as f64,
            },
            0.1,
        ));
    }
    for (side, phase) in [("left", 0.0), ("right", 0.4)] {
        specs.push(Spec::new(
            name(&format!("base/{side}/velocity")),
            "m/s",
            100.0,
            Shape::Steps {
                levels: &[0.0, 0.5, 0.5, -0.3, 0.0, 0.8],
                hold_s: 3.0 + phase,
                ramp_s: 0.6,
            },
            0.02,
        ));
    }
    for (axis, amplitude, period_s) in [("x", 2.0, 40.0), ("y", 1.5, 26.0), ("theta", PI, 60.0)] {
        specs.push(Spec::new(
            name(&format!("base/odometry/{axis}")),
            if axis == "theta" { "rad" } else { "m" },
            50.0,
            Shape::Sine {
                offset: 0.0,
                amplitude,
                frequency_hz: 1.0 / period_s,
                phase: 0.0,
            },
            0.0,
        ));
    }
    specs.push(Spec::new(
        name("gripper/position"),
        "m",
        100.0,
        Shape::Steps {
            levels: GRIPPER_LEVELS,
            hold_s: 7.0,
            ramp_s: 0.5,
        },
        0.0005,
    ));
    specs.push(Spec::new(
        name("gripper/state"),
        "",
        10.0,
        Shape::Steps {
            levels: GRIPPER_STATES,
            hold_s: 7.0,
            ramp_s: 0.0,
        },
        0.0,
    ));
    specs.push(Spec::new(
        name("camera/fps"),
        "fps",
        1.0,
        Shape::Dips {
            level: 30.0,
            dip: 22.0,
            every_s: 45.0,
            dip_s: 3.0,
        },
        0.6,
    ));
    specs.push(Spec::new(
        name("camera/latency"),
        "ms",
        30.0,
        Shape::Sine {
            offset: 40.0,
            amplitude: 6.0,
            frequency_hz: 0.05,
            phase: 0.0,
        },
        10.0,
    ));
    for (kind, unit, rest) in [
        ("accel", "m/s²", [0.0, 0.0, 9.81]),
        ("gyro", "rad/s", [0.0; 3]),
    ] {
        for (axis, offset) in ["x", "y", "z"].into_iter().zip(rest) {
            specs.push(Spec::new(
                name(&format!("imu/{kind}/{axis}")),
                unit,
                500.0,
                Shape::Sine {
                    offset,
                    amplitude: 0.05,
                    frequency_hz: 1.7,
                    phase: 0.0,
                },
                0.12,
            ));
        }
    }
    specs.push(Spec::new(
        name("battery/voltage"),
        "V",
        1.0,
        Shape::Drift {
            start: 25.2,
            per_hour: -0.6,
        },
        0.02,
    ));
    specs.push(Spec::new(
        name("battery/current"),
        "A",
        10.0,
        Shape::Sine {
            offset: 4.0,
            amplitude: 1.5,
            frequency_hz: 0.1,
            phase: 0.0,
        },
        0.4,
    ));
    specs.push(
        Spec::new(
            name("lidar/scan_rate"),
            "Hz",
            10.0,
            Shape::Sine {
                offset: 10.0,
                amplitude: 0.1,
                frequency_hz: 0.2,
                phase: 0.0,
            },
            0.2,
        )
        .dropping_out(30.0, 3.0),
    );
    specs.push(
        Spec::new(
            name("network/rtt"),
            "ms",
            5.0,
            Shape::Sine {
                offset: 12.0,
                amplitude: 3.0,
                frequency_hz: 0.03,
                phase: 0.0,
            },
            4.0,
        )
        .dropping_out(50.0, 2.0),
    );
    specs
}

/// How often the simulated profiler looks at each program.
const PROFILE_HZ: f64 = 100.0;

/// What a program can be found running, below its own name, and how likely each is
/// while the arm is still and while it moves.
type Stack = (&'static [&'static str], f64, f64);

/// One program on the robot, as its profiler sees it.
struct Program {
    name: &'static str,
    /// Share of looks that find it running, while the arm is still and while it moves.
    busy: (f64, f64),
    stacks: &'static [Stack],
}

const PROGRAMS: &[Program] = &[
    Program {
        name: "viam-server",
        busy: (0.35, 0.85),
        stacks: &[
            (
                &[
                    "motion.Move",
                    "planner.cbirrt",
                    "ik.Solve",
                    "kinematics.Forward",
                ],
                0.0,
                18.0,
            ),
            (&["motion.Move", "planner.cbirrt", "ik.Solve"], 0.0, 8.0),
            (
                &[
                    "motion.Move",
                    "planner.cbirrt",
                    "collision.Check",
                    "mesh.Distance",
                ],
                0.0,
                14.0,
            ),
            (
                &["motion.Move", "planner.cbirrt", "collision.Check"],
                0.0,
                6.0,
            ),
            (
                &["motion.Move", "arm.MoveThroughJoints", "serial.Write"],
                0.0,
                6.0,
            ),
            (
                &["motion.Move", "arm.MoveThroughJoints", "joints.Read"],
                0.0,
                4.0,
            ),
            (&["grpc.Serve", "proto.Marshal"], 10.0, 8.0),
            (&["grpc.Serve", "tls.Write"], 6.0, 5.0),
            (&["robot.StatusLoop", "resource.Status"], 8.0, 3.0),
            (&["runtime.gcBgMarkWorker"], 5.0, 6.0),
        ],
    },
    Program {
        name: "camera",
        busy: (0.3, 0.3),
        stacks: &[
            (&["camera.Loop", "frame.Capture", "v4l2.Read"], 10.0, 10.0),
            (&["camera.Loop", "jpeg.Encode", "jpeg.dct"], 14.0, 14.0),
            (&["camera.Loop", "jpeg.Encode"], 4.0, 4.0),
        ],
    },
    Program {
        name: "disrupt-module",
        busy: (0.1, 0.1),
        stacks: &[
            (&["sampler.Tick", "zstd.Compress"], 6.0, 6.0),
            (&["sampler.Tick", "ring.Push"], 3.0, 3.0),
            (&["grpc.Send"], 4.0, 4.0),
        ],
    },
];

/// What the `index`th program was found running on look number `look`, its name
/// first, or `None` if it was idle.
fn look_at(index: usize, look: u64, moving: bool) -> Option<Vec<&'static str>> {
    let program = &PROGRAMS[index];
    let salt = 7_000 + index as u64;
    let busy = if moving {
        program.busy.1
    } else {
        program.busy.0
    };
    if unit_noise(salt, look) >= busy {
        return None;
    }
    let weight = |&(_, still, moves): &Stack| if moving { moves } else { still };
    let all: f64 = program.stacks.iter().map(weight).sum();
    let mut pick = unit_noise(salt + 1_000, look) * all;
    for entry in program.stacks {
        pick -= weight(entry);
        if pick < 0.0 {
            let mut stack = vec![program.name];
            stack.extend_from_slice(entry.0);
            return Some(stack);
        }
    }
    None
}

/// Writes a simulated robot's telemetry into an engine as time advances.
///
/// Like [`crate::synthetic::Synthetic`], it holds no clock: the caller says what time
/// it is.
pub struct Robot {
    signals: Vec<(SignalId, Spec)>,
    /// Samples already considered per signal, sent or not.
    written: Vec<u64>,
    /// Name prefixes, one per robot, for its programs as for its signals.
    prefixes: Vec<String>,
    /// Profiler looks already taken.
    looked: u64,
    /// The first joint's velocity. The planner only runs while it is moving.
    arm: Spec,
    start_ns: i64,
    scratch_timestamps: Vec<i64>,
    scratch_values: Vec<f64>,
}

impl Robot {
    /// Registers `robots` robots' signals, starting at `start_ns`, each keeping
    /// `history_s` seconds at its own rate. With more than one robot, names start with
    /// `robot<n>/`.
    pub fn register(engine: &Engine, robots: usize, start_ns: i64, history_s: f64) -> Self {
        let prefixes: Vec<String> = (0..robots.max(1))
            .map(|r| {
                if robots > 1 {
                    format!("robot{r}/")
                } else {
                    String::new()
                }
            })
            .collect();
        let signals: Vec<(SignalId, Spec)> = prefixes
            .iter()
            .flat_map(|prefix| specs(prefix))
            .map(|spec| {
                let capacity = (spec.rate_hz * history_s).ceil() as usize;
                let id = engine.register_with_capacity(&spec.name, spec.unit, capacity);
                (id, spec)
            })
            .collect();
        Self {
            written: vec![0; signals.len()],
            signals,
            prefixes,
            looked: 0,
            arm: specs("").swap_remove(1),
            start_ns,
            scratch_timestamps: Vec::new(),
            scratch_values: Vec::new(),
        }
    }

    /// The ids of the signals this robot feeds, in registration order.
    pub fn signal_ids(&self) -> Vec<SignalId> {
        self.signals.iter().map(|(id, _)| *id).collect()
    }

    /// Writes every sample due strictly before `now_ns` not written yet, and returns
    /// how many were written across all signals.
    pub fn advance_to(&mut self, engine: &Engine, now_ns: i64) -> Result<u64, EngineError> {
        let elapsed_s = now_ns.saturating_sub(self.start_ns) as f64 / 1e9;
        if elapsed_s <= 0.0 {
            return Ok(0);
        }
        let mut total = 0;
        for (index, (id, spec)) in self.signals.iter().enumerate() {
            let due = (elapsed_s * spec.rate_hz).ceil() as u64;
            let from = self.written[index];
            if due <= from {
                continue;
            }
            self.scratch_timestamps.clear();
            self.scratch_values.clear();
            for n in from..due {
                if let Some(value) = spec.sample(index as u64, n) {
                    let offset_ns = (n as f64 * 1e9 / spec.rate_hz) as i64;
                    self.scratch_timestamps.push(self.start_ns + offset_ns);
                    self.scratch_values.push(value);
                }
            }
            engine.append(*id, &self.scratch_timestamps, &self.scratch_values)?;
            total += self.scratch_values.len() as u64;
            self.written[index] = due;
        }

        // The profiler: every program on every robot, looked at in turn.
        let due = (elapsed_s * PROFILE_HZ).ceil() as u64;
        for look in self.looked..due {
            let t_s = look as f64 / PROFILE_HZ;
            let t_ns = self.start_ns + (t_s * 1e9) as i64;
            let moving = self.arm.shape.at(self.arm.seed, t_s) != 0.0;
            for prefix in &self.prefixes {
                for index in 0..PROGRAMS.len() {
                    if let Some(mut stack) = look_at(index, look, moving) {
                        let named = format!("{prefix}{}", stack[0]);
                        stack[0] = &named;
                        engine.append_stack(t_ns, &stack)?;
                        total += 1;
                    }
                }
            }
        }
        self.looked = self.looked.max(due);
        Ok(total)
    }
}

impl Source for Robot {
    fn advance_to(&mut self, engine: &Engine, now_ns: i64) -> Result<u64, EngineError> {
        Robot::advance_to(self, engine, now_ns)
    }
}

/// Starts `robots` simulated robots on a background thread, timestamped from the
/// system clock, with `history` of telemetry already written when it returns.
pub fn spawn(engine: Arc<Engine>, robots: usize, history: Duration) -> SyntheticHandle {
    let robot = Robot::register(&engine, robots, start_for(history), history.as_secs_f64());
    drive(engine, robot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Window;

    const SECOND_NS: i64 = 1_000_000_000;

    fn spec_named<'a>(specs: &'a [Spec], name: &str) -> &'a Spec {
        specs
            .iter()
            .find(|spec| spec.name == name)
            .expect("the robot has this signal")
    }

    #[test]
    fn specs_should_make_the_43_signals_the_documentation_promises() {
        // `disrupt-headless` and the frame benchmark say how many signals a robot adds.
        assert_eq!(specs("").len(), 43);
    }

    #[test]
    fn specs_should_give_a_joints_signals_one_seed() {
        let specs = specs("");
        let seed = |name: &str| spec_named(&specs, name).seed;

        assert_eq!(
            [
                seed("arm/joint2/position"),
                seed("arm/joint2/velocity"),
                seed("arm/joint2/current")
            ],
            [2, 2, 2]
        );
    }

    /// Profiles a robot that has run for 20 s, over `[t0_s, t1_s)`.
    fn profile_between(t0_s: f64, t1_s: f64) -> crate::CallNode {
        let engine = Engine::new(1);
        let mut robot = Robot::register(&engine, 1, 0, 60.0);
        robot.advance_to(&engine, 20 * SECOND_NS).expect("forwards");
        engine.profile((t0_s * 1e9) as i64, (t1_s * 1e9) as i64)
    }

    fn child<'a>(node: &'a crate::CallNode, name: &str) -> Option<&'a crate::CallNode> {
        node.children.iter().find(|c| c.name == name)
    }

    #[test]
    fn the_profiler_should_find_all_three_programs() {
        let root = profile_between(0.0, 20.0);
        let mut names: Vec<&str> = root.children.iter().map(|c| c.name.as_str()).collect();
        names.sort_unstable();

        assert_eq!(names, ["camera", "disrupt-module", "viam-server"]);
    }

    #[test]
    fn the_profiler_should_find_the_planner_while_the_arm_moves() {
        // The first joint moves for 1.5 s at the start of every 4 s.
        let root = profile_between(4.0, 5.5);

        let server = child(&root, "viam-server").expect("sampled");
        assert!(child(server, "motion.Move").is_some_and(|m| m.total() > 50));
    }

    #[test]
    fn the_profiler_should_not_find_the_planner_while_the_arm_is_still() {
        let root = profile_between(6.0, 8.0);

        let server = child(&root, "viam-server").expect("sampled");
        assert!(child(server, "motion.Move").is_none());
    }

    #[test]
    fn the_profiler_should_name_each_robots_programs_apart() {
        let engine = Engine::new(1);
        let mut robot = Robot::register(&engine, 2, 0, 10.0);
        robot.advance_to(&engine, 5 * SECOND_NS).expect("forwards");

        let root = engine.profile(0, 5 * SECOND_NS);

        assert!(child(&root, "robot1/camera").is_some());
    }

    #[test]
    fn the_profiler_should_give_the_same_profile_in_one_step_or_many() {
        let whole = Engine::new(1);
        let parts = Engine::new(1);
        let mut one = Robot::register(&whole, 1, 0, 30.0);
        let mut many = Robot::register(&parts, 1, 0, 30.0);

        one.advance_to(&whole, 9 * SECOND_NS).expect("forwards");
        for step in 1..=9 {
            many.advance_to(&parts, step * SECOND_NS).expect("forwards");
        }

        assert_eq!(
            whole.profile(0, 9 * SECOND_NS),
            parts.profile(0, 9 * SECOND_NS)
        );
    }

    #[test]
    fn specs_should_name_every_signal_once() {
        let specs = specs("");
        let mut names: Vec<&str> = specs.iter().map(|s| s.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();

        assert_eq!(names.len(), specs.len());
    }

    #[test]
    fn specs_should_mix_rates_from_one_hertz_to_one_kilohertz() {
        let mut rates: Vec<u64> = specs("").iter().map(|s| s.rate_hz as u64).collect();
        rates.sort_unstable();
        rates.dedup();

        assert_eq!(rates, [1, 5, 10, 30, 50, 100, 500, 1_000]);
    }

    #[test]
    fn specs_should_give_every_signal_but_the_gripper_state_a_unit() {
        let unitless: Vec<String> = specs("")
            .into_iter()
            .filter(|s| s.unit.is_empty())
            .map(|s| s.name)
            .collect();

        assert_eq!(unitless, ["gripper/state"]);
    }

    #[test]
    fn specs_should_prefix_every_name() {
        assert!(
            specs("robot3/")
                .iter()
                .all(|s| s.name.starts_with("robot3/"))
        );
    }

    #[test]
    fn a_joint_should_hold_still_between_moves() {
        let shape = Shape::JointVelocity {
            reach: 1.0,
            every_s: 4.0,
            move_s: 1.5,
        };

        // 2 s into a 4 s segment whose move takes 1.5 s.
        assert_eq!(shape.at(0, 6.0), 0.0);
    }

    #[test]
    fn a_joint_should_arrive_at_its_set_point_without_a_jump() {
        let shape = Shape::JointPosition {
            reach: 1.0,
            every_s: 4.0,
            move_s: 1.5,
        };

        let just_before = shape.at(0, 5.499_999);
        let after = shape.at(0, 5.5);

        assert!(
            (just_before - after).abs() < 1e-6,
            "{just_before} then {after}"
        );
    }

    #[test]
    fn a_joint_should_reach_no_further_than_its_reach() {
        let shape = Shape::JointPosition {
            reach: 1.2,
            every_s: 4.0,
            move_s: 1.5,
        };

        let furthest = (0..10_000)
            .map(|i| shape.at(7, i as f64 * 0.05).abs())
            .fold(0.0, f64::max);

        assert!(furthest <= 1.2, "reached {furthest}");
    }

    #[test]
    fn velocity_should_be_the_rate_of_change_of_position() {
        let (reach, every_s, move_s) = (1.0, 4.0, 1.5);
        let position = Shape::JointPosition {
            reach,
            every_s,
            move_s,
        };
        let velocity = Shape::JointVelocity {
            reach,
            every_s,
            move_s,
        };
        let (t, dt) = (8.6, 1e-6);

        let slope = (position.at(3, t + dt) - position.at(3, t - dt)) / (2.0 * dt);

        assert!((slope - velocity.at(3, t)).abs() < 1e-4);
    }

    #[test]
    fn steps_should_switch_levels_at_once_without_a_ramp() {
        let shape = Shape::Steps {
            levels: &[0.0, 1.0],
            hold_s: 7.0,
            ramp_s: 0.0,
        };

        assert_eq!([shape.at(0, 6.999), shape.at(0, 7.0)], [0.0, 1.0]);
    }

    #[test]
    fn steps_should_pass_halfway_through_a_ramp() {
        let shape = Shape::Steps {
            levels: &[0.0, 0.08],
            hold_s: 7.0,
            ramp_s: 0.5,
        };

        assert!((shape.at(0, 7.25) - 0.04).abs() < 1e-12);
    }

    #[test]
    fn a_dropout_should_send_one_gap_then_nothing() {
        let lidar = spec_named(&specs(""), "lidar/scan_rate").clone();
        // 10 Hz, out from 27 s to 30 s: samples 270 to 299.

        let sent: Vec<Option<bool>> = (269..=300)
            .map(|n| lidar.sample(0, n).map(f64::is_nan))
            .collect();

        let mut expected = vec![Some(false), Some(true)];
        expected.extend([None; 29]);
        expected.push(Some(false));
        assert_eq!(sent, expected);
    }

    #[test]
    fn register_should_keep_the_same_stretch_of_time_for_every_rate() {
        let engine = Engine::new(1);
        let mut robot = Robot::register(&engine, 1, 0, 2.0);
        robot
            .advance_to(&engine, 10 * SECOND_NS)
            .expect("time only moves forwards");

        let frame = engine
            .query(&crate::Query {
                signals: robot.signal_ids(),
                window: Window::Latest {
                    span_ns: 10 * SECOND_NS,
                },
                buckets: 4,
            })
            .expect("query is valid");

        // Every signal still holds about its last two seconds, whatever its rate.
        let extent = frame.extent.expect("there is data");
        assert!(extent.oldest_ns >= 7 * SECOND_NS, "{extent:?}");
    }

    #[test]
    fn register_should_name_robots_apart_when_there_are_several() {
        let engine = Engine::new(1);
        Robot::register(&engine, 2, 0, 1.0);

        let names: Vec<String> = engine.catalog().into_iter().map(|m| m.name).collect();

        assert!(names.contains(&"robot0/gripper/state".to_owned()));
        assert!(names.contains(&"robot1/gripper/state".to_owned()));
    }

    #[test]
    fn advance_to_should_produce_the_same_data_in_one_step_or_many() {
        let whole = Engine::new(1);
        let parts = Engine::new(1);
        let mut one = Robot::register(&whole, 1, 0, 120.0);
        let mut many = Robot::register(&parts, 1, 0, 120.0);

        one.advance_to(&whole, 65 * SECOND_NS).expect("forwards");
        for step in 1..=13 {
            many.advance_to(&parts, step * 5 * SECOND_NS)
                .expect("forwards");
        }

        let ids = one.signal_ids();
        let read = |engine: &Engine| engine.read(&ids, 0, 65 * SECOND_NS).expect("valid");
        assert_eq!(read(&whole), read(&parts));
    }

    #[test]
    fn advance_to_should_leave_a_gap_where_the_lidar_drops_out() {
        let engine = Engine::new(1);
        let mut robot = Robot::register(&engine, 1, 0, 120.0);
        robot.advance_to(&engine, 40 * SECOND_NS).expect("forwards");
        let lidar = engine
            .catalog()
            .into_iter()
            .find(|m| m.name == "lidar/scan_rate")
            .expect("registered")
            .id;

        // From 27 s to 30 s: the one NaN that marks the gap, and nothing else.
        let during = engine
            .read(&[lidar], 27 * SECOND_NS, 30 * SECOND_NS - 1)
            .expect("valid")
            .remove(0);

        assert_eq!(
            (during.summary, during.at_end.map(|s| s.value.is_nan())),
            (None, Some(true))
        );
    }
}
