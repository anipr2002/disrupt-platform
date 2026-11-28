//! Moving an arm along a plan that was seen before it ran.
//!
//! [`Connector::plan`] asks the machine's motion service how to move an arm's end to a
//! pose, without moving anything, and keeps the answer as a [`Plan`]: the arm's joints
//! at each step, with what a person needs to judge it before it runs. viam-server
//! always has a motion service, called `builtin`, which plans around every part of the
//! machine that has a shape in its frame system. It is also handed every obstacle the
//! machine's world state stores hold, so a plan avoids everything the Scene shows; a
//! store that cannot say what it holds stops the plan (see `obstacles.rs`).
//!
//! [`Connector::run_plan`] runs a kept plan exactly: it hands the arm's own
//! `MoveThroughJointPositions` the very steps planned, in the connector's session,
//! after checking that every arm in the plan still stands where the plan starts, with
//! the machine's speed limit as the call's `options` (see `limit.rs`), so no run goes
//! at whatever the arm's driver defaults to. That
//! call, rather than the motion service's `execute`, because it moves only the arm the
//! plan is for, where `execute` sends every arm in the plan back to where it stood when
//! the plan was made, and because viam-server stops it two seconds after this app falls
//! silent, which it does not do for anything the motion service runs (see
//! `docs/learnings.md`, 2026-11-18). A stop wins over it as over any command.
//!
//! # What a plan says, and where it comes from (`docs/learnings.md`)
//!
//! - The motion service answers `DoCommand {"plan": <MoveRequest as protobuf JSON>}`
//!   with each step's inputs for every part with joints, in radians or millimetres. The
//!   first step is where everything stands. Nothing moves.
//! - A plan holds joints only. Where the arm's end goes, and what it touches, is worked
//!   out here from the kinematic model the frame system carries, by the same rules the
//!   Scene draws with.
//! - The planner ignores an obstacle, for whichever moving parts already touch it where
//!   the move starts, for the whole move, so the arm may pass through it. A plan says
//!   which obstacles those are ([`Plan::touching`]), since the person approving it will
//!   trust the picture.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::MachineError;
use crate::client::Client;
use crate::collide::{solid, touch};
use crate::command::{self, Pose};
use crate::connector::Connector;
use crate::drivers::Pacing;
use crate::frames::{FrameSystem, Model};
use crate::kinematics::{hangs_below, joint_order, place, unit_of};
use crate::limit::MoveLimit;
use crate::obstacles::{Obstacle, world_state};
use crate::pace::{self, Paced};
use crate::plan_log::{OPERATOR, PlanEvent, PlanHappened, PlanLog, PlanRun, RunState};
use crate::proto::viam::component::arm;

/// The kind of resource a motion service is.
pub(crate) const MOTION: &str = "rdk:service:motion";
/// Where a motion service's calls are.
const MOTION_SERVICE: &str = "viam.service.motion.v1.MotionService";
/// The motion service every viam-server has without configuring one.
const BUILTIN: &str = "builtin";
const ARM: &str = "rdk:component:arm";
const GANTRY: &str = "rdk:component:gantry";

/// How far a joint may be from where a plan starts, and the plan still run: degrees for
/// a joint that turns, millimetres for one that slides. A tenth of a degree moves the
/// end of a metre-long arm under 2 mm; a real arm reports its joints far closer.
pub const START_TOLERANCE: f64 = 0.1;
/// How many plans are kept, the newest. A plan forgotten cannot be run.
pub const MOST_PLANS: usize = 64;
/// How many points of the path between each pair of steps are measured. The arm goes
/// straight between steps in joint space, which is not straight in space.
const PATH_SAMPLES: usize = 20;
/// How long the motion service may take to plan. Its own planner gives up sooner.
const PLAN_TIMEOUT: Duration = Duration::from_secs(120);
/// How close an input of a part not being moved must stay to where it starts, for the
/// plan to count as not moving it.
const STILL: f64 = 1e-9;

/// Where an arm's end is to go.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Goal {
    /// The frame the pose is in: [`WORLD`](crate::WORLD), another part's frame, or `None` for the
    /// arm's own base, which is the frame its end pose is read in.
    pub frame: Option<String>,
    /// The part to put at `pose`: one mounted on the arm, such as its gripper, by its
    /// frame's name; `None` for the arm's own end. The arm moves either way. Absent from
    /// goals made before it was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    /// Where the end, or the part, is to be, and which way it is to face.
    pub pose: Pose,
}

/// Something the arm already touches where a plan starts, so the planner did not keep
/// it away from it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Touch {
    /// What it touches: a part of the machine by its frame's name, or one link of a part
    /// with links, as `arm2 upper_arm_link`.
    pub obstacle: String,
    /// The moving parts that touch it: the arm's links by name, and parts mounted on the
    /// arm by their frame's.
    pub parts: Vec<String>,
}

/// A move of one arm, planned and kept, to be shown and then run exactly. Read back
/// from JSON it is only to be looked at: it carries none of what running it checks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    /// Its number, unique for as long as the app runs.
    pub plan: u64,
    /// The arm it moves.
    pub component: String,
    /// Where the arm's end was asked to go.
    pub goal: Goal,
    /// The arm's joints at each step, in the arm's own units, from its base outwards.
    /// The first step is where it stood when the plan was made, and the last is the
    /// goal. The arm goes straight between steps in joint space.
    pub steps: Vec<Vec<f64>>,
    /// Each joint's unit: `deg` for a joint that turns, `mm` for one that slides.
    pub units: Vec<String>,
    /// How far each joint goes over the whole move, in its unit.
    pub travel: Vec<f64>,
    /// How far the arm's end goes, in millimetres.
    pub path_mm: f64,
    /// What the arm already touches where it starts. The planner keeps none of these
    /// away from the parts touching them, for the whole move.
    pub touching: Vec<Touch>,
    /// Shapes that could not be checked for touching, by name: meshes and point clouds,
    /// whose shapes are not kept, and obstacles in a frame this app cannot place.
    pub unchecked: Vec<String>,
    /// How long the motion service took to plan it, in milliseconds.
    pub planned_ms: f64,
    /// When it was made, in nanoseconds since 1970. Sent as text, as JSON numbers
    /// cannot hold it exactly.
    #[serde(serialize_with = "as_text", deserialize_with = "from_text")]
    pub t_ns: i64,
    /// Who asked for it: [`OPERATOR`], or the name an agent gave itself. Absent from
    /// plans recorded before it was kept.
    #[serde(default)]
    pub by: String,
    /// Whether this app worked out the joints itself (`solve.rs`), for an arm the
    /// motion service cannot plan for. Such a plan goes straight to them in joint
    /// space, and what keeps it clear of obstacles is only this app's check of that
    /// path, not a planner's search. Absent from plans recorded before it was kept.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub solved: bool,
    /// Every part's inputs where the plan starts, in the part's own units, for parts
    /// other than the arm: where they must still be for the plan to hold.
    #[serde(skip)]
    others: HashMap<String, Vec<f64>>,
}

fn as_text<S: serde::Serializer>(n: &i64, to: S) -> Result<S::Ok, S::Error> {
    to.serialize_str(&n.to_string())
}

fn from_text<'de, D: serde::Deserializer<'de>>(from: D) -> Result<i64, D::Error> {
    let text = String::deserialize(from)?;
    text.parse().map_err(serde::de::Error::custom)
}

/// The plans kept, newest last.
#[derive(Default)]
pub(crate) struct PlanBook {
    next: u64,
    /// Each with the connection it was made on.
    kept: VecDeque<(u64, Arc<Plan>)>,
    /// What became of the plans, for the recorder.
    log: PlanLog,
}

impl PlanBook {
    /// Keeps `plan`, made on connection `generation`, numbering it.
    fn keep(&mut self, generation: u64, mut plan: Plan) -> Arc<Plan> {
        self.next += 1;
        plan.plan = self.next;
        let plan = Arc::new(plan);
        if self.kept.len() == MOST_PLANS {
            self.kept.pop_front();
        }
        self.kept.push_back((generation, Arc::clone(&plan)));
        self.log
            .add(generation, plan.t_ns, PlanHappened::Made(Arc::clone(&plan)));
        plan
    }

    /// Plan `id`, if kept, with the connection it was made on.
    fn get(&self, id: u64) -> Option<(u64, Arc<Plan>)> {
        self.kept
            .iter()
            .find(|(_, plan)| plan.plan == id)
            .map(|(generation, plan)| (*generation, Arc::clone(plan)))
    }
}

/// A `MoveRequest` in protobuf JSON, which the built-in motion service's `plan` takes,
/// with `world_state` the obstacles to plan around besides the machine's own parts.
fn move_request(service: &str, component: &str, goal: &Goal, world_state: &Value) -> String {
    let pose = &goal.pose;
    json!({
        "name": service,
        // The motion service moves the arm to put whichever frame it is named at the pose.
        "component_name": goal.part.as_deref().unwrap_or(component),
        "destination": {
            "reference_frame": goal.frame.clone().unwrap_or_else(|| format!("{component}_origin")),
            "pose": {
                "x": pose.x, "y": pose.y, "z": pose.z,
                "o_x": pose.o_x, "o_y": pose.o_y, "o_z": pose.o_z,
                "theta": pose.theta,
            },
        },
        "world_state": world_state,
    })
    .to_string()
}

/// The steps of a `plan` reply: each a map from a part's name to its inputs.
fn steps_of(reply: &Value) -> Result<Vec<HashMap<String, Vec<f64>>>, MachineError> {
    let odd = |what: &str| MachineError::Protocol {
        what: format!("a plan {what}"),
    };
    if reply.get("plan_partialwp").is_some_and(|w| !w.is_null()) {
        return Err(MachineError::Call {
            method: "planning".to_owned(),
            reason: "the motion service found only part of the way".to_owned(),
        });
    }
    let list = reply
        .get("plan")
        .and_then(Value::as_array)
        .ok_or_else(|| odd("that is not a list of steps"))?;
    list.iter()
        .map(|step| {
            step.as_object()
                .ok_or_else(|| odd("step that is not a map of parts"))?
                .iter()
                .map(|(part, inputs)| {
                    let inputs = inputs
                        .as_array()
                        .ok_or_else(|| odd("part's inputs that are not a list"))?
                        .iter()
                        .map(|v| v.as_f64().ok_or_else(|| odd("input that is not a number")))
                        .collect::<Result<Vec<f64>, _>>()?;
                    Ok((part.clone(), inputs))
                })
                .collect()
        })
        .collect()
}

/// A part's inputs as the motion service gives them, radians for a joint that turns,
/// in the units the part's own API uses: degrees for those.
fn in_part_units(model: Option<&Model>, inputs: &[f64]) -> Vec<f64> {
    let Some(model) = model else {
        return inputs.to_vec();
    };
    let order = joint_order(model);
    inputs
        .iter()
        .enumerate()
        .map(|(i, value)| match order.get(i).map(|j| unit_of(j)) {
            Some("deg") => value.to_degrees(),
            _ => *value,
        })
        .collect()
}

/// Each joint's unit, in the order of its inputs.
fn units_of(model: &Model) -> Vec<String> {
    joint_order(model)
        .into_iter()
        .map(|joint| unit_of(joint).to_owned())
        .collect()
}

/// How far each joint goes over `steps`, summed.
fn travel_of(steps: &[Vec<f64>]) -> Vec<f64> {
    let joints = steps.first().map_or(0, Vec::len);
    (0..joints)
        .map(|j| {
            steps
                .windows(2)
                .map(|pair| (pair[1][j] - pair[0][j]).abs())
                .sum()
        })
        .collect()
}

/// The parts besides `component` that the plan moves, which this app will not run.
fn others_moving(steps: &[HashMap<String, Vec<f64>>], component: &str) -> Vec<String> {
    let Some(first) = steps.first() else {
        return Vec::new();
    };
    let mut moving: Vec<String> = first
        .iter()
        .filter(|(part, _)| part.as_str() != component)
        .filter(|(part, start)| {
            steps.iter().any(|step| {
                step.get(*part).is_none_or(|inputs| {
                    inputs.len() != start.len()
                        || inputs
                            .iter()
                            .zip(start.iter())
                            .any(|(a, b)| (a - b).abs() > STILL)
                })
            })
        })
        .map(|(part, _)| part.clone())
        .collect();
    moving.sort();
    moving
}

/// How far the end of `component` goes along `steps`, in millimetres, going straight
/// in joint space between them.
fn path_length(
    system: &FrameSystem,
    component: &str,
    part: Option<&str>,
    inputs: &HashMap<String, Vec<f64>>,
    steps: &[Vec<f64>],
) -> f64 {
    let measured = part.unwrap_or(component);
    let mut total = 0.0;
    let mut last: Option<[f64; 3]> = None;
    let end_at = |joints: &[f64]| {
        let placed = place(system, &|name| {
            if name == component {
                joints.to_vec()
            } else {
                inputs.get(name).cloned().unwrap_or_default()
            }
        });
        placed.frame(measured).map(|p| p.point())
    };
    for (i, pair) in steps.windows(2).enumerate() {
        let from = if i == 0 { 0 } else { 1 };
        for k in from..=PATH_SAMPLES {
            #[expect(clippy::cast_precision_loss, reason = "a count of twenty")]
            let f = k as f64 / PATH_SAMPLES as f64;
            let joints: Vec<f64> = pair[0]
                .iter()
                .zip(&pair[1])
                .map(|(a, b)| a + (b - a) * f)
                .collect();
            if let Some(end) = end_at(&joints) {
                if let Some(before) = last {
                    total += (0..3)
                        .map(|i| (end[i] - before[i]).powi(2))
                        .sum::<f64>()
                        .sqrt();
                }
                last = Some(end);
            }
        }
    }
    total
}

/// What the parts that move with `component` touch where they stand, with every part's
/// inputs in `inputs`, among the machine's parts and the obstacles its world state
/// stores hold (`reported`); and the shapes that could not be checked.
fn touching(
    system: &FrameSystem,
    component: &str,
    inputs: &HashMap<String, Vec<f64>>,
    reported: &[Obstacle],
) -> (Vec<Touch>, Vec<String>) {
    let placed = place(system, &|name| {
        inputs.get(name).cloned().unwrap_or_default()
    });
    let moves = |frame: &str| frame == component || hangs_below(system, frame, component);
    let mut unchecked = Vec::new();
    let name_of = |shape: &crate::kinematics::PlacedShape, mover: bool| match (
        &shape.link,
        mover && shape.frame == component,
    ) {
        (Some(link), true) => link.clone(),
        (Some(link), false) => format!("{} {link}", shape.frame),
        (None, _) => shape.frame.clone(),
    };
    let mut movers = Vec::new();
    let mut obstacles = Vec::new();
    for shape in &placed.shapes {
        let mover = moves(&shape.frame);
        // A link before the arm's first joint never moves, so nothing it touches matters.
        if shape.frame == component && !shape.after_joint {
            continue;
        }
        let name = name_of(shape, mover);
        match solid(&shape.shape, shape.world) {
            Some(solid) if mover => movers.push((name, solid)),
            Some(solid) => obstacles.push((name, solid)),
            None => unchecked.push(name),
        }
    }
    // The planner places a store's obstacle where its frame is when the move starts, and
    // keeps it there.
    for obstacle in reported {
        let Some(geometry) = &obstacle.geometry else {
            continue;
        };
        let at = placed
            .frame(&obstacle.parent)
            .map(|frame| frame.then(obstacle.placement).then(geometry.center));
        match at.and_then(|at| solid(&geometry.shape, at)) {
            Some(solid) => obstacles.push((obstacle.name.clone(), solid)),
            None => unchecked.push(obstacle.name.clone()),
        }
    }
    let mut touches: Vec<Touch> = Vec::new();
    for (obstacle, against) in &obstacles {
        let parts: Vec<String> = movers
            .iter()
            .filter(|(_, part)| touch(part, against))
            .map(|(name, _)| name.clone())
            .collect();
        if parts.is_empty() {
            continue;
        }
        match touches.iter_mut().find(|t| &t.obstacle == obstacle) {
            Some(known) => known.parts.extend(parts),
            None => touches.push(Touch {
                obstacle: obstacle.clone(),
                parts,
            }),
        }
    }
    for found in &mut touches {
        found.parts.sort();
        found.parts.dedup();
    }
    touches.sort_by(|a, b| a.obstacle.cmp(&b.obstacle));
    unchecked.sort();
    unchecked.dedup();
    (touches, unchecked)
}

fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX))
}

/// Turns a plan the motion service gave into one of this app's, before it is numbered,
/// made around the parts of `system` and the obstacles in `reported`.
fn make_plan(
    system: &FrameSystem,
    component: &str,
    goal: &Goal,
    reply: &Value,
    planned_ms: f64,
    reported: &[Obstacle],
) -> Result<Plan, MachineError> {
    let raw = steps_of(reply)?;
    let arm = system
        .frames
        .iter()
        .find(|f| f.name == component)
        .and_then(|f| f.model.as_ref())
        .ok_or_else(|| MachineError::InvalidCommand {
            reason: format!("{component} has no kinematic model in the frame system"),
        })?;
    let others = others_moving(&raw, component);
    if !others.is_empty() {
        return Err(MachineError::InvalidCommand {
            reason: format!(
                "the plan also moves {}, and this app runs a plan on one arm only",
                others.join(", ")
            ),
        });
    }
    let model_of = |name: &str| {
        system
            .frames
            .iter()
            .find(|f| f.name == name)
            .and_then(|f| f.model.as_ref())
    };
    let steps: Vec<Vec<f64>> = raw
        .iter()
        .map(|step| {
            step.get(component)
                .map(|inputs| in_part_units(Some(arm), inputs))
                .ok_or_else(|| MachineError::Protocol {
                    what: format!("a plan step with no inputs for {component}"),
                })
        })
        .collect::<Result<_, _>>()?;
    if steps.len() < 2 {
        return Err(MachineError::Protocol {
            what: format!("a plan of {} steps", steps.len()),
        });
    }
    let inputs: HashMap<String, Vec<f64>> = raw[0]
        .iter()
        .map(|(part, values)| (part.clone(), in_part_units(model_of(part), values)))
        .collect();
    plan_of(system, component, goal, inputs, steps, planned_ms, reported)
}

/// A plan of the arm `component` through `steps`, in its own units, with every part's
/// inputs where it starts as `inputs` has them: what it touches there, how far its end
/// goes, and how far each joint does.
fn plan_of(
    system: &FrameSystem,
    component: &str,
    goal: &Goal,
    mut inputs: HashMap<String, Vec<f64>>,
    steps: Vec<Vec<f64>>,
    planned_ms: f64,
    reported: &[Obstacle],
) -> Result<Plan, MachineError> {
    let arm = system
        .frames
        .iter()
        .find(|f| f.name == component)
        .and_then(|f| f.model.as_ref())
        .ok_or_else(|| MachineError::InvalidCommand {
            reason: format!("{component} has no kinematic model in the frame system"),
        })?;
    if steps.len() < 2 {
        return Err(MachineError::Protocol {
            what: format!("a plan of {} steps", steps.len()),
        });
    }
    let (touching, unchecked) = touching(system, component, &inputs, reported);
    let path_mm = path_length(system, component, goal.part.as_deref(), &inputs, &steps);
    inputs.remove(component);
    Ok(Plan {
        plan: 0,
        component: component.to_owned(),
        goal: goal.clone(),
        travel: travel_of(&steps),
        units: units_of(arm),
        steps,
        path_mm,
        touching,
        unchecked,
        planned_ms,
        t_ns: now_ns(),
        by: String::new(),
        solved: false,
        others: inputs,
    })
}

/// A plan this app works out itself (`solve.rs`): the joints that put the arm's end, or
/// the part named, at `goal`, with every other part where `inputs` has it, reached in a
/// straight line in joint space. Refused when no joints reach the goal, and when the
/// arm would touch on the way anything it does not already touch where it starts, the
/// rule viam-server's planner keeps too.
fn solved_plan(
    system: &FrameSystem,
    component: &str,
    goal: &Goal,
    inputs: HashMap<String, Vec<f64>>,
    reported: &[Obstacle],
) -> Result<Plan, MachineError> {
    let started = Instant::now();
    let end = goal.part.as_deref().unwrap_or(component);
    let pose = &goal.pose;
    let wanted = crate::frames::Placement {
        x: pose.x,
        y: pose.y,
        z: pose.z,
        rotation: crate::frames::Rotation::from_orientation_vector(
            pose.o_x, pose.o_y, pose.o_z, pose.theta,
        ),
    };
    let target = crate::solve::in_world(system, component, goal.frame.as_deref(), wanted, &inputs)
        .ok_or_else(|| MachineError::InvalidCommand {
            reason: format!(
                "the goal is in {}, which cannot be placed",
                goal.frame.as_deref().unwrap_or(component)
            ),
        })?;
    let from = inputs
        .get(component)
        .cloned()
        .ok_or_else(|| MachineError::InvalidCommand {
            reason: format!("where {component}'s joints are is not known"),
        })?;
    let to = crate::solve::solve(system, component, end, target, &inputs).map_err(|missed| {
        MachineError::InvalidCommand {
            reason: format!(
                "no joints of {component} put {end} there: the closest come {:.0} mm and {:.1}° away",
                missed.mm, missed.deg
            ),
        }
    })?;
    let (before, _) = touching(system, component, &inputs, reported);
    let already = |obstacle: &str, part: &str| {
        before
            .iter()
            .any(|t| t.obstacle == obstacle && t.parts.iter().any(|p| p == part))
    };
    for k in 1..=PATH_SAMPLES {
        #[expect(clippy::cast_precision_loss, reason = "a count of twenty")]
        let f = k as f64 / PATH_SAMPLES as f64;
        let mut on_the_way = inputs.clone();
        on_the_way.insert(
            component.to_owned(),
            from.iter().zip(&to).map(|(a, b)| a + (b - a) * f).collect(),
        );
        let (now, _) = touching(system, component, &on_the_way, reported);
        for found in &now {
            if let Some(part) = found.parts.iter().find(|p| !already(&found.obstacle, p)) {
                return Err(MachineError::InvalidCommand {
                    reason: format!(
                        "moving {component} straight there, {part} would hit {}",
                        found.obstacle
                    ),
                });
            }
        }
    }
    let planned_ms = started.elapsed().as_secs_f64() * 1e3;
    let mut plan = plan_of(
        system,
        component,
        goal,
        inputs,
        vec![from, to],
        planned_ms,
        reported,
    )?;
    plan.solved = true;
    Ok(plan)
}

/// What the arm is handed to run `plan`: every step, exactly as planned, no faster
/// than `limit`.
fn through_request(plan: &Plan, limit: MoveLimit) -> arm::v1::MoveThroughJointPositionsRequest {
    arm::v1::MoveThroughJointPositionsRequest {
        name: plan.component.clone(),
        positions: plan
            .steps
            .iter()
            .map(|values| arm::v1::JointPositions {
                values: values.clone(),
            })
            .collect(),
        options: Some(limit.options()),
        extra: None,
    }
}

/// The largest difference between `now` and `then`, as (index, by how much).
fn furthest(now: &[f64], then: &[f64]) -> Option<(usize, f64)> {
    if now.len() != then.len() {
        return Some((now.len().min(then.len()), f64::INFINITY));
    }
    now.iter()
        .zip(then)
        .map(|(a, b)| (a - b).abs())
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(&b.1))
}

impl Client {
    /// Asks the motion service `service` to plan, without moving anything.
    async fn plan_move(
        &self,
        service: &str,
        component: &str,
        goal: &Goal,
        world_state: &Value,
    ) -> Result<(Value, f64), MachineError> {
        let request = json!({ "plan": move_request(service, component, goal, world_state) });
        let request = command::to_struct(&request)?;
        let started = Instant::now();
        let reply = command::do_command(
            &self.clone().with_timeout(PLAN_TIMEOUT),
            MOTION_SERVICE,
            service,
            request,
        )
        .await
        .map_err(|error| match error {
            MachineError::Call { reason, .. } => MachineError::Call {
                method: "planning".to_owned(),
                reason,
            },
            other => other,
        })?;
        Ok((reply, started.elapsed().as_secs_f64() * 1e3))
    }

    /// Where the part called `name`, of kind `api`, stands now, in its own units.
    async fn inputs_now(&self, api: &str, name: &str) -> Result<Option<Vec<f64>>, MachineError> {
        Ok(match api {
            ARM => Some(self.arm_joints(name).await?),
            GANTRY => Some(self.gantry_positions(name).await?),
            _ => None,
        })
    }
}

impl Connector {
    /// [`Connector::plan_by`], asked for by the operator.
    pub fn plan(
        &self,
        component: &str,
        goal: &Goal,
    ) -> impl Future<Output = Result<Arc<Plan>, MachineError>> + Send + 'static {
        self.plan_by(OPERATOR, component, goal)
    }

    /// Asks the connected machine's motion service how to move the end of the arm
    /// `component` to `goal`, without moving anything, and keeps the answer to show and
    /// to run (see [`Connector::run_plan_by`]), saying `by` asked for it: [`OPERATOR`],
    /// or an agent's name. The plan made is written down for the recorder
    /// ([`Connector::plan_events`]).
    ///
    /// Fails with viam-server's reason when there is no way there, and when the plan
    /// would move any other part, which this app does not run. Fails, planning nothing,
    /// for an arm that only says where its joints are ([`MachineError::ReadOnly`]), and
    /// when a world state store on the machine cannot say what it holds
    /// ([`MachineError::ObstaclesUnknown`]).
    pub fn plan_by(
        &self,
        by: &str,
        component: &str,
        goal: &Goal,
    ) -> impl Future<Output = Result<Arc<Plan>, MachineError>> + Send + 'static {
        let checked = self.current().and_then(|current| {
            let is_arm = current
                .resources
                .iter()
                .any(|r| r.name == component && r.api == ARM);
            if !is_arm {
                return Err(MachineError::InvalidCommand {
                    reason: format!("{component} is not an arm on the machine"),
                });
            }
            if crate::drivers::read_only(self.model_of(component).as_deref()) {
                return Err(MachineError::ReadOnly {
                    component: component.to_owned(),
                });
            }
            // Parts that refuse every move, to tell whether the arm hangs from one.
            let held: Vec<String> = current
                .resources
                .iter()
                .filter(|r| {
                    r.api == ARM && crate::drivers::read_only(self.model_of(&r.name).as_deref())
                })
                .map(|r| r.name.clone())
                .collect();
            let mut services: Vec<String> = current
                .resources
                .iter()
                .filter(|r| r.api == MOTION)
                .map(|r| r.name.clone())
                .collect();
            services.sort_by_key(|name| name != BUILTIN);
            let service =
                services
                    .into_iter()
                    .next()
                    .ok_or_else(|| MachineError::InvalidCommand {
                        reason: "the machine has no motion service".to_owned(),
                    })?;
            Ok((current, service, held))
        });
        let kept = self.frame_system();
        let generation = self.generation();
        let shared = self.plans_handle();
        let reported = self.obstacles_to_plan_around();
        let component = component.to_owned();
        let goal = goal.clone();
        let by = by.to_owned();
        async move {
            let (current, service, held) = checked?;
            let system = match kept {
                Some((_, system)) => system,
                None => {
                    let names: Vec<_> = current
                        .resources
                        .iter()
                        .map(|r| crate::ResourceName {
                            api: r.api.clone(),
                            name: r.name.clone(),
                        })
                        .collect();
                    Arc::new(current.client.frame_system(&names).await?)
                }
            };
            if !system.frames.iter().any(|f| f.name == component) {
                return Err(MachineError::InvalidCommand {
                    reason: format!(
                        "{component} has no frame in the machine's configuration, so the motion service cannot plan for it"
                    ),
                });
            }
            if let Some(part) = goal.part.as_deref()
                && part != component
                && !hangs_below(&system, part, &component)
            {
                return Err(MachineError::InvalidCommand {
                    reason: format!(
                        "{part} is not mounted on {component}, so moving {component} cannot put it there"
                    ),
                });
            }
            let stores = reported.await?;
            let obstacles: Vec<Obstacle> = stores.iter().map(|h| h.obstacle()).collect();
            // viam-server's planner panics for an arm hanging from a part with many
            // joints that never moves, such as a G1's arm from its body; this app works
            // such an arm's joints out itself.
            let mut plan = if held
                .iter()
                .any(|part| hangs_below(&system, &component, part))
            {
                let mut inputs = HashMap::new();
                for frame in system.frames.iter().filter(|f| f.model.is_some()) {
                    let Some(api) = current
                        .resources
                        .iter()
                        .find(|r| r.name == frame.name)
                        .map(|r| r.api.clone())
                    else {
                        continue;
                    };
                    if let Some(values) = current.client.inputs_now(&api, &frame.name).await? {
                        inputs.insert(frame.name.clone(), values);
                    }
                }
                let system = Arc::clone(&system);
                let component = component.clone();
                let goal = goal.clone();
                tokio::task::spawn_blocking(move || {
                    solved_plan(&system, &component, &goal, inputs, &obstacles)
                })
                .await
                .map_err(|error| MachineError::InvalidCommand {
                    reason: format!("working out the joints stopped: {error}"),
                })??
            } else {
                let (reply, planned_ms) = current
                    .client
                    .plan_move(&service, &component, &goal, &world_state(&stores))
                    .await?;
                make_plan(&system, &component, &goal, &reply, planned_ms, &obstacles)?
            };
            plan.by = by;
            Ok(shared.keep(generation, plan))
        }
    }

    /// Plan `plan`, if it is kept and was made for the machine connected now.
    pub fn planned(&self, plan: u64) -> Option<Arc<Plan>> {
        let generation = self.generation();
        self.plans_handle()
            .get(plan)
            .filter(|(made_on, _)| *made_on == generation)
            .map(|(_, plan)| plan)
    }

    /// [`Connector::run_plan_by`], run by the operator at the machine's speed limit.
    pub fn run_plan(
        &self,
        plan: u64,
    ) -> impl Future<Output = Result<(), MachineError>> + Send + 'static {
        self.run_plan_by(OPERATOR, plan, None)
    }

    /// The speed limit set for the machine connected now, or being connected to: the
    /// default until the operator sets one ([`Connector::set_move_limit`]).
    pub fn move_limit(&self) -> Result<MoveLimit, MachineError> {
        let address = self.status().address.ok_or(MachineError::NotConnected)?;
        Ok(self.limits_handle().of(&address))
    }

    /// Sets the speed limit of the machine connected now to `speed_deg_s` degrees a
    /// second, for as long as the app runs, and gives back the limit set. Fails, setting
    /// nothing, when it is out of range ([`MoveLimit::new`]).
    pub fn set_move_limit(&self, speed_deg_s: f64) -> Result<MoveLimit, MachineError> {
        let address = self.status().address.ok_or(MachineError::NotConnected)?;
        let limit = MoveLimit::new(speed_deg_s)?;
        self.limits_handle().set(&address, limit);
        Ok(limit)
    }

    /// The limit a run asking for `slower` would go at now: the machine's, or slower
    /// when `slower` is ([`MoveLimit::slower`]).
    pub fn run_limit(&self, slower: Option<f64>) -> Result<MoveLimit, MachineError> {
        self.move_limit()?.slower(slower)
    }

    /// What became of the plans made on the machine connected now, numbered after
    /// `after`, oldest first: each plan made, and each run started and ended. The
    /// newest [`MOST_PLAN_EVENTS`](crate::MOST_PLAN_EVENTS) are kept.
    pub fn plan_events(&self, after: u64) -> Vec<PlanEvent> {
        self.plans_handle().events(self.generation(), after)
    }

    /// Runs plan `plan` exactly as it was planned, saying `by` ran it: hands its steps
    /// to the arm's own `MoveThroughJointPositions`, in the connector's session, no
    /// faster than the machine's speed limit, or than `slower` when that is slower
    /// ([`Connector::run_limit`]), and finishes when the arm has gone through them. The
    /// limit is taken when this is called. Its start and how it ended are
    /// written down for the recorder ([`Connector::plan_events`]), unless the future is
    /// dropped before it is polled, when nothing was run.
    ///
    /// Refuses, moving nothing, when an arm or gantry in the plan has moved more than
    /// [`START_TOLERANCE`] since the plan was made ([`MachineError::MovedSincePlanned`]):
    /// the arm would be sent from where it stands to the plan's first step along a path
    /// nobody saw, or the plan would keep clear of where another part no longer is. A
    /// stop wins over it as over [`Connector::command`].
    pub fn run_plan_by(
        &self,
        by: &str,
        plan: u64,
        slower: Option<f64>,
    ) -> impl Future<Output = Result<(), MachineError>> + Send + 'static {
        const METHOD: &str = "MoveThroughJointPositions";
        let found = self
            .planned(plan)
            .ok_or(MachineError::NoSuchPlan { plan })
            .and_then(|plan| {
                let limit = self.run_limit(slower)?;
                let pacing = crate::drivers::pacing(self.model_of(&plan.component).as_deref());
                let prepared = self.prepare(&plan.component, METHOD)?;
                let kinds: HashMap<String, String> = self
                    .status()
                    .resources
                    .into_iter()
                    .map(|r| (r.name, r.api))
                    .collect();
                Ok((plan, limit, pacing, prepared, kinds))
            });
        let book = self.plans_handle();
        let generation = self.generation();
        let by = by.to_owned();
        async move {
            let (plan, limit, pacing, prepared, kinds) = found?;
            let outcome = checked_and_run(plan.as_ref(), limit, pacing, prepared, &kinds, || {
                book.log(
                    generation,
                    PlanHappened::Run(PlanRun {
                        plan: plan.plan,
                        by: by.clone(),
                        state: RunState::Started,
                        reason: None,
                    }),
                );
            })
            .await;
            book.log(
                generation,
                PlanHappened::Run(PlanRun::ended(plan.plan, &by, &outcome)),
            );
            outcome
        }
    }
}

/// Checks that every arm and gantry in `plan` stands where it starts, then tells
/// `started` and hands the arm the plan's steps.
async fn checked_and_run(
    plan: &Plan,
    limit: MoveLimit,
    pacing: Pacing,
    prepared: crate::connector::Prepared,
    kinds: &HashMap<String, String>,
    started: impl FnOnce(),
) -> Result<(), MachineError> {
    let client = prepared.client.clone();
    let mut parts: Vec<(&String, &Vec<f64>)> = plan.others.iter().collect();
    parts.push((&plan.component, &plan.steps[0]));
    for (name, then) in parts {
        let api = kinds.get(name).map_or("", String::as_str);
        let Some(now) = client.inputs_now(api, name).await? else {
            continue;
        };
        if let Some((joint, off)) = furthest(&now, then)
            && off > START_TOLERANCE
        {
            let unit = if api == GANTRY {
                "mm".to_owned()
            } else if name == &plan.component {
                plan.units.get(joint).cloned().unwrap_or_default()
            } else {
                "deg".to_owned()
            };
            return Err(MachineError::MovedSincePlanned {
                component: name.clone(),
                joint,
                off: format!("{off:.2}"),
                unit,
            });
        }
    }
    let long = client.with_timeout(crate::connector::COMMAND_TIMEOUT);
    started();
    if pacing == Pacing::Paced {
        // The driver would take every step at once whatever the limit, so the steps
        // are sent as setpoints no faster than it, the plan's own waypoints among them.
        let paced = Paced::new(&plan.steps, limit);
        let halted = prepared.halted();
        let component = plan.component.clone();
        return prepared
            .run(async move {
                pace::run(&paced, "MoveThroughJointPositions", halted, |step| {
                    long.arm_move_to(&component, step)
                })
                .await
            })
            .await;
    }
    let request = through_request(plan, limit);
    prepared
        .run(async move {
            let _: arm::v1::MoveThroughJointPositionsResponse = long
                .call(
                    "/viam.component.arm.v1.ArmService/MoveThroughJointPositions",
                    request,
                )
                .await?;
            Ok(())
        })
        .await
}

/// The plans kept by one connector, shared with the futures it hands out.
#[derive(Clone)]
pub(crate) struct Plans(Arc<std::sync::Mutex<PlanBook>>);

impl Default for Plans {
    fn default() -> Self {
        Self(Arc::new(std::sync::Mutex::new(PlanBook::default())))
    }
}

impl Plans {
    fn book(&self) -> std::sync::MutexGuard<'_, PlanBook> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn keep(&self, generation: u64, plan: Plan) -> Arc<Plan> {
        self.book().keep(generation, plan)
    }

    fn get(&self, id: u64) -> Option<(u64, Arc<Plan>)> {
        self.book().get(id)
    }

    /// Writes down that `what` happened now, on connection `generation`.
    fn log(&self, generation: u64, what: PlanHappened) {
        self.book().log.add(generation, now_ns(), what);
    }

    /// The events on connection `generation` numbered after `after`.
    fn events(&self, generation: u64, after: u64) -> Vec<PlanEvent> {
        self.book().log.after(generation, after)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frames::{
        Frame, Geometry, Joint, JointKind, Link, Placement, Rotation, Shape, WORLD,
    };

    fn goal() -> Goal {
        Goal {
            frame: Some(WORLD.to_owned()),
            part: None,
            pose: Pose {
                x: 300.0,
                y: -20.0,
                z: 150.0,
                o_x: 0.0,
                o_y: 0.0,
                o_z: -1.0,
                theta: 45.0,
            },
        }
    }

    #[test]
    fn move_request_should_name_the_arm_and_the_goal_frame() {
        let request: Value =
            serde_json::from_str(&move_request("builtin", "arm1", &goal(), &json!({}))).unwrap();

        assert_eq!(request["component_name"], "arm1");
        assert_eq!(request["destination"]["reference_frame"], "world");
        assert_eq!(request["destination"]["pose"]["o_z"], -1.0);
        assert_eq!(request["destination"]["pose"]["theta"], 45.0);
    }

    #[test]
    fn move_request_should_name_the_part_to_put_at_the_pose_when_there_is_one() {
        let mut goal = goal();
        goal.frame = None;
        goal.part = Some("gripper1".to_owned());

        let request: Value =
            serde_json::from_str(&move_request("builtin", "arm1", &goal, &json!({}))).unwrap();

        assert_eq!(request["component_name"], "gripper1");
        assert_eq!(request["destination"]["reference_frame"], "arm1_origin");
    }

    #[test]
    fn goal_should_read_one_written_before_it_named_a_part() {
        let goal: Goal = serde_json::from_value(json!({
            "frame": "world",
            "pose": { "x": 1.0, "y": 2.0, "z": 3.0, "o_x": 0.0, "o_y": 0.0, "o_z": 1.0, "theta": 0.0 }
        }))
        .unwrap();

        assert_eq!(goal.part, None);
    }

    #[test]
    fn move_request_should_put_a_pose_with_no_frame_in_the_arms_own_base() {
        let mut goal = goal();
        goal.frame = None;

        let request: Value =
            serde_json::from_str(&move_request("builtin", "arm1", &goal, &json!({}))).unwrap();

        assert_eq!(request["destination"]["reference_frame"], "arm1_origin");
    }

    #[test]
    fn steps_of_should_read_each_parts_inputs() {
        let reply = json!({ "plan": [ { "arm1": [0.0, 1.0], "arm2": [] }, { "arm1": [0.5, 1.5], "arm2": [] } ] });

        let steps = steps_of(&reply).unwrap();

        assert_eq!(steps.len(), 2);
        assert_eq!(steps[1]["arm1"], [0.5, 1.5]);
    }

    #[test]
    fn steps_of_should_refuse_a_partial_plan() {
        let reply = json!({ "plan": [ { "arm1": [0.0] } ], "plan_partialwp": 1 });

        assert!(matches!(steps_of(&reply), Err(MachineError::Call { .. })));
    }

    #[test]
    fn steps_of_should_refuse_a_plan_that_is_not_a_list() {
        assert!(matches!(
            steps_of(&json!({ "plan": "soon" })),
            Err(MachineError::Protocol { .. })
        ));
    }

    fn revolute(id: &str, parent: &str) -> Joint {
        Joint {
            id: id.to_owned(),
            parent: parent.to_owned(),
            kind: JointKind::Revolute,
            axis: [0.0, 0.0, 1.0],
            min: None,
            max: None,
        }
    }

    fn rail_and_turn() -> Model {
        Model {
            links: Vec::new(),
            joints: vec![
                Joint {
                    kind: JointKind::Prismatic,
                    ..revolute("rail", WORLD)
                },
                revolute("turn", "rail"),
            ],
            output: None,
        }
    }

    #[test]
    fn in_part_units_should_give_turning_joints_in_degrees_and_sliding_ones_in_millimetres() {
        let units = in_part_units(
            Some(&rail_and_turn()),
            &[120.0, std::f64::consts::FRAC_PI_2],
        );

        assert!((units[0] - 120.0).abs() < 1e-12);
        assert!((units[1] - 90.0).abs() < 1e-12);
    }

    #[test]
    fn travel_should_sum_each_joints_moves_both_ways() {
        let travel = travel_of(&[vec![0.0, 10.0], vec![30.0, 10.0], vec![20.0, -5.0]]);

        assert_eq!(travel, [40.0, 15.0]);
    }

    #[test]
    fn others_moving_should_name_a_second_arm_the_plan_moves() {
        let step = |a: f64, b: f64| {
            HashMap::from([("arm1".to_owned(), vec![a]), ("arm2".to_owned(), vec![b])])
        };

        assert_eq!(
            others_moving(&[step(0.0, 0.0), step(1.0, 0.0)], "arm1"),
            Vec::<String>::new()
        );
        assert_eq!(
            others_moving(&[step(0.0, 0.0), step(1.0, 0.5)], "arm1"),
            ["arm2"]
        );
    }

    #[test]
    fn furthest_should_find_the_joint_that_moved_most() {
        assert_eq!(
            furthest(&[0.0, 12.0, 1.0], &[0.0, 0.5, 0.0]),
            Some((1, 11.5))
        );
    }

    fn empty_plan(t_ns: i64) -> Plan {
        Plan {
            plan: 0,
            component: "arm1".to_owned(),
            goal: goal(),
            steps: Vec::new(),
            units: Vec::new(),
            travel: Vec::new(),
            path_mm: 0.0,
            touching: Vec::new(),
            unchecked: Vec::new(),
            planned_ms: 0.0,
            t_ns,
            by: OPERATOR.to_owned(),
            solved: false,
            others: HashMap::new(),
        }
    }

    #[test]
    fn a_plan_should_send_its_time_as_text() {
        let json = serde_json::to_value(empty_plan(1_763_000_000_123_456_789)).unwrap();

        assert_eq!(json["t_ns"], "1763000000123456789");
        assert!(json.get("others").is_none());
        let back: Plan = serde_json::from_value(json).unwrap();
        assert_eq!(back.t_ns, 1_763_000_000_123_456_789);
    }

    #[test]
    fn through_request_should_hand_the_arm_every_step_exactly() {
        let mut plan = empty_plan(0);
        plan.steps = vec![
            vec![0.0, -68.75],
            vec![12.5, -60.000_000_1],
            vec![30.0, -45.0],
        ];

        let request = through_request(&plan, MoveLimit::default());

        assert_eq!(request.name, "arm1");
        let handed: Vec<Vec<f64>> = request.positions.into_iter().map(|p| p.values).collect();
        assert_eq!(handed, plan.steps);
    }

    #[test]
    fn through_request_should_carry_the_speed_limit_it_runs_at() {
        let mut plan = empty_plan(0);
        plan.steps = vec![vec![0.0], vec![90.0]];
        let limit = MoveLimit::new(7.5).unwrap();

        let request = through_request(&plan, limit);

        let options = request.options.expect("a run always carries a limit");
        assert_eq!(options.max_vel_degs_per_sec, Some(7.5));
        assert_eq!(options.max_acc_degs_per_sec2, Some(15.0));
    }

    #[test]
    fn plan_book_should_write_down_each_plan_it_keeps() {
        let mut book = PlanBook::default();

        let kept = book.keep(3, empty_plan(42));

        let events = book.log.after(3, 0);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].t_ns, 42);
        assert_eq!(events[0].what, PlanHappened::Made(kept));
    }

    #[test]
    fn a_plan_should_say_who_asked_for_it_and_read_back_without_it_as_nobody() {
        let mut json = serde_json::to_value(empty_plan(1)).unwrap();
        assert_eq!(json["by"], OPERATOR);
        json.as_object_mut().unwrap().remove("by");

        let back: Plan = serde_json::from_value(json).unwrap();

        assert_eq!(back.by, "");
    }

    #[test]
    fn plan_book_should_number_plans_and_forget_the_oldest() {
        let mut book = PlanBook::default();
        let plan = empty_plan;
        for t in 0..=MOST_PLANS {
            book.keep(7, plan(i64::try_from(t).unwrap()));
        }

        assert!(book.get(1).is_none());
        let (generation, last) = book.get(u64::try_from(MOST_PLANS).unwrap() + 1).unwrap();
        assert_eq!(generation, 7);
        assert_eq!(last.t_ns, i64::try_from(MOST_PLANS).unwrap());
    }

    fn at(x: f64, y: f64, z: f64) -> Placement {
        Placement {
            x,
            y,
            z,
            rotation: Rotation::NONE,
        }
    }

    /// An arm of one joint turning a 200 mm link along x, at the world's origin, with
    /// a base before the joint and a ball on the end.
    fn one_joint_arm() -> Frame {
        Frame {
            name: "arm".to_owned(),
            parent: WORLD.to_owned(),
            offset: Placement::ORIGIN,
            geometry: None,
            model: Some(Model {
                links: vec![
                    Link {
                        id: "base".to_owned(),
                        parent: WORLD.to_owned(),
                        placement: Placement::ORIGIN,
                        geometries: vec![Geometry {
                            label: "base".to_owned(),
                            center: Placement::ORIGIN,
                            shape: Shape::Sphere { radius: 30.0 },
                        }],
                    },
                    Link {
                        id: "reach".to_owned(),
                        parent: "j0".to_owned(),
                        placement: at(200.0, 0.0, 0.0),
                        geometries: vec![Geometry {
                            label: "reach".to_owned(),
                            center: at(200.0, 0.0, 0.0),
                            shape: Shape::Sphere { radius: 10.0 },
                        }],
                    },
                ],
                joints: vec![revolute("j0", "base")],
                output: None,
            }),
            inputs: Vec::new(),
            placed_by: None,
        }
    }

    fn block(name: &str, parent: &str, placement: Placement) -> Frame {
        Frame {
            name: name.to_owned(),
            parent: parent.to_owned(),
            offset: placement,
            geometry: Some(Geometry {
                label: name.to_owned(),
                center: Placement::ORIGIN,
                shape: Shape::Box {
                    x: 20.0,
                    y: 20.0,
                    z: 20.0,
                },
            }),
            model: None,
            inputs: Vec::new(),
            placed_by: None,
        }
    }

    #[test]
    fn touching_should_name_an_obstacle_the_arm_touches_where_it_starts() {
        let system = FrameSystem {
            frames: vec![one_joint_arm(), block("crate", WORLD, at(215.0, 0.0, 0.0))],
        };

        let (touches, _) = touching(
            &system,
            "arm",
            &HashMap::from([("arm".to_owned(), vec![0.0])]),
            &[],
        );

        assert_eq!(
            touches,
            [Touch {
                obstacle: "crate".to_owned(),
                parts: vec!["reach".to_owned()]
            }]
        );
    }

    #[test]
    fn touching_should_say_nothing_of_an_obstacle_out_of_reach() {
        let system = FrameSystem {
            frames: vec![one_joint_arm(), block("crate", WORLD, at(215.0, 0.0, 0.0))],
        };

        // Turned a quarter, the arm's end is at (0, 200, 0), far from the crate.
        let (touches, _) = touching(
            &system,
            "arm",
            &HashMap::from([("arm".to_owned(), vec![90.0])]),
            &[],
        );

        assert!(touches.is_empty());
    }

    #[test]
    fn touching_should_ignore_what_the_arms_base_rests_on() {
        let system = FrameSystem {
            frames: vec![one_joint_arm(), block("table", WORLD, at(0.0, 0.0, -35.0))],
        };

        let (touches, _) = touching(
            &system,
            "arm",
            &HashMap::from([("arm".to_owned(), vec![90.0])]),
            &[],
        );

        assert!(
            touches.is_empty(),
            "the base before the first joint never moves"
        );
    }

    #[test]
    fn touching_should_count_a_part_mounted_on_the_arm_as_moving_with_it() {
        let system = FrameSystem {
            frames: vec![
                one_joint_arm(),
                block("gripper", "arm", at(0.0, 0.0, 0.0)),
                // The gripper and the end's ball both reach 210 mm along x.
                block("crate", WORLD, at(219.0, 0.0, 0.0)),
            ],
        };

        let (touches, _) = touching(
            &system,
            "arm",
            &HashMap::from([("arm".to_owned(), vec![0.0])]),
            &[],
        );

        assert_eq!(touches.len(), 1);
        assert_eq!(touches[0].parts, ["gripper", "reach"]);
    }

    /// An obstacle a store holds: a 20 mm box at `placement` in `parent`.
    fn held_box(name: &str, parent: &str, placement: Placement) -> Obstacle {
        Obstacle {
            service: "seen".to_owned(),
            uuid: String::new(),
            name: name.to_owned(),
            parent: parent.to_owned(),
            placement,
            geometry: block(name, WORLD, Placement::ORIGIN).geometry,
            colour: None,
            opacity: None,
            invisible: false,
        }
    }

    /// A frame with no shape at (100, 0, 0), turned a quarter about z.
    fn table() -> Frame {
        Frame {
            geometry: None,
            ..block(
                "table",
                WORLD,
                Placement {
                    rotation: Rotation::from_axis_angle(0.0, 0.0, 1.0, 90.0),
                    ..at(100.0, 0.0, 0.0)
                },
            )
        }
    }

    #[test]
    fn touching_should_name_an_obstacle_a_store_holds_in_a_parts_frame() {
        let system = FrameSystem {
            frames: vec![one_joint_arm(), table()],
        };
        // The table's -y is the world's +x, so this is at (215, 0, 0), on the arm's end.
        let wall = held_box("wall", "table", at(0.0, -115.0, 0.0));

        let (touches, _) = touching(
            &system,
            "arm",
            &HashMap::from([("arm".to_owned(), vec![0.0])]),
            &[wall],
        );

        assert_eq!(
            touches,
            [Touch {
                obstacle: "wall".to_owned(),
                parts: vec!["reach".to_owned()]
            }]
        );
    }

    #[test]
    fn touching_should_list_a_stores_obstacle_in_an_unknown_frame_as_unchecked() {
        let system = FrameSystem {
            frames: vec![one_joint_arm()],
        };

        let (touches, unchecked) = touching(
            &system,
            "arm",
            &HashMap::new(),
            &[held_box("wall", "nowhere", at(215.0, 0.0, 0.0))],
        );

        assert!(touches.is_empty());
        assert_eq!(unchecked, ["wall"]);
    }

    #[test]
    fn move_request_should_carry_the_world_state() {
        let state = json!({ "obstacles": [ { "reference_frame": "table", "geometries": [] } ] });

        let request: Value =
            serde_json::from_str(&move_request("builtin", "arm1", &goal(), &state)).unwrap();

        assert_eq!(request["world_state"], state);
    }

    #[test]
    fn touching_should_list_a_mesh_as_unchecked() {
        let mut mesh = block("scan", WORLD, at(0.0, 500.0, 0.0));
        if let Some(geometry) = &mut mesh.geometry {
            geometry.shape = Shape::Mesh {
                content_type: "model/stl".to_owned(),
            };
        }
        let system = FrameSystem {
            frames: vec![one_joint_arm(), mesh],
        };

        let (_, unchecked) = touching(&system, "arm", &HashMap::new(), &[]);

        assert_eq!(unchecked, ["scan"]);
    }

    #[test]
    fn path_length_should_follow_the_arc_the_end_sweeps() {
        let system = FrameSystem {
            frames: vec![one_joint_arm()],
        };

        // A quarter turn of a 200 mm reach sweeps a quarter circle, 314 mm.
        let length = path_length(
            &system,
            "arm",
            None,
            &HashMap::new(),
            &[vec![0.0], vec![90.0]],
        );

        let arc = std::f64::consts::FRAC_PI_2 * 200.0;
        assert!((length - arc).abs() < 0.5, "{length} is not about {arc}");
    }

    /// The scene machine: a UR5e on a table with a gripper, as the data link sends it.
    fn scene() -> FrameSystem {
        serde_json::from_str(include_str!(
            "../../../apps/desktop/src/lib/scene/fixtures/scene-machine.frames.json"
        ))
        .expect("the fixture is a frame system")
    }

    const STANDING: [f64; 6] = [0.0, -90.0, 90.0, -90.0, -90.0, 0.0];

    fn standing() -> HashMap<String, Vec<f64>> {
        HashMap::from([("arm1".to_owned(), STANDING.to_vec())])
    }

    /// Where the arm's end is in the world with `joints`.
    fn end_with(system: &FrameSystem, joints: &[f64]) -> Placement {
        let inputs = HashMap::from([("arm1".to_owned(), joints.to_vec())]);
        place(system, &|name| {
            inputs.get(name).cloned().unwrap_or_default()
        })
        .frame("arm1")
        .expect("placed")
    }

    /// A goal in the world at `at`.
    fn goal_at(at: Placement) -> Goal {
        let (o_x, o_y, o_z, theta) = at.rotation.orientation_vector();
        Goal {
            frame: Some(WORLD.to_owned()),
            part: None,
            pose: Pose {
                x: at.x,
                y: at.y,
                z: at.z,
                o_x,
                o_y,
                o_z,
                theta,
            },
        }
    }

    const ELSEWHERE: [f64; 6] = [30.0, -75.0, 60.0, -100.0, -90.0, 20.0];

    #[test]
    fn solved_plan_should_go_from_where_the_arm_stands_to_joints_that_reach_the_goal() {
        let system = scene();
        let target = end_with(&system, &ELSEWHERE);

        let plan = solved_plan(&system, "arm1", &goal_at(target), standing(), &[]).expect("a plan");

        assert!(plan.solved);
        assert_eq!(plan.steps.len(), 2);
        assert_eq!(plan.steps[0], STANDING);
        let reached = end_with(&system, &plan.steps[1]);
        let off = ((reached.x - target.x).powi(2)
            + (reached.y - target.y).powi(2)
            + (reached.z - target.z).powi(2))
        .sqrt();
        assert!(off < crate::solve::WITHIN_MM, "{off} mm off");
    }

    #[test]
    fn solved_plan_should_refuse_a_straight_path_through_something_the_arm_did_not_touch() {
        let system = scene();
        let goal = goal_at(end_with(&system, &ELSEWHERE));
        let clear = solved_plan(&system, "arm1", &goal, standing(), &[]).expect("a plan");
        let halfway: Vec<f64> = clear.steps[0]
            .iter()
            .zip(&clear.steps[1])
            .map(|(a, b)| (a + b) / 2.0)
            .collect();
        let in_the_way = held_box("post", WORLD, end_with(&system, &halfway));

        let refused = solved_plan(&system, "arm1", &goal, standing(), &[in_the_way])
            .expect_err("it would hit the post");

        assert!(refused.to_string().contains("would hit post"), "{refused}");
    }

    #[test]
    fn solved_plan_should_say_how_close_it_came_to_a_goal_out_of_reach() {
        let system = scene();
        let far = Placement {
            x: 6000.0,
            ..end_with(&system, &STANDING)
        };

        let refused =
            solved_plan(&system, "arm1", &goal_at(far), standing(), &[]).expect_err("too far");

        assert!(
            refused.to_string().contains("the closest come"),
            "{refused}"
        );
    }

    #[test]
    fn make_plan_should_give_the_arms_steps_in_degrees() {
        let system = FrameSystem {
            frames: vec![one_joint_arm()],
        };
        let reply =
            json!({ "plan": [ { "arm": [0.0] }, { "arm": [std::f64::consts::FRAC_PI_2] } ] });

        let plan = make_plan(&system, "arm", &goal(), &reply, 12.0, &[]).unwrap();

        assert_eq!(plan.steps.len(), 2);
        assert!((plan.steps[1][0] - 90.0).abs() < 1e-12);
        assert_eq!(plan.units, ["deg"]);
        assert!((plan.travel[0] - 90.0).abs() < 1e-12);
    }

    #[test]
    fn make_plan_should_refuse_a_plan_that_moves_another_part() {
        let mut other = one_joint_arm();
        other.name = "arm2".to_owned();
        let system = FrameSystem {
            frames: vec![one_joint_arm(), other],
        };
        let reply =
            json!({ "plan": [ { "arm": [0.0], "arm2": [0.0] }, { "arm": [1.0], "arm2": [0.3] } ] });

        let refused = make_plan(&system, "arm", &goal(), &reply, 12.0, &[]);

        assert!(
            matches!(refused, Err(MachineError::InvalidCommand { reason }) if reason.contains("arm2"))
        );
    }
}
