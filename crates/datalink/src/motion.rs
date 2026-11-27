//! Planning an arm's move, showing the plan, and running exactly that plan (see
//! `disrupt_machine::Plan`).
//!
//! | Client sends | Server replies |
//! |---|---|
//! | `{"type":"plan","id":1,"component":"arm1","goal":{"frame":"world","pose":{"x","y","z","o_x","o_y","o_z","theta"}}}` | text: `{"type":"plan","id":1,"plan":{…}}`, once the machine's motion service has planned. Nothing moves. `frame` null is the arm's own base, where its end pose is read; `part`, if given, names a part mounted on the arm, such as its gripper, to put at the pose instead of the arm's end |
//! | `{"type":"planned","id":2,"plan":3}` | text: a `plan` reply with plan 3, as it was kept |
//! | `{"type":"run_plan","id":3,"plan":3}` | text: `{"type":"plan_ran","id":3}`, once the arm has gone through every step of plan 3, no faster than the machine's speed limit; `speed_deg_s`, if given, runs it slower, never faster |
//! | `{"type":"move_limit","id":5}` | text: `{"type":"move_limit","id":5,"speed_deg_s":10,"accel_deg_s2":20}`, the speed limit runs go at on the machine connected: degrees a second, and degrees a second squared, for every joint |
//! | `{"type":"set_move_limit","id":6,"speed_deg_s":20}` | text: a `move_limit` reply with the limit set, from 0.1 to 180 °/s; the acceleration is twice the speed, a second. Kept for that machine while the app runs |
//! | `{"type":"recorded_plans","id":4}` | text: `{"type":"recorded_plans","id":4,"plans":[{"plan":{…},"recorded_ns","runs":[{"t_ns","plan","by","state","reason"}]}]}`, the plans a recording played back holds, oldest first; none live |
//!
//! A plan is `{"plan","component","goal","steps","units","travel","path_mm","touching",
//! "unchecked","planned_ms","t_ns"}`: its number; the arm; where its end was
//! asked to go; the arm's joints at each step in its own units, the first where it
//! stood; each joint's unit, `deg` or `mm`; how far each joint goes; how far the end
//! goes in millimetres; what the arm already touches where it starts, each
//! `{"obstacle","parts"}`, which the planner does not keep it away from; shapes that
//! could not be checked; how long planning took; when it was made; and who asked for
//! it, `operator` or the name an agent gave itself. A plan avoids every part with a
//! shape and every obstacle the machine's world state stores hold; when a store cannot
//! say what it holds, nothing is planned and the error names it.
//!
//! A recorded plan is as it was shown, `recorded_ns` when the recording has it from
//! (when it was made, or when it was first run if it was made before the recording
//! started), and each thing that happened to a run of it, with who ran it: `started`,
//! `ran`, `refused` by the check before running, `stopped` or `failed`, the last two
//! with viam-server's or the check's reason. Played back, `planned` gives a plan the
//! recording holds; nothing recorded can be run.
//!
//! `run_plan` is refused, moving nothing, when an arm in the plan has moved since it was
//! made, saying which joint and by how much, and when the plan is not kept for the
//! machine connected now. It is placed among stops like `control`: a stop ends it, and
//! its reply is then an error, `MoveThroughJointPositions was stopped`. `plan` and
//! `run_plan` are answered out of order, as they wait on the machine.
//!
//! Every run hands the arm the speed limit as the ceilings of `MoveOptions`. A driver
//! may ignore them: viam-server's own fake and simulated arms do (`docs/learnings.md`).

use std::sync::Arc;

use disrupt_machine::{Connector, Goal, MachineError, MoveLimit, Plan};
use disrupt_recorder::RecordedPlan;
use serde_json::json;

use crate::protocol::{Reply, View};

fn plan_reply(id: u32, plan: Result<Arc<Plan>, MachineError>) -> Reply {
    Reply::Text(match plan {
        Ok(plan) => json!({ "type": "plan", "id": id, "plan": *plan }).to_string(),
        Err(error) => {
            json!({ "type": "error", "id": id, "message": error.to_string() }).to_string()
        }
    })
}

/// The answer to a `plan` request on a connection showing `view`.
pub(crate) async fn plan(
    id: u32,
    view: &View,
    connector: &Connector,
    component: &str,
    goal: &Goal,
) -> Reply {
    match view {
        View::Live(_) => plan_reply(id, connector.plan(component, goal).await),
        View::Recording(_) => Reply::Text(
            json!({
                "type": "error",
                "id": id,
                "message": "this connection plays back a recording, whose machine cannot be planned for",
            })
            .to_string(),
        ),
    }
}

/// The answer to a `planned` request on a connection showing `view`: a plan kept for
/// the machine live, or one the recording holds.
pub(crate) fn planned(id: u32, view: &View, connector: &Connector, plan: u64) -> Reply {
    let found = match view {
        View::Live(_) => connector.planned(plan),
        View::Recording(replay) => replay
            .plans()
            .iter()
            .find(|p| p.plan.plan == plan)
            .map(|p| Arc::new(p.plan.clone())),
    };
    plan_reply(id, found.ok_or(MachineError::NoSuchPlan { plan }))
}

/// The answer to a `recorded_plans` request on a connection showing `view`.
pub(crate) fn recorded(id: u32, view: &View) -> Reply {
    let plans: &[RecordedPlan] = match view {
        View::Live(_) => &[],
        View::Recording(replay) => replay.plans(),
    };
    Reply::Text(json!({ "type": "recorded_plans", "id": id, "plans": plans }).to_string())
}

/// The answer to a `move_limit` or `set_move_limit` request.
pub(crate) fn limit_reply(id: u32, limit: Result<MoveLimit, MachineError>) -> Reply {
    Reply::Text(match limit {
        Ok(limit) => json!({
            "type": "move_limit",
            "id": id,
            "speed_deg_s": limit.speed_deg_s,
            "accel_deg_s2": limit.accel_deg_s2,
        })
        .to_string(),
        Err(error) => {
            json!({ "type": "error", "id": id, "message": error.to_string() }).to_string()
        }
    })
}

/// The answer to a `run_plan` request, once the plan has run or failed.
pub(crate) fn ran(id: u32, outcome: Result<(), MachineError>) -> Reply {
    Reply::Text(match outcome {
        Ok(()) => json!({ "type": "plan_ran", "id": id }).to_string(),
        Err(error) => {
            json!({ "type": "error", "id": id, "message": error.to_string() }).to_string()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(reply: &Reply) -> serde_json::Value {
        match reply {
            Reply::Text(text) => serde_json::from_str(text).unwrap(),
            Reply::Binary(_) => panic!("a text reply was expected"),
        }
    }

    #[test]
    fn limit_reply_should_give_the_speed_and_acceleration() {
        let limit = MoveLimit::new(15.0).unwrap();

        assert_eq!(
            said(&limit_reply(5, Ok(limit))),
            json!({ "type": "move_limit", "id": 5, "speed_deg_s": 15.0, "accel_deg_s2": 30.0 })
        );
    }

    #[test]
    fn limit_reply_should_say_why_a_limit_was_not_set() {
        let reply = limit_reply(6, MoveLimit::new(500.0));

        assert_eq!(said(&reply)["type"], "error");
        assert_eq!(
            said(&reply)["message"],
            "a speed limit must be from 0.1 to 180 °/s, not 500"
        );
    }

    #[test]
    fn ran_should_say_the_plan_ran() {
        assert_eq!(
            said(&ran(4, Ok(()))),
            json!({ "type": "plan_ran", "id": 4 })
        );
    }

    #[test]
    fn ran_should_say_how_far_an_arm_moved_since_planning() {
        let reply = ran(
            4,
            Err(MachineError::MovedSincePlanned {
                component: "arm1".to_owned(),
                joint: 2,
                off: "5.00".to_owned(),
                unit: "deg".to_owned(),
            }),
        );

        assert_eq!(
            said(&reply)["message"],
            "arm1 has moved since the plan was made: its joint 2 is 5.00 deg from where the plan starts"
        );
    }

    #[test]
    fn planned_should_say_a_plan_is_not_kept() {
        let connector = Connector::new(
            Arc::new(disrupt_engine::Engine::new(1)),
            std::time::Duration::from_secs(1),
        );

        let reply = planned(
            9,
            &View::Live(crate::protocol::Live::new(&connector)),
            &connector,
            3,
        );

        assert_eq!(said(&reply)["type"], "error");
        assert_eq!(
            said(&reply)["message"],
            "no plan 3 is kept for this machine; plan the move again"
        );
    }
}
