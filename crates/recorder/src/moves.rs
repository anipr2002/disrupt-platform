//! Planned moves in a recording: each plan as it was shown, who asked for it, and what
//! became of each run of it, so a recording played back shows what was about to move
//! the arm.
//!
//! | Topic | Schema | One message is |
//! |---|---|---|
//! | `/motion/plans` | `disrupt.Plan` | a plan, as the data link sends it (`disrupt_machine::Plan`), at the time it was made; or, for a plan made before the recording started, at the time it was first run |
//! | `/motion/runs` | `disrupt.PlanRun` | a run of a plan started, run to its end, refused by the check before running, stopped or failed (`disrupt_machine::PlanRun`) |
//!
//! Recordings made before plans were kept have neither topic, and play back with none.

use std::collections::{BTreeMap, HashSet};

use disrupt_machine::{Plan, PlanHappened, PlanRun};
use serde::{Deserialize, Serialize};

use crate::format::Kind;
use crate::writer::FileWriter;
use crate::{Machine, RecordError};

/// The topic plans are written under.
pub(crate) const PLANS: &str = "/motion/plans";
/// The topic runs of plans are written under.
pub(crate) const RUNS: &str = "/motion/runs";

pub(crate) const PLAN: Kind = Kind {
    name: "disrupt.Plan",
    schema: r#"{"type":"object","properties":{"plan":{"type":"integer","description":"Its number while the app ran"},"component":{"type":"string","description":"The arm it moves"},"goal":{"type":"object","description":"Where the arm's end was asked to go: a pose in millimetres and an orientation vector with theta in degrees, in a frame, or in the arm's own base when frame is null"},"steps":{"type":"array","items":{"type":"array","items":{"type":"number"}},"description":"The arm's joints at each step, in its own units, the first where it stood"},"units":{"type":"array","items":{"type":"string"}},"travel":{"type":"array","items":{"type":"number"}},"path_mm":{"type":"number"},"touching":{"type":"array","description":"What the arm already touched where it started, which the planner did not keep it away from"},"unchecked":{"type":"array","items":{"type":"string"}},"unplanned":{"type":"array","items":{"type":"string"}},"planned_ms":{"type":"number"},"t_ns":{"type":"string","description":"When it was made, nanoseconds since 1970"},"by":{"type":"string","description":"Who asked for it: operator, or the agent's name"}},"required":["plan","component","steps"]}"#,
};

pub(crate) const PLAN_RUN: Kind = Kind {
    name: "disrupt.PlanRun",
    schema: r#"{"type":"object","properties":{"plan":{"type":"integer"},"by":{"type":"string","description":"Who ran it: operator, or the agent's name"},"state":{"type":"string","enum":["started","ran","refused","stopped","failed"],"description":"started: the arm was handed the steps; ran: it went through them all; refused: the check before running found an arm away from where the plan starts; stopped: a stop ended it; failed: it failed for another reason"},"reason":{"type":["string","null"]}},"required":["plan","by","state"]}"#,
};

/// What one file being written has of the plans.
pub(crate) struct MovesSoFar {
    /// Events up to this number are in the file, or happened before it started.
    after: u64,
    /// The plans in the file, by number.
    written: HashSet<u64>,
}

impl MovesSoFar {
    /// A file starting now: what happened before is left out.
    pub(crate) fn from_now(machine: &dyn Machine) -> Self {
        Self {
            after: machine.plan_events(0).last().map_or(0, |e| e.seq),
            written: HashSet::new(),
        }
    }

    /// A new file carrying on where this one stops: it has written no plan yet.
    pub(crate) fn carried_on(&self) -> Self {
        Self {
            after: self.after,
            written: HashSet::new(),
        }
    }

    /// Writes what happened to plans since the last time. A run of a plan made before
    /// the file started brings the plan with it, at the run's time, so the file holds
    /// every plan it says ran.
    pub(crate) fn catch_up(
        &mut self,
        writer: &mut FileWriter,
        machine: &dyn Machine,
    ) -> Result<(), RecordError> {
        for event in machine.plan_events(self.after) {
            self.after = event.seq;
            match event.what {
                PlanHappened::Made(plan) => {
                    if self.written.insert(plan.plan) {
                        writer.write(PLANS, PLAN, BTreeMap::new, event.t_ns, plan.as_ref())?;
                    }
                }
                PlanHappened::Run(run) => {
                    if !self.written.contains(&run.plan)
                        && let Some(plan) = machine.planned(run.plan)
                    {
                        self.written.insert(run.plan);
                        writer.write(PLANS, PLAN, BTreeMap::new, event.t_ns, plan.as_ref())?;
                    }
                    writer.write(RUNS, PLAN_RUN, BTreeMap::new, event.t_ns, &run)?;
                }
            }
        }
        Ok(())
    }
}

/// A plan read back from a recording, with what became of it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecordedPlan {
    /// The plan as it was shown. Only to be looked at: it cannot be run.
    pub plan: Plan,
    /// When the recording has it from: when it was made, or, for one made before the
    /// recording started, when it was first run.
    #[serde(serialize_with = "as_text")]
    pub recorded_ns: i64,
    /// What happened to its runs, oldest first.
    pub runs: Vec<RecordedRun>,
}

/// One thing that happened to a run of a recorded plan.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecordedRun {
    /// When it happened, nanoseconds since 1970.
    #[serde(serialize_with = "as_text")]
    pub t_ns: i64,
    /// What happened, and who ran it.
    #[serde(flatten)]
    pub run: PlanRun,
}

/// Times travel as text, as JSON numbers cannot hold them exactly.
fn as_text<S: serde::Serializer>(n: &i64, to: S) -> Result<S::Ok, S::Error> {
    to.serialize_str(&n.to_string())
}

/// The plans of a recording, gathered as its messages are read.
#[derive(Default)]
pub(crate) struct Moves {
    plans: Vec<RecordedPlan>,
    /// Runs read before their plan, which the file's order allows.
    loose: Vec<RecordedRun>,
}

/// A plan as recorded: the plan itself. Read with the fields running needs left out.
#[derive(Deserialize)]
#[serde(transparent)]
struct PlanMessage(Plan);

impl Moves {
    /// Takes a message of `topic` written at `t_ns`, if it is one of this module's.
    /// Returns `None` for another topic, and `Some(false)` for one that could not be
    /// read.
    pub(crate) fn take(&mut self, topic: &str, t_ns: i64, data: &[u8]) -> Option<bool> {
        match topic {
            PLANS => Some(
                serde_json::from_slice::<PlanMessage>(data)
                    .map(|PlanMessage(plan)| {
                        // Written again at a later run only if not kept already.
                        if !self.plans.iter().any(|p| p.plan.plan == plan.plan) {
                            self.plans.push(RecordedPlan {
                                plan,
                                recorded_ns: t_ns,
                                runs: Vec::new(),
                            });
                        }
                    })
                    .is_ok(),
            ),
            RUNS => Some(
                serde_json::from_slice::<PlanRun>(data)
                    .map(|run| self.loose.push(RecordedRun { t_ns, run }))
                    .is_ok(),
            ),
            _ => None,
        }
    }

    /// Every plan, in the order recorded, each with its runs.
    pub(crate) fn finish(mut self) -> Vec<RecordedPlan> {
        self.plans.sort_by_key(|p| p.recorded_ns);
        self.loose.sort_by_key(|r| r.t_ns);
        for run in self.loose {
            if let Some(plan) = self.plans.iter_mut().find(|p| p.plan.plan == run.run.plan) {
                plan.runs.push(run);
            }
        }
        self.plans
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use disrupt_machine::RunState;

    fn plan_json(plan: u64, t_ns: &str) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
            "plan": plan, "component": "arm1",
            "goal": { "frame": "world", "pose": { "x": 1.0, "y": 2.0, "z": 3.0,
                "o_x": 0.0, "o_y": 0.0, "o_z": 1.0, "theta": 0.0 } },
            "steps": [[0.0, 1.0], [2.0, 3.0]], "units": ["deg", "deg"], "travel": [2.0, 2.0],
            "path_mm": 10.0, "touching": [], "unchecked": [], "unplanned": [],
            "planned_ms": 12.0, "t_ns": t_ns, "by": "Codex",
        }))
        .unwrap()
    }

    fn run_json(plan: u64, state: &str) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
            "plan": plan, "by": "operator", "state": state, "reason": null,
        }))
        .unwrap()
    }

    #[test]
    fn finish_should_give_each_plan_its_runs_in_order_even_when_read_first() {
        let mut moves = Moves::default();
        moves.take(RUNS, 30, &run_json(4, "ran"));
        moves.take(PLANS, 10, &plan_json(4, "10"));
        moves.take(RUNS, 20, &run_json(4, "started"));

        let plans = moves.finish();

        let states: Vec<(i64, RunState)> = plans[0]
            .runs
            .iter()
            .map(|r| (r.t_ns, r.run.state))
            .collect();
        assert_eq!(
            (plans[0].plan.by.as_str(), states),
            ("Codex", vec![(20, RunState::Started), (30, RunState::Ran)])
        );
    }

    #[test]
    fn take_should_keep_a_plan_written_twice_once_from_its_first_time() {
        let mut moves = Moves::default();
        moves.take(PLANS, 10, &plan_json(4, "5"));
        moves.take(PLANS, 50, &plan_json(4, "5"));

        let plans = moves.finish();

        assert_eq!(
            plans.iter().map(|p| p.recorded_ns).collect::<Vec<_>>(),
            [10]
        );
    }

    #[test]
    fn take_should_leave_other_topics_alone_and_say_what_it_could_not_read() {
        let mut moves = Moves::default();

        assert_eq!(
            (
                moves.take("/machine/log", 1, b"{}"),
                moves.take(PLANS, 1, b"{}")
            ),
            (None, Some(false))
        );
    }

    #[test]
    fn a_recorded_plan_should_send_its_times_as_text() {
        let mut moves = Moves::default();
        moves.take(PLANS, 1_763_000_000_123_456_789, &plan_json(4, "1"));
        moves.take(RUNS, 1_763_000_000_223_456_789, &run_json(4, "stopped"));

        let json = serde_json::to_value(&moves.finish()[0]).unwrap();

        assert_eq!(json["recorded_ns"], "1763000000123456789");
        assert_eq!(
            json["runs"][0],
            serde_json::json!({ "t_ns": "1763000000223456789", "plan": 4, "by": "operator",
                "state": "stopped", "reason": null })
        );
    }
}
