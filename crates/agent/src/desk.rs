//! The operator's side of agent access: what agents may do without asking, the
//! questions waiting for an answer, and the record of every call.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tokio::sync::oneshot;

/// How long a question waits for the operator before it counts as refused.
pub const ASK_PATIENCE: Duration = Duration::from_secs(120);
/// How many calls are remembered. The oldest are forgotten first.
pub const JOURNAL_CAPACITY: usize = 10_000;

/// Kinds of call, grouped by what they risk. Stopping is in none of them: it is always
/// allowed and never asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    /// Looking at the machine and its data, and marking stretches of it as episodes.
    /// Nothing that reaches the machine.
    Read,
    /// Telling a component to move.
    Move,
}

/// What happens when an agent makes a call of some group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    /// It goes ahead.
    Allow,
    /// The operator is asked each time, and it goes ahead only if they allow it.
    Ask,
    /// It is refused.
    Refuse,
}

/// The rule for each group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Policy {
    /// Looking at the machine and its data.
    pub read: Rule,
    /// Telling a component to move.
    #[serde(rename = "move")]
    pub moves: Rule,
}

impl Default for Policy {
    /// Reading goes ahead; every move is asked about.
    fn default() -> Self {
        Self {
            read: Rule::Allow,
            moves: Rule::Ask,
        }
    }
}

impl Policy {
    /// The rule for `group`.
    pub fn rule(&self, group: Group) -> Rule {
        match group {
            Group::Read => self.read,
            Group::Move => self.moves,
        }
    }
}

/// Where a call stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallState {
    /// Waiting for the operator to allow or refuse it.
    Asking,
    /// Allowed and under way.
    Running,
    /// Finished.
    Done,
    /// Went ahead and failed.
    Failed,
    /// Not allowed to go ahead.
    Refused,
}

/// Who let a call go ahead, or stopped it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decider {
    /// The rule for its group, without asking anyone.
    Rule,
    /// The operator, when asked.
    Operator,
    /// Nobody answered in time.
    Timeout,
    /// The operator pressed Stop while it was waiting.
    Stop,
    /// The agent gave up waiting.
    Agent,
}

/// One call an agent made, as the operator sees it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Call {
    /// Unique for as long as the app runs, in the order calls arrived.
    pub id: u64,
    /// The agent that made it, by the name it gave.
    pub agent: String,
    /// The tool called.
    pub tool: String,
    /// What it does, in words, such as "Turn motor1 2 revolutions at 60 rpm".
    pub words: String,
    /// The arguments as the agent sent them.
    pub arguments: serde_json::Value,
    /// Its group, or `None` for a stop.
    pub group: Option<Group>,
    /// When it arrived, nanoseconds since the Unix epoch.
    pub t_start_ns: i64,
    /// When it ended, or `None` while it is still asking or running.
    pub t_end_ns: Option<i64>,
    /// Where it stands.
    pub state: CallState,
    /// Who decided whether it went ahead.
    pub decided_by: Decider,
    /// What came of it: a short result, or why it failed or was refused.
    pub outcome: String,
}

/// Why a call may not go ahead.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    /// The rule for its group refuses it.
    #[error("the operator does not allow agents to {0}")]
    ByRule(&'static str),
    /// The operator refused it when asked.
    #[error("the operator refused")]
    ByOperator,
    /// Nobody answered in time.
    #[error("the operator did not answer within {0} seconds")]
    Timeout(u64),
    /// The operator pressed Stop while it was waiting.
    #[error("the operator pressed Stop")]
    Stopped,
}

struct Inner {
    policy: Policy,
    calls: VecDeque<Call>,
    next_id: u64,
    /// Answers awaited from the operator, by call.
    waiting: HashMap<u64, oneshot::Sender<bool>>,
}

/// What agents may do, what they are waiting to be allowed, and what they did.
/// Shared by the tool server, which agents talk to, and the data link, which the
/// operator's window talks to.
pub struct Desk {
    inner: Mutex<Inner>,
    patience: Duration,
    /// How many agents are connected now.
    connected: AtomicUsize,
}

impl Default for Desk {
    fn default() -> Self {
        Self::new(ASK_PATIENCE)
    }
}

/// Nanoseconds since the Unix epoch, on this computer's clock, which is the clock the
/// machine's samples are timed by.
pub(crate) fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX))
}

impl Desk {
    /// A desk with the default policy, whose questions wait `patience` for an answer.
    pub fn new(patience: Duration) -> Self {
        Self {
            inner: Mutex::new(Inner {
                policy: Policy::default(),
                calls: VecDeque::new(),
                next_id: 1,
                waiting: HashMap::new(),
            }),
            patience,
            connected: AtomicUsize::new(0),
        }
    }

    /// Counts an agent as connected until the returned guard is dropped.
    pub fn arrive(&self) -> Present<'_> {
        self.connected.fetch_add(1, Ordering::Relaxed);
        Present { desk: self }
    }

    /// How many agents are connected now.
    pub fn connected(&self) -> usize {
        self.connected.load(Ordering::Relaxed)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The rules in force.
    pub fn policy(&self) -> Policy {
        self.lock().policy
    }

    /// Sets the rule for `group`. Calls already waiting for an answer keep waiting.
    pub fn set_rule(&self, group: Group, rule: Rule) {
        let mut inner = self.lock();
        match group {
            Group::Read => inner.policy.read = rule,
            Group::Move => inner.policy.moves = rule,
        }
    }

    /// Records that `agent` called `tool`, and returns the call's id.
    pub fn begin(
        &self,
        agent: &str,
        tool: &str,
        words: String,
        arguments: serde_json::Value,
        group: Option<Group>,
    ) -> u64 {
        let mut inner = self.lock();
        let id = inner.next_id;
        inner.next_id += 1;
        if inner.calls.len() == JOURNAL_CAPACITY {
            inner.calls.pop_front();
        }
        inner.calls.push_back(Call {
            id,
            agent: agent.to_owned(),
            tool: tool.to_owned(),
            words,
            arguments,
            group,
            t_start_ns: now_ns(),
            t_end_ns: None,
            state: CallState::Running,
            decided_by: Decider::Rule,
            outcome: String::new(),
        });
        id
    }

    fn update(inner: &mut Inner, id: u64, change: impl FnOnce(&mut Call)) {
        // Calls arrive in id order, so the newest are at the back.
        if let Some(call) = inner.calls.iter_mut().rev().find(|c| c.id == id) {
            change(call);
        }
    }

    fn end(
        inner: &mut Inner,
        id: u64,
        state: CallState,
        decider: Option<Decider>,
        outcome: String,
    ) {
        let t = now_ns();
        Self::update(inner, id, |call| {
            call.state = state;
            call.t_end_ns = Some(t);
            if let Some(decider) = decider {
                call.decided_by = decider;
            }
            call.outcome = outcome;
        });
    }

    /// Whether call `id`, of `group`, may go ahead. Asks the operator when the rule
    /// says so, and waits for the answer. A refusal ends the call.
    ///
    /// If the future is dropped while it waits, the agent gave up: the question is
    /// withdrawn and the call ends.
    pub async fn permit(&self, id: u64, group: Group) -> Result<(), Refusal> {
        let answer = {
            let mut inner = self.lock();
            match inner.policy.rule(group) {
                Rule::Allow => return Ok(()),
                Rule::Refuse => {
                    let refusal = Refusal::ByRule(match group {
                        Group::Read => "read the machine",
                        Group::Move => "move components",
                    });
                    Self::end(
                        &mut inner,
                        id,
                        CallState::Refused,
                        Some(Decider::Rule),
                        refusal.to_string(),
                    );
                    return Err(refusal);
                }
                Rule::Ask => {
                    let (tell, answer) = oneshot::channel();
                    inner.waiting.insert(id, tell);
                    Self::update(&mut inner, id, |call| call.state = CallState::Asking);
                    answer
                }
            }
        };
        let mut withdraw = Withdraw {
            desk: self,
            id,
            armed: true,
        };
        let outcome = tokio::time::timeout(self.patience, answer).await;
        withdraw.armed = false;

        let mut inner = self.lock();
        inner.waiting.remove(&id);
        let refusal = match outcome {
            Ok(Ok(true)) => {
                Self::update(&mut inner, id, |call| {
                    call.state = CallState::Running;
                    call.decided_by = Decider::Operator;
                });
                return Ok(());
            }
            Ok(Ok(false)) => (Refusal::ByOperator, Decider::Operator),
            // The sender is only dropped by `refuse_all`, which is Stop.
            Ok(Err(_)) => (Refusal::Stopped, Decider::Stop),
            Err(_) => (Refusal::Timeout(self.patience.as_secs()), Decider::Timeout),
        };
        Self::end(
            &mut inner,
            id,
            CallState::Refused,
            Some(refusal.1),
            refusal.0.to_string(),
        );
        Err(refusal.0)
    }

    /// Answers the question asked for call `id`. Says whether one was waiting.
    pub fn decide(&self, id: u64, allow: bool) -> bool {
        let tell = self.lock().waiting.remove(&id);
        tell.is_some_and(|tell| tell.send(allow).is_ok())
    }

    /// Refuses every question waiting for an answer, because the operator pressed Stop.
    pub fn refuse_all(&self) {
        // Dropping the senders wakes every waiting call with a refusal.
        self.lock().waiting.clear();
    }

    /// Ends call `id` with `outcome`: a short result, or why it failed.
    pub fn finish(&self, id: u64, outcome: Result<String, String>) {
        let mut inner = self.lock();
        let (state, words) = match outcome {
            Ok(words) => (CallState::Done, words),
            Err(words) => (CallState::Failed, words),
        };
        Self::end(&mut inner, id, state, None, words);
    }

    /// The calls waiting for the operator's answer, oldest first.
    pub fn asking(&self) -> Vec<Call> {
        self.lock()
            .calls
            .iter()
            .filter(|c| c.state == CallState::Asking)
            .cloned()
            .collect()
    }

    /// The newest `limit` calls that were under way at some point in `[t0_ns, t1_ns]`,
    /// oldest first, and how many there were in all.
    pub fn calls(&self, t0_ns: i64, t1_ns: i64, limit: usize) -> (Vec<Call>, usize) {
        let inner = self.lock();
        let within: Vec<&Call> = inner
            .calls
            .iter()
            .filter(|c| c.t_start_ns <= t1_ns && c.t_end_ns.is_none_or(|end| end >= t0_ns))
            .collect();
        let total = within.len();
        let shown = within
            .into_iter()
            .skip(total.saturating_sub(limit))
            .cloned()
            .collect();
        (shown, total)
    }
}

/// An agent counted as connected. See [`Desk::arrive`].
pub struct Present<'a> {
    desk: &'a Desk,
}

impl Drop for Present<'_> {
    fn drop(&mut self) {
        self.desk.connected.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Withdraws a question if the call waiting on it is dropped first.
struct Withdraw<'a> {
    desk: &'a Desk,
    id: u64,
    armed: bool,
}

impl Drop for Withdraw<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let mut inner = self.desk.lock();
        inner.waiting.remove(&self.id);
        Desk::end(
            &mut inner,
            self.id,
            CallState::Failed,
            Some(Decider::Agent),
            "the agent stopped waiting".to_owned(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(desk: &Desk, group: Group) -> u64 {
        desk.begin(
            "Claude Code",
            "control",
            "Turn motor1".into(),
            serde_json::json!({}),
            Some(group),
        )
    }

    fn state(desk: &Desk, id: u64) -> Call {
        let (calls, _) = desk.calls(i64::MIN, i64::MAX, usize::MAX);
        calls.into_iter().find(|c| c.id == id).unwrap()
    }

    #[test]
    fn policy_should_allow_reading_and_ask_about_moves_by_default() {
        assert_eq!(
            Desk::default().policy(),
            Policy {
                read: Rule::Allow,
                moves: Rule::Ask
            }
        );
    }

    #[tokio::test]
    async fn permit_should_let_an_allowed_group_go_ahead_without_asking() {
        let desk = Desk::default();
        let id = call(&desk, Group::Read);

        assert_eq!(desk.permit(id, Group::Read).await, Ok(()));
        assert!(desk.asking().is_empty());
    }

    #[tokio::test]
    async fn permit_should_refuse_a_refused_group_and_end_the_call() {
        let desk = Desk::default();
        desk.set_rule(Group::Move, Rule::Refuse);
        let id = call(&desk, Group::Move);

        let outcome = desk.permit(id, Group::Move).await;

        assert_eq!(outcome, Err(Refusal::ByRule("move components")));
        assert_eq!(state(&desk, id).state, CallState::Refused);
    }

    #[tokio::test]
    async fn permit_should_wait_for_the_operator_to_allow() {
        let desk = std::sync::Arc::new(Desk::default());
        let id = call(&desk, Group::Move);
        let waiting = {
            let desk = std::sync::Arc::clone(&desk);
            tokio::spawn(async move { desk.permit(id, Group::Move).await })
        };
        while desk.asking().is_empty() {
            tokio::task::yield_now().await;
        }

        assert!(desk.decide(id, true));
        assert_eq!(waiting.await.unwrap(), Ok(()));
        let after = state(&desk, id);
        assert_eq!(
            (after.state, after.decided_by),
            (CallState::Running, Decider::Operator)
        );
    }

    #[tokio::test]
    async fn permit_should_refuse_when_the_operator_refuses() {
        let desk = std::sync::Arc::new(Desk::default());
        let id = call(&desk, Group::Move);
        let waiting = {
            let desk = std::sync::Arc::clone(&desk);
            tokio::spawn(async move { desk.permit(id, Group::Move).await })
        };
        while desk.asking().is_empty() {
            tokio::task::yield_now().await;
        }

        desk.decide(id, false);

        assert_eq!(waiting.await.unwrap(), Err(Refusal::ByOperator));
        assert_eq!(state(&desk, id).outcome, "the operator refused");
    }

    #[tokio::test(start_paused = true)]
    async fn permit_should_refuse_when_nobody_answers_in_time() {
        let desk = Desk::new(Duration::from_secs(30));
        let id = call(&desk, Group::Move);

        let outcome = desk.permit(id, Group::Move).await;

        assert_eq!(outcome, Err(Refusal::Timeout(30)));
        assert_eq!(state(&desk, id).decided_by, Decider::Timeout);
        assert!(desk.asking().is_empty());
    }

    #[tokio::test]
    async fn refuse_all_should_refuse_every_waiting_call_as_stopped() {
        let desk = std::sync::Arc::new(Desk::default());
        let ids = [call(&desk, Group::Move), call(&desk, Group::Move)];
        let waiting: Vec<_> = ids
            .iter()
            .map(|&id| {
                let desk = std::sync::Arc::clone(&desk);
                tokio::spawn(async move { desk.permit(id, Group::Move).await })
            })
            .collect();
        while desk.asking().len() < 2 {
            tokio::task::yield_now().await;
        }

        desk.refuse_all();

        for waiting in waiting {
            assert_eq!(waiting.await.unwrap(), Err(Refusal::Stopped));
        }
    }

    #[tokio::test]
    async fn a_call_dropped_while_asking_should_be_withdrawn() {
        let desk = Desk::default();
        let id = call(&desk, Group::Move);
        {
            let asking = desk.permit(id, Group::Move);
            tokio::pin!(asking);
            // Poll once, so the question is asked, then let the agent give up.
            let _ = tokio::time::timeout(Duration::from_millis(10), &mut asking).await;
            assert_eq!(desk.asking().len(), 1);
        }

        assert!(desk.asking().is_empty());
        assert!(!desk.decide(id, true), "nothing is waiting any more");
        let after = state(&desk, id);
        assert_eq!(
            (after.state, after.decided_by),
            (CallState::Failed, Decider::Agent)
        );
    }

    #[test]
    fn an_agent_should_count_as_connected_while_present() {
        let desk = Desk::default();
        let here = desk.arrive();
        let also = desk.arrive();
        assert_eq!(desk.connected(), 2);

        drop(here);

        assert_eq!(desk.connected(), 1);
        drop(also);
    }

    #[test]
    fn decide_should_say_when_nothing_is_waiting() {
        assert!(!Desk::default().decide(42, true));
    }

    #[test]
    fn finish_should_record_the_outcome_and_the_end() {
        let desk = Desk::default();
        let id = call(&desk, Group::Read);

        desk.finish(id, Err("motor9 is not on the machine".into()));

        let after = state(&desk, id);
        assert_eq!(after.state, CallState::Failed);
        assert_eq!(after.outcome, "motor9 is not on the machine");
        assert!(after.t_end_ns.is_some_and(|end| end >= after.t_start_ns));
    }

    #[test]
    fn calls_should_keep_the_newest_of_those_in_the_window() {
        let desk = Desk::default();
        let ids: Vec<u64> = (0..5).map(|_| call(&desk, Group::Read)).collect();
        for &id in &ids {
            desk.finish(id, Ok(String::new()));
        }

        let (shown, total) = desk.calls(i64::MIN, i64::MAX, 2);

        assert_eq!(total, 5);
        assert_eq!(shown.iter().map(|c| c.id).collect::<Vec<_>>(), ids[3..]);
    }

    #[test]
    fn calls_should_leave_out_those_that_ended_before_the_window() {
        let desk = Desk::default();
        let early = call(&desk, Group::Read);
        desk.finish(early, Ok(String::new()));
        let after = now_ns() + 1;
        let running = call(&desk, Group::Read);

        let (shown, _) = desk.calls(after, i64::MAX, 10);

        assert_eq!(shown.iter().map(|c| c.id).collect::<Vec<_>>(), [running]);
    }

    #[test]
    fn the_journal_should_forget_the_oldest_calls_beyond_its_capacity() {
        let desk = Desk::default();
        for _ in 0..=JOURNAL_CAPACITY {
            call(&desk, Group::Read);
        }

        let (shown, total) = desk.calls(i64::MIN, i64::MAX, 1);

        assert_eq!(total, JOURNAL_CAPACITY);
        assert_eq!(shown[0].id, JOURNAL_CAPACITY as u64 + 1);
    }
}
