//! What became of each plan, as it happened: made, and then run, refused by the check
//! before running, stopped or failed, with who asked and when.
//!
//! The connector writes it down as it plans and runs ([`Connector::plan_by`],
//! [`Connector::run_plan_by`]), and the recorder reads it back
//! ([`Connector::plan_events`]), so a recording played back shows the plan that was
//! about to move the arm, and what came of it. Nothing here moves anything.
//!
//! [`Connector::plan_by`]: crate::Connector::plan_by
//! [`Connector::run_plan_by`]: crate::Connector::run_plan_by
//! [`Connector::plan_events`]: crate::Connector::plan_events

use std::collections::VecDeque;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::MachineError;
use crate::motion::Plan;

/// Who asked for a plan or a run when it was the person at the app rather than an
/// agent, which is named by the name it gave itself.
pub const OPERATOR: &str = "operator";

/// How many events are kept, the newest. A recorder reads them four times a second, so
/// it falls behind only if more than this many happen in a quarter of a second.
pub const MOST_PLAN_EVENTS: usize = 1024;

/// How a run of a plan went, so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    /// The arm was handed the plan's steps.
    Started,
    /// The arm went through every step.
    Ran,
    /// Not run: the check before running found an arm away from where the plan starts.
    Refused,
    /// A stop ended it.
    Stopped,
    /// It failed for another reason, which is given.
    Failed,
}

/// One thing that happened to a run of a plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanRun {
    /// The plan, by number.
    pub plan: u64,
    /// Who ran it: [`OPERATOR`], or the agent's name.
    pub by: String,
    /// What happened.
    pub state: RunState,
    /// Why, when it was refused or failed, as the error says it.
    pub reason: Option<String>,
}

impl PlanRun {
    /// How a run of `plan` by `by` ended, from what running it returned.
    pub(crate) fn ended(plan: u64, by: &str, outcome: &Result<(), MachineError>) -> Self {
        let (state, reason) = match outcome {
            Ok(()) => (RunState::Ran, None),
            Err(error @ MachineError::Stopped { .. }) => {
                (RunState::Stopped, Some(error.to_string()))
            }
            Err(error @ MachineError::MovedSincePlanned { .. }) => {
                (RunState::Refused, Some(error.to_string()))
            }
            Err(error) => (RunState::Failed, Some(error.to_string())),
        };
        Self {
            plan,
            by: by.to_owned(),
            state,
            reason,
        }
    }
}

/// What happened.
#[derive(Debug, Clone, PartialEq)]
pub enum PlanHappened {
    /// A plan was made and kept, to be shown.
    Made(Arc<Plan>),
    /// Something happened to a run of one.
    Run(PlanRun),
}

/// One event, numbered.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanEvent {
    /// Goes up by one with every event, for as long as the app runs.
    pub seq: u64,
    /// When it happened, nanoseconds since 1970.
    pub t_ns: i64,
    /// What happened.
    pub what: PlanHappened,
}

/// The newest events, each with the connection it happened on.
#[derive(Default)]
pub(crate) struct PlanLog {
    next: u64,
    kept: VecDeque<(u64, PlanEvent)>,
}

impl PlanLog {
    /// Writes down that `what` happened at `t_ns` on connection `generation`.
    pub(crate) fn add(&mut self, generation: u64, t_ns: i64, what: PlanHappened) {
        self.next += 1;
        if self.kept.len() == MOST_PLAN_EVENTS {
            self.kept.pop_front();
        }
        self.kept.push_back((
            generation,
            PlanEvent {
                seq: self.next,
                t_ns,
                what,
            },
        ));
    }

    /// The events on connection `generation` numbered after `after`, oldest first.
    pub(crate) fn after(&self, generation: u64, after: u64) -> Vec<PlanEvent> {
        self.kept
            .iter()
            .filter(|(g, e)| *g == generation && e.seq > after)
            .map(|(_, e)| e.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ran(plan: u64) -> PlanHappened {
        PlanHappened::Run(PlanRun {
            plan,
            by: OPERATOR.to_owned(),
            state: RunState::Ran,
            reason: None,
        })
    }

    #[test]
    fn after_should_give_only_the_events_numbered_later_on_that_connection() {
        let mut log = PlanLog::default();
        log.add(1, 10, ran(1));
        log.add(2, 20, ran(2));
        log.add(2, 30, ran(3));

        let seqs: Vec<(u64, i64)> = log.after(2, 2).iter().map(|e| (e.seq, e.t_ns)).collect();

        assert_eq!(seqs, [(3, 30)]);
    }

    #[test]
    fn add_should_forget_the_oldest_beyond_the_most_kept() {
        let mut log = PlanLog::default();
        for i in 0..=MOST_PLAN_EVENTS {
            log.add(1, i64::try_from(i).unwrap(), ran(1));
        }

        let kept = log.after(1, 0);

        assert_eq!(
            (kept.len(), kept[0].seq, kept[MOST_PLAN_EVENTS - 1].seq),
            (
                MOST_PLAN_EVENTS,
                2,
                u64::try_from(MOST_PLAN_EVENTS).unwrap() + 1
            )
        );
    }

    #[test]
    fn ended_should_tell_a_stop_from_a_refusal_and_a_failure() {
        let stopped = PlanRun::ended(
            4,
            "Claude Code",
            &Err(MachineError::Stopped {
                method: "MoveThroughJointPositions".to_owned(),
            }),
        );
        let refused = PlanRun::ended(
            4,
            OPERATOR,
            &Err(MachineError::MovedSincePlanned {
                component: "arm1".to_owned(),
                joint: 0,
                off: "3.00".to_owned(),
                unit: "deg".to_owned(),
            }),
        );
        let failed = PlanRun::ended(4, OPERATOR, &Err(MachineError::NotConnected));

        assert_eq!(
            (
                stopped.state,
                refused.state,
                failed.state,
                stopped.by.as_str()
            ),
            (
                RunState::Stopped,
                RunState::Refused,
                RunState::Failed,
                "Claude Code"
            )
        );
        assert_eq!(
            refused.reason.as_deref(),
            Some(
                "arm1 has moved since the plan was made: its joint 0 is 3.00 deg from where the plan starts"
            )
        );
    }

    #[test]
    fn ended_should_say_a_run_that_went_through_ran() {
        let ran = PlanRun::ended(4, OPERATOR, &Ok(()));

        assert_eq!((ran.state, ran.reason), (RunState::Ran, None));
    }
}
