//! Working out an arm's joints for a pose of its end, here rather than by viam-server's
//! motion service: for arms that service cannot plan for.
//!
//! viam-server's planner panics for an arm that hangs from a part with many joints,
//! such as a Unitree G1's arm from its 15-joint body (`docs/learnings.md`, 2026-11-27):
//! it sizes a seed cache by every frame with joints. So for such an arm this app finds
//! the joints itself, from the kinematic model the frame system carries, by the same
//! rules the Scene draws with, holding every other part where it stands. The move to
//! them is then a straight line in joint space, checked for what it would touch on the
//! way (`motion.rs`), and run as any plan.
//!
//! The method is damped least squares on a numerical Jacobian, from where the arm
//! stands; when that does not get there, from other starting points spread over its
//! joints' range, keeping the answer whose joints move least. A turn counts as much as moving the end
//! [`MM_PER_RADIAN`] millimetres, roughly the reach of a forearm.

use std::collections::HashMap;

use crate::frames::{FrameSystem, JointKind, Placement, Rotation, WORLD};
use crate::kinematics::{joint_order, model_end, place};

/// How close the end must come to the pose: half a millimetre.
pub(crate) const WITHIN_MM: f64 = 0.5;
/// And how close its turn: a fifth of a degree.
pub(crate) const WITHIN_DEG: f64 = 0.2;
/// How many millimetres a radian of turn counts as.
const MM_PER_RADIAN: f64 = 200.0;
/// Steps tried from each starting point, those refused included.
const MOST_STEPS: usize = 400;
/// Starting points tried, the first where the arm stands.
const STARTS: usize = 10;
/// The damping a descent starts with, in millimetres: how much a step favours small
/// joint moves near a pose the arm can hardly reach. It falls to [`LEAST_DAMPING`] as
/// steps succeed, and a descent ends when it must rise past [`MOST_DAMPING`].
const DAMPING: f64 = 4.0;
const LEAST_DAMPING: f64 = 0.5;
const MOST_DAMPING: f64 = 1e5;
/// The most any joint moves in one step: a tenth of a radian, or 20 mm.
const MOST_PER_STEP: [f64; 2] = [0.1, 20.0];
/// How far each joint is moved to measure how the end follows it.
const NUDGE: f64 = 1e-6;

/// How close the end came, at best, to a pose it could not reach.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Missed {
    /// Millimetres from the position.
    pub mm: f64,
    /// Degrees from the turn.
    pub deg: f64,
}

/// Where a pose given in `frame` is in the world, for the arm `component`: `None` is
/// the arm's own base, the frame its end pose is read in (before its joints); a part's
/// frame is that part after its joints, as viam-server takes a pose in it. `None` when
/// the frame cannot be placed.
pub(crate) fn in_world(
    system: &FrameSystem,
    component: &str,
    frame: Option<&str>,
    pose: Placement,
    inputs: &HashMap<String, Vec<f64>>,
) -> Option<Placement> {
    let placed = place(system, &|name| {
        inputs.get(name).cloned().unwrap_or_default()
    });
    let base = match frame {
        Some(WORLD) => Placement::ORIGIN,
        Some(name) => placed.frame(name)?,
        None => {
            let arm = system.frames.iter().find(|f| f.name == component)?;
            placed.frame(&arm.parent)?.then(arm.offset)
        }
    };
    Some(base.then(pose))
}

/// Joints for the arm `component` that put `end` (the arm's own end, or a part
/// mounted on it) at `target` in the world, with every other part's joints as `inputs`
/// has them. In the arm's units, degrees or millimetres, from its root outwards, each
/// within its limits. The answer moves the arm's joints least among those found; none
/// found, how close it came.
pub(crate) fn solve(
    system: &FrameSystem,
    component: &str,
    end: &str,
    target: Placement,
    inputs: &HashMap<String, Vec<f64>>,
) -> Result<Vec<f64>, Missed> {
    let Some(model) = system
        .frames
        .iter()
        .find(|f| f.name == component)
        .and_then(|f| f.model.as_ref())
    else {
        return Err(Missed {
            mm: f64::INFINITY,
            deg: 180.0,
        });
    };
    let joints = joint_order(model);
    let revolute: Vec<bool> = joints
        .iter()
        .map(|j| j.kind != JointKind::Prismatic)
        .collect();
    // In the solver's own units: radians for a joint that turns, millimetres for one
    // that slides.
    let to_solver = |v: f64, r: bool| if r { v.to_radians() } else { v };
    let to_arm = |v: f64, r: bool| if r { v.to_degrees() } else { v };
    let limits: Vec<(f64, f64)> = joints
        .iter()
        .zip(&revolute)
        .map(|(j, &r)| {
            let wide = if r {
                (-std::f64::consts::TAU, std::f64::consts::TAU)
            } else {
                (-1e4, 1e4)
            };
            (
                j.min.map_or(wide.0, |m| to_solver(m, r)),
                j.max.map_or(wide.1, |m| to_solver(m, r)),
            )
        })
        .collect();
    let standing: Vec<f64> = inputs
        .get(component)
        .cloned()
        .unwrap_or_else(|| vec![0.0; joints.len()])
        .iter()
        .zip(&revolute)
        .map(|(&v, &r)| to_solver(v, r))
        .collect();
    if standing.len() != joints.len() {
        return Err(Missed {
            mm: f64::INFINITY,
            deg: 180.0,
        });
    }

    // Only the arm's own joints change, so where its base is, and where `end` is from
    // the arm's end, are found once; each step poses the arm's model alone.
    let placed = place(system, &|name| {
        inputs.get(name).cloned().unwrap_or_default()
    });
    let arm_frame = system.frames.iter().find(|f| f.name == component);
    let (Some(base), Some(arm_end), Some(end_now)) = (
        arm_frame.and_then(|f| placed.frame(&f.parent).map(|p| p.then(f.offset))),
        placed.frame(component),
        placed.frame(end),
    ) else {
        return Err(Missed {
            mm: f64::INFINITY,
            deg: 180.0,
        });
    };
    let tail = inverse(arm_end).then(end_now);
    let end_at = |q: &[f64]| -> Option<Placement> {
        let arm: Vec<f64> = q
            .iter()
            .zip(&revolute)
            .map(|(&v, &r)| to_arm(v, r))
            .collect();
        Some(base.then(model_end(model, &arm)).then(tail))
    };
    let error_at = |q: &[f64]| end_at(q).map(|at| error(at, target));

    let mut best: Option<(f64, Vec<f64>)> = None;
    let mut closest = Missed {
        mm: f64::INFINITY,
        deg: 180.0,
    };
    for (n, start) in starts(&standing, &limits).into_iter().enumerate() {
        let (q, e) = descend(start, &limits, &revolute, &error_at);
        let missed = missed_by(&e);
        if missed.mm < WITHIN_MM && missed.deg < WITHIN_DEG {
            let moved = travel(&standing, &q, &revolute);
            if best.as_ref().is_none_or(|(least, _)| moved < *least) {
                best = Some((moved, q));
            }
            // Reached from where it stands, it is the nearest answer there is: the
            // other starting points are for a pose it cannot reach from here.
            if n == 0 {
                break;
            }
        } else if missed.mm + missed.deg < closest.mm + closest.deg {
            closest = missed;
        }
    }
    match best {
        Some((_, q)) => Ok(q
            .iter()
            .zip(&revolute)
            .map(|(&v, &r)| to_arm(v, r))
            .collect()),
        None => Err(closest),
    }
}

/// Where to start from: where the arm stands, then points spread over each joint's
/// range by a fixed sequence, so the same request finds the same answer.
fn starts(standing: &[f64], limits: &[(f64, f64)]) -> Vec<Vec<f64>> {
    let mut out = vec![standing.to_vec()];
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    for _ in 1..STARTS {
        out.push(
            limits
                .iter()
                .zip(standing)
                .map(|(&(lo, hi), &now)| {
                    state = state
                        .wrapping_mul(6_364_136_223_846_793_005)
                        .wrapping_add(1);
                    #[expect(clippy::cast_precision_loss, reason = "53 bits of a random number")]
                    let u = (state >> 11) as f64 / (1u64 << 53) as f64;
                    // Within a turn of where it stands, for a joint that may go round twice.
                    let lo = lo.max(now - std::f64::consts::PI);
                    let hi = hi.min(now + std::f64::consts::PI);
                    lo + (hi - lo) * u
                })
                .collect(),
        );
    }
    out
}

/// Damped least squares from `q`, its damping raised when a step would take it further
/// away and lowered when one brings it closer (Levenberg–Marquardt): steps toward the
/// pose until it is reached, no step brings it closer, or [`MOST_STEPS`] are taken.
/// Gives where it ended and its error.
fn descend(
    mut q: Vec<f64>,
    limits: &[(f64, f64)],
    revolute: &[bool],
    error_at: &dyn Fn(&[f64]) -> Option<[f64; 6]>,
) -> (Vec<f64>, [f64; 6]) {
    let Some(mut e) = error_at(&q) else {
        return (q, [f64::INFINITY; 6]);
    };
    let mut damping = DAMPING;
    let mut steps = 0;
    while steps < MOST_STEPS {
        let missed = missed_by(&e);
        if missed.mm < WITHIN_MM && missed.deg < WITHIN_DEG {
            break;
        }
        // How the error moves with each joint.
        let mut jacobian = vec![[0.0; 6]; q.len()];
        for (j, column) in jacobian.iter_mut().enumerate() {
            let mut nudged = q.clone();
            nudged[j] += NUDGE;
            let Some(moved) = error_at(&nudged) else {
                return (q, e);
            };
            for k in 0..6 {
                column[k] = (moved[k] - e[k]) / NUDGE;
            }
        }
        let mut closer = false;
        // Tries steps ever more damped until one brings the end closer.
        while steps < MOST_STEPS && damping < MOST_DAMPING {
            steps += 1;
            // Δq = −Jᵀ (J Jᵀ + λ²I)⁻¹ e
            let mut a = [[0.0; 6]; 6];
            for (r, row) in a.iter_mut().enumerate() {
                for (c, cell) in row.iter_mut().enumerate() {
                    *cell = jacobian.iter().map(|col| col[r] * col[c]).sum();
                }
                row[r] += damping * damping;
            }
            let Some(y) = solve6(a, e) else {
                damping *= 4.0;
                continue;
            };
            let mut next = q.clone();
            for (j, value) in next.iter_mut().enumerate() {
                let step: f64 = -(0..6).map(|k| jacobian[j][k] * y[k]).sum::<f64>();
                let most = MOST_PER_STEP[usize::from(!revolute[j])];
                *value = (*value + step.clamp(-most, most)).clamp(limits[j].0, limits[j].1);
            }
            match error_at(&next) {
                Some(after) if norm(&after) < norm(&e) => {
                    q = next;
                    e = after;
                    damping = (damping / 2.0).max(LEAST_DAMPING);
                    closer = true;
                    break;
                }
                _ => damping *= 4.0,
            }
        }
        if !closer {
            break;
        }
    }
    (q, e)
}

/// What separates `at` from `target`: the position's difference in millimetres, then
/// the turn from one to the other as a rotation vector, weighted to millimetres.
fn error(at: Placement, target: Placement) -> [f64; 6] {
    let t = target.rotation.normalized();
    let a = at.rotation.normalized();
    // The turn that takes `at` to `target`, about the world's axes.
    let turn = t.then(Rotation {
        w: a.w,
        x: -a.x,
        y: -a.y,
        z: -a.z,
    });
    let (w, v) = if turn.w < 0.0 {
        (-turn.w, [-turn.x, -turn.y, -turn.z])
    } else {
        (turn.w, [turn.x, turn.y, turn.z])
    };
    let s = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let angle = 2.0 * s.atan2(w);
    let k = if s > 1e-12 { angle / s } else { 2.0 };
    [
        at.x - target.x,
        at.y - target.y,
        at.z - target.z,
        -v[0] * k * MM_PER_RADIAN,
        -v[1] * k * MM_PER_RADIAN,
        -v[2] * k * MM_PER_RADIAN,
    ]
}

/// The placement that undoes `p`.
fn inverse(p: Placement) -> Placement {
    let r = p.rotation.normalized();
    let back = Rotation {
        w: r.w,
        x: -r.x,
        y: -r.y,
        z: -r.z,
    };
    let [x, y, z] = back.rotate([-p.x, -p.y, -p.z]);
    Placement {
        x,
        y,
        z,
        rotation: back,
    }
}

fn missed_by(e: &[f64; 6]) -> Missed {
    let mm = (e[0] * e[0] + e[1] * e[1] + e[2] * e[2]).sqrt();
    let turn = (e[3] * e[3] + e[4] * e[4] + e[5] * e[5]).sqrt() / MM_PER_RADIAN;
    Missed {
        mm,
        deg: turn.to_degrees(),
    }
}

fn norm(e: &[f64; 6]) -> f64 {
    e.iter().map(|v| v * v).sum::<f64>().sqrt()
}

/// How far the joints move from `from` to `to`, a radian counting as a turn does.
fn travel(from: &[f64], to: &[f64], revolute: &[bool]) -> f64 {
    from.iter()
        .zip(to)
        .zip(revolute)
        .map(|((a, b), &r)| {
            let d = (a - b).abs();
            if r { d * MM_PER_RADIAN } else { d }
        })
        .sum()
}

/// Solves `a x = b` for six unknowns by elimination with partial pivoting; `None` when
/// `a` is singular.
fn solve6(mut a: [[f64; 6]; 6], mut b: [f64; 6]) -> Option<[f64; 6]> {
    for col in 0..6 {
        let pivot = (col..6).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if a[pivot][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, pivot);
        b.swap(col, pivot);
        for row in col + 1..6 {
            let f = a[row][col] / a[col][col];
            for k in col..6 {
                a[row][k] -= f * a[col][k];
            }
            b[row] -= f * b[col];
        }
    }
    let mut x = [0.0; 6];
    for row in (0..6).rev() {
        let rest: f64 = (row + 1..6).map(|k| a[row][k] * x[k]).sum();
        x[row] = (b[row] - rest) / a[row][row];
    }
    Some(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The scene machine: a UR5e on a table with a gripper, as the data link sends it.
    fn scene() -> FrameSystem {
        serde_json::from_str(include_str!(
            "../../../apps/desktop/src/lib/scene/fixtures/scene-machine.frames.json"
        ))
        .expect("the fixture is a frame system")
    }

    fn standing(arm: &[f64]) -> HashMap<String, Vec<f64>> {
        HashMap::from([("arm1".to_owned(), arm.to_vec())])
    }

    fn end_with(system: &FrameSystem, end: &str, arm: &[f64]) -> Placement {
        let inputs = standing(arm);
        place(system, &|name| {
            inputs.get(name).cloned().unwrap_or_default()
        })
        .frame(end)
        .expect("placed")
    }

    fn assert_reaches(system: &FrameSystem, end: &str, joints: &[f64], target: Placement) {
        let missed = missed_by(&error(end_with(system, end, joints), target));
        assert!(
            missed.mm < WITHIN_MM && missed.deg < WITHIN_DEG,
            "the end is {missed:?} from the target"
        );
    }

    const NOW: [f64; 6] = [0.0, -90.0, 90.0, -90.0, -90.0, 0.0];

    #[test]
    fn solve_should_put_the_end_where_known_joints_put_it() {
        let system = scene();
        let target = end_with(&system, "arm1", &[25.0, -80.0, 70.0, -100.0, -95.0, 30.0]);
        let joints = solve(&system, "arm1", "arm1", target, &standing(&NOW)).expect("reached");
        assert_reaches(&system, "arm1", &joints, target);
    }

    #[test]
    fn solve_should_put_a_part_mounted_on_the_arm_at_the_target() {
        let system = scene();
        let target = end_with(
            &system,
            "gripper1",
            &[-20.0, -100.0, 95.0, -80.0, -85.0, 10.0],
        );
        let joints = solve(&system, "arm1", "gripper1", target, &standing(&NOW)).expect("reached");
        assert_reaches(&system, "gripper1", &joints, target);
    }

    #[test]
    fn solve_should_stay_where_it_is_for_where_its_end_already_is() {
        let system = scene();
        let target = end_with(&system, "arm1", &NOW);
        let joints = solve(&system, "arm1", "arm1", target, &standing(&NOW)).expect("reached");
        for (a, b) in joints.iter().zip(NOW) {
            assert!((a - b).abs() < 1e-6, "{joints:?}");
        }
    }

    #[test]
    fn solve_should_keep_every_joint_within_its_limits() {
        let system = scene();
        let target = end_with(&system, "arm1", &[150.0, -60.0, 170.0, -10.0, 80.0, 300.0]);
        let joints = solve(&system, "arm1", "arm1", target, &standing(&NOW)).expect("reached");
        let model = system
            .frames
            .iter()
            .find(|f| f.name == "arm1")
            .and_then(|f| f.model.as_ref());
        for (value, joint) in joints.iter().zip(joint_order(model.expect("a model"))) {
            assert!(
                joint.min.is_none_or(|min| *value >= min - 1e-9),
                "{} at {value}",
                joint.id
            );
            assert!(
                joint.max.is_none_or(|max| *value <= max + 1e-9),
                "{} at {value}",
                joint.id
            );
        }
    }

    #[test]
    fn solve_should_say_how_close_it_came_to_a_pose_out_of_reach() {
        let system = scene();
        let far = Placement {
            x: 5000.0,
            ..end_with(&system, "arm1", &NOW)
        };
        let missed = solve(&system, "arm1", "arm1", far, &standing(&NOW)).expect_err("too far");
        assert!(missed.mm > 3000.0 && missed.mm.is_finite(), "{missed:?}");
    }

    #[test]
    fn in_world_should_read_a_pose_without_a_frame_from_the_arms_base() {
        let system = scene();
        let inputs = standing(&NOW);
        let arm = system
            .frames
            .iter()
            .find(|f| f.name == "arm1")
            .expect("arm1");
        let placed = place(&system, &|name| {
            inputs.get(name).cloned().unwrap_or_default()
        });
        let base = placed.frame(&arm.parent).expect("table").then(arm.offset);
        let pose = Placement {
            x: 100.0,
            ..Placement::ORIGIN
        };
        assert_eq!(
            in_world(&system, "arm1", None, pose, &inputs),
            Some(base.then(pose))
        );
        assert_eq!(
            in_world(&system, "arm1", Some(WORLD), pose, &inputs),
            Some(pose)
        );
    }

    #[test]
    fn error_should_count_a_turn_as_millimetres() {
        let at = Placement::ORIGIN;
        let target = Placement {
            rotation: Rotation::from_axis_angle(0.0, 0.0, 1.0, 1.0),
            ..Placement::ORIGIN
        };
        let missed = missed_by(&error(at, target));
        assert!((missed.deg - 1.0).abs() < 1e-9, "{missed:?}");
        assert!(missed.mm.abs() < 1e-12);
    }
}
