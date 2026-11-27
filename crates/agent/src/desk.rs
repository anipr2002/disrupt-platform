//! The operator's side of agent access: what agents may do without asking, the
//! questions waiting for an answer, the hold on agents' moves after the operator
//! presses Stop, and the record of every call.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError, mpsc};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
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
    /// Looking at the machine and its data, marking stretches of it as episodes, and
    /// arranging the operator's dashboards of it. Nothing that reaches the machine.
    Read,
    /// Telling a component to move.
    Move,
}

impl Group {
    /// Whether the hold that follows the operator's Stop refuses calls of this group:
    /// every group whose calls move hardware or change the machine. Looking is not
    /// held. A new group must say which it is.
    pub fn held_by_stop(self) -> bool {
        match self {
            Self::Read => false,
            Self::Move => true,
        }
    }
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
    /// The operator pressed Stop: while it was waiting, or before it was made, so that
    /// agents' moves were held.
    Stop,
    /// The agent gave up waiting.
    Agent,
}

/// What an entry in the record is. Agents make calls; the operator holds their moves
/// and lets them move again, which is recorded beside the calls so it shows on the
/// same timeline. An agent cannot make an entry of the operator's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallKind {
    /// A call an agent made.
    #[default]
    Agent,
    /// The operator pressed Stop, and agents' moves are held from then on.
    Hold,
    /// The operator allowed agents to move again, ending a hold.
    Allow,
}

/// What a call put to the operator only because it is an agent's first run of a plan
/// on its machine says while it waits, since the rule alone would have let it go.
pub const FIRST_RUN: &str = "Asked whatever the rule: the first run of an agent's plan on this machine since Disrupt started";

/// What a call put to the operator because it is known to drop a robot says while it
/// waits, before what it does.
pub const DROPS_ROBOT: &str = "Asked whatever the rule: this can drop the robot";

/// Who an entry of the operator's is by, in place of an agent's name.
pub const OPERATOR: &str = "Operator";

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
    /// Whether it is an agent's call or the operator holding or allowing agents' moves.
    pub kind: CallKind,
    /// The plan it showed or ran, by its number (see `disrupt_machine::Plan`): a move of
    /// an arm's end, planned before it was put to the operator, or a plan asked for.
    pub plan: Option<u64>,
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
    /// The operator pressed Stop, and holds agents' moves until they allow them again.
    #[error(
        "the operator pressed Stop at {} (Unix seconds), and agents may not move anything \
         until the operator allows them again. Looking still works",
        unix_seconds(*.since_ns)
    )]
    Held {
        /// When the hold began, in nanoseconds since 1970.
        since_ns: i64,
    },
}

/// Nanoseconds since 1970 as Unix seconds to the microsecond, written out exactly.
fn unix_seconds(t_ns: i64) -> String {
    let micros = t_ns.div_euclid(1_000);
    format!(
        "{}.{:06}",
        micros.div_euclid(1_000_000),
        micros.rem_euclid(1_000_000)
    )
}

struct Inner {
    policy: Policy,
    calls: VecDeque<Call>,
    next_id: u64,
    /// Answers awaited from the operator, by call.
    waiting: HashMap<u64, oneshot::Sender<bool>>,
    /// When the operator's Stop began the hold on agents' moves now in force, in
    /// nanoseconds since 1970.
    held_since: Option<i64>,
    /// Where the hold is kept, so that it outlasts the app.
    kept: Option<mpsc::Sender<Option<i64>>>,
    /// The machines, by address, on which the operator has allowed an agent to run a
    /// plan since the app started. See [`Desk::permit_run`].
    runs_allowed_on: HashSet<String>,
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
                held_since: None,
                kept: None,
                runs_allowed_on: HashSet::new(),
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

    /// Keeps the hold on agents' moves in the file at `path`, so that one in force
    /// when the app ends is in force again when it starts, and takes up the hold kept
    /// there now. A file that cannot be read counts as a hold begun now, since it may
    /// have held one. The file is written on a thread of its own; this reads it, so it
    /// blocks briefly.
    #[must_use]
    pub fn keeping_hold(self, path: &Path) -> Self {
        let held_since = read_hold(path);
        let (tell, told) = mpsc::channel();
        let path = path.to_owned();
        let started = std::thread::Builder::new()
            .name("agent hold".to_owned())
            .spawn(move || write_holds(&path, &told));
        {
            let mut inner = self.lock();
            inner.held_since = held_since;
            match started {
                Ok(_) => inner.kept = Some(tell),
                Err(error) => tracing::warn!(%error, "the hold on agents will not outlast the app"),
            }
        }
        self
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
        Self::add(
            &mut inner,
            Call {
                id: 0,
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
                kind: CallKind::Agent,
                plan: None,
            },
        )
    }

    /// Adds `call` to the record under the next id, which it returns.
    fn add(inner: &mut Inner, mut call: Call) -> u64 {
        let id = inner.next_id;
        inner.next_id += 1;
        if inner.calls.len() == JOURNAL_CAPACITY {
            inner.calls.pop_front();
        }
        call.id = id;
        inner.calls.push_back(call);
        id
    }

    /// Records the operator holding or allowing agents' moves at `t_ns`.
    fn note(inner: &mut Inner, kind: CallKind, t_ns: i64, words: &str, outcome: String) {
        let tool = match kind {
            CallKind::Hold => "hold",
            CallKind::Allow => "allow",
            CallKind::Agent => "call",
        };
        Self::add(
            inner,
            Call {
                id: 0,
                agent: OPERATOR.to_owned(),
                tool: tool.to_owned(),
                words: words.to_owned(),
                arguments: serde_json::json!({}),
                group: None,
                t_start_ns: t_ns,
                t_end_ns: Some(t_ns),
                state: CallState::Done,
                decided_by: Decider::Operator,
                outcome,
                kind,
                plan: None,
            },
        );
    }

    /// Holds every move agents make, from now until the operator allows them again,
    /// because the operator pressed Stop, and refuses every question waiting for an
    /// answer. Calls that only look go on as before. A hold already in force keeps its
    /// time. Says when the hold began.
    pub fn hold(&self) -> i64 {
        let mut inner = self.lock();
        // Dropping the senders wakes every waiting call with a refusal.
        inner.waiting.clear();
        if let Some(since) = inner.held_since {
            return since;
        }
        let since = now_ns();
        inner.held_since = Some(since);
        Self::note(
            &mut inner,
            CallKind::Hold,
            since,
            "Hold agents' moves after Stop",
            "Agents may look but not move until allowed again".to_owned(),
        );
        Self::keep(&inner);
        since
    }

    /// When the hold on agents' moves now in force began, in nanoseconds since 1970,
    /// or `None` when agents may move within the rules.
    pub fn held_since(&self) -> Option<i64> {
        self.lock().held_since
    }

    /// Lets agents move again, within the rules, ending the hold Stop began. Says when
    /// that hold had begun, or `None` when there was none.
    pub fn allow_again(&self) -> Option<i64> {
        let mut inner = self.lock();
        let since = inner.held_since.take()?;
        let t = now_ns();
        #[expect(
            clippy::cast_precision_loss,
            reason = "milliseconds of a hold, shown to a person"
        )]
        let held_ms = t.saturating_sub(since) as f64 / 1e6;
        Self::note(
            &mut inner,
            CallKind::Allow,
            t,
            "Allow agents to move again",
            format!("Held for {:.3} s", held_ms / 1e3),
        );
        Self::keep(&inner);
        Some(since)
    }

    /// Hands the hold now in force to the thread that keeps it in a file, if any.
    fn keep(inner: &Inner) {
        if let Some(kept) = &inner.kept
            && kept.send(inner.held_since).is_err()
        {
            tracing::warn!("the hold on agents could not be kept: its thread has ended");
        }
    }

    /// Says that call `id` shows or runs plan `plan`, so the operator can see it.
    pub fn attach_plan(&self, id: u64, plan: u64) {
        Self::update(&mut self.lock(), id, |call| call.plan = Some(plan));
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
        self.permit_on(id, group, None, None).await
    }

    /// Whether call `id`, an agent running a plan on the machine at `machine`, may go
    /// ahead: as [`Desk::permit`] for a move, except that the first such run on each
    /// machine since the app started is put to the operator even when the rule allows
    /// moves outright. Once the operator has allowed one there, the rule decides. A rule
    /// that refuses moves, and a hold, still refuse it without asking.
    pub async fn permit_run(&self, id: u64, machine: &str) -> Result<(), Refusal> {
        self.permit_on(id, Group::Move, Some(machine), None).await
    }

    /// Whether call `id`, a command known to drop a robot (see
    /// `disrupt_machine::drops`), may go ahead: put to the operator whatever the rule for
    /// moves, saying `says` while it waits, since an agent should never take a robot's
    /// torque away unasked. A rule that refuses moves, and a hold, still refuse it
    /// without asking.
    pub async fn permit_dropping(&self, id: u64, says: &str) -> Result<(), Refusal> {
        self.permit_on(id, Group::Move, None, Some(says)).await
    }

    async fn permit_on(
        &self,
        id: u64,
        group: Group,
        run_on: Option<&str>,
        dropping: Option<&str>,
    ) -> Result<(), Refusal> {
        let answer = {
            let mut inner = self.lock();
            // A hold wins over every rule: nothing that moves goes ahead, or is asked
            // about, until the operator allows agents again.
            Self::unheld(&mut inner, id, group)?;
            let first_run = run_on.is_some_and(|m| !inner.runs_allowed_on.contains(m));
            let asked_anyway = match dropping {
                Some(says) => Some(format!("{DROPS_ROBOT}: {says}")),
                None => first_run.then(|| FIRST_RUN.to_owned()),
            };
            match inner.policy.rule(group) {
                Rule::Allow | Rule::Ask if asked_anyway.is_some() => {
                    let (tell, answer) = oneshot::channel();
                    inner.waiting.insert(id, tell);
                    Self::update(&mut inner, id, |call| {
                        call.state = CallState::Asking;
                        call.outcome = asked_anyway.unwrap_or_default();
                    });
                    answer
                }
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
                if let Some(machine) = run_on {
                    inner.runs_allowed_on.insert(machine.to_owned());
                }
                Self::update(&mut inner, id, |call| {
                    call.state = CallState::Running;
                    call.decided_by = Decider::Operator;
                    call.outcome.clear();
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

    /// Whether call `id`, of `group`, let go ahead earlier, may still go ahead: a hold
    /// begun since refuses it, and ends it. Checked again once a move is placed among
    /// the machine's stops, so that a Stop pressed between [`Desk::permit`] and the
    /// move being placed holds it, and one pressed after placing it stops it.
    pub fn recheck(&self, id: u64, group: Group) -> Result<(), Refusal> {
        Self::unheld(&mut self.lock(), id, group)
    }

    /// Refuses and ends call `id` when a hold is in force and holds its group.
    fn unheld(inner: &mut Inner, id: u64, group: Group) -> Result<(), Refusal> {
        match inner.held_since {
            Some(since_ns) if group.held_by_stop() => {
                let refusal = Refusal::Held { since_ns };
                Self::end(
                    inner,
                    id,
                    CallState::Refused,
                    Some(Decider::Stop),
                    refusal.to_string(),
                );
                Err(refusal)
            }
            _ => Ok(()),
        }
    }

    /// Answers the question asked for call `id`. Says whether one was waiting.
    pub fn decide(&self, id: u64, allow: bool) -> bool {
        let tell = self.lock().waiting.remove(&id);
        tell.is_some_and(|tell| tell.send(allow).is_ok())
    }

    /// Refuses every question waiting for an answer, because someone pressed Stop: an
    /// agent with its `stop` tool. The operator's Stop does this and holds agents'
    /// moves too ([`Desk::hold`]).
    pub fn refuse_all(&self) {
        // Dropping the senders wakes every waiting call with a refusal.
        self.lock().waiting.clear();
    }

    /// Ends call `id` with `outcome`: a short result, or why it failed. A call already
    /// ended, such as one refused, keeps how it ended.
    pub fn finish(&self, id: u64, outcome: Result<String, String>) {
        let mut inner = self.lock();
        let ended = inner
            .calls
            .iter()
            .rev()
            .find(|c| c.id == id)
            .is_some_and(|c| c.t_end_ns.is_some());
        if ended {
            return;
        }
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

/// The hold kept in a file, as it is written.
#[derive(Serialize, Deserialize)]
struct KeptHold {
    /// When the hold began, in nanoseconds since 1970.
    held_since_ns: i64,
}

/// The hold kept in the file at `path`, if any.
fn read_hold(path: &Path) -> Option<i64> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "could not read the hold on agents, so agents are held");
            return Some(now_ns());
        }
    };
    match serde_json::from_slice::<KeptHold>(&bytes) {
        Ok(kept) => Some(kept.held_since_ns),
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "the hold on agents is not readable, so agents are held");
            Some(now_ns())
        }
    }
}

/// Writes each hold `told` to the file at `path`, removing the file when there is
/// none, until the desk is gone. Only the newest of those waiting is written.
fn write_holds(path: &Path, told: &mpsc::Receiver<Option<i64>>) {
    while let Ok(mut held_since) = told.recv() {
        while let Ok(newer) = told.try_recv() {
            held_since = newer;
        }
        if let Err(error) = write_hold(path, held_since) {
            tracing::warn!(path = %path.display(), %error, "could not keep the hold on agents");
        }
    }
}

fn write_hold(path: &Path, held_since: Option<i64>) -> std::io::Result<()> {
    let Some(held_since_ns) = held_since else {
        return match std::fs::remove_file(path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    };
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    // Written beside it and moved into place, so the file is never half written.
    let mut partial: PathBuf = path.to_owned();
    partial.as_mut_os_string().push(".partial");
    let text = serde_json::to_vec(&KeptHold { held_since_ns }).map_err(std::io::Error::other)?;
    std::fs::write(&partial, text)?;
    std::fs::rename(&partial, path)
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
    use std::sync::Arc;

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
    fn only_moves_should_be_held_by_stop() {
        assert!(Group::Move.held_by_stop());
        assert!(!Group::Read.held_by_stop());
    }

    /// Waits until a call is put to the operator; fails the test after five seconds.
    async fn put_to_the_operator(desk: &Desk) {
        let waited = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while desk.asking().is_empty() {
                tokio::task::yield_now().await;
            }
        })
        .await;
        assert!(waited.is_ok(), "nothing was put to the operator");
    }

    #[tokio::test]
    async fn permit_dropping_should_ask_though_moves_are_allowed_and_say_why() {
        let desk = Arc::new(Desk::default());
        desk.set_rule(Group::Move, Rule::Allow);
        let id = call(&desk, Group::Move);

        let waiting = tokio::spawn({
            let desk = Arc::clone(&desk);
            async move {
                desk.permit_dropping(id, "Damp makes every motor go limp.")
                    .await
            }
        });
        put_to_the_operator(&desk).await;
        let outcome = &desk.asking()[0].outcome;
        assert!(outcome.starts_with(DROPS_ROBOT), "{outcome}");
        assert!(
            outcome.ends_with("Damp makes every motor go limp."),
            "{outcome}"
        );
        assert!(desk.decide(id, true));
        assert_eq!(waiting.await.expect("the permit ends"), Ok(()));
    }

    #[tokio::test]
    async fn permit_dropping_should_refuse_without_asking_when_moves_are_refused() {
        let desk = Desk::default();
        desk.set_rule(Group::Move, Rule::Refuse);
        let id = call(&desk, Group::Move);

        let refused = desk
            .permit_dropping(id, "Damp makes every motor go limp.")
            .await;

        assert!(matches!(refused, Err(Refusal::ByRule(_))), "{refused:?}");
    }

    #[tokio::test]
    async fn permit_run_should_ask_about_the_first_run_on_a_machine_though_moves_are_allowed() {
        let desk = Arc::new(Desk::default());
        desk.set_rule(Group::Move, Rule::Allow);
        let id = call(&desk, Group::Move);

        let waiting = tokio::spawn({
            let desk = Arc::clone(&desk);
            async move { desk.permit_run(id, "abb.local:8080").await }
        });
        put_to_the_operator(&desk).await;
        assert_eq!(desk.asking()[0].outcome, FIRST_RUN);
        assert!(desk.decide(id, true));

        assert_eq!(waiting.await.unwrap(), Ok(()));
        assert_eq!(state(&desk, id).decided_by, Decider::Operator);
        assert_eq!(state(&desk, id).outcome, "");
    }

    #[tokio::test]
    async fn permit_run_should_follow_the_rule_once_a_run_on_that_machine_was_allowed() {
        let desk = Arc::new(Desk::default());
        let first = call(&desk, Group::Move);
        let waiting = tokio::spawn({
            let desk = Arc::clone(&desk);
            async move { desk.permit_run(first, "abb.local:8080").await }
        });
        put_to_the_operator(&desk).await;
        desk.decide(first, true);
        waiting.await.unwrap().unwrap();
        desk.set_rule(Group::Move, Rule::Allow);

        let again = call(&desk, Group::Move);

        assert_eq!(desk.permit_run(again, "abb.local:8080").await, Ok(()));
        assert!(desk.asking().is_empty());
    }

    #[tokio::test]
    async fn permit_run_should_ask_again_on_another_machine() {
        let desk = Arc::new(Desk::default());
        desk.set_rule(Group::Move, Rule::Allow);
        let first = call(&desk, Group::Move);
        let waiting = tokio::spawn({
            let desk = Arc::clone(&desk);
            async move { desk.permit_run(first, "abb.local:8080").await }
        });
        put_to_the_operator(&desk).await;
        desk.decide(first, true);
        waiting.await.unwrap().unwrap();

        let elsewhere = call(&desk, Group::Move);
        let asked = tokio::spawn({
            let desk = Arc::clone(&desk);
            async move { desk.permit_run(elsewhere, "rover.local:8080").await }
        });
        put_to_the_operator(&desk).await;

        assert_eq!(desk.asking()[0].id, elsewhere);
        desk.decide(elsewhere, false);
        assert_eq!(asked.await.unwrap(), Err(Refusal::ByOperator));
    }

    #[tokio::test]
    async fn permit_run_should_refuse_a_first_run_without_asking_when_moves_are_refused() {
        let desk = Desk::default();
        desk.set_rule(Group::Move, Rule::Refuse);
        let id = call(&desk, Group::Move);

        assert!(matches!(
            desk.permit_run(id, "abb.local:8080").await,
            Err(Refusal::ByRule(_))
        ));
        assert!(desk.asking().is_empty());
    }

    #[tokio::test]
    async fn permit_run_should_not_count_a_refused_first_run_as_allowed() {
        let desk = Arc::new(Desk::default());
        desk.set_rule(Group::Move, Rule::Allow);
        let first = call(&desk, Group::Move);
        let waiting = tokio::spawn({
            let desk = Arc::clone(&desk);
            async move { desk.permit_run(first, "abb.local:8080").await }
        });
        put_to_the_operator(&desk).await;
        desk.decide(first, false);
        waiting.await.unwrap().unwrap_err();

        let again = call(&desk, Group::Move);
        let asked = tokio::spawn({
            let desk = Arc::clone(&desk);
            async move { desk.permit_run(again, "abb.local:8080").await }
        });
        put_to_the_operator(&desk).await;

        assert_eq!(desk.asking()[0].id, again);
        desk.decide(again, true);
        asked.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn permit_should_refuse_a_move_while_agents_are_held() {
        let desk = Desk::default();
        let since = desk.hold();
        let id = call(&desk, Group::Move);

        let outcome = desk.permit(id, Group::Move).await;

        assert_eq!(outcome, Err(Refusal::Held { since_ns: since }));
        let after = state(&desk, id);
        assert_eq!(
            (after.state, after.decided_by),
            (CallState::Refused, Decider::Stop)
        );
        assert!(desk.asking().is_empty(), "a held move is not asked about");
    }

    #[tokio::test]
    async fn a_hold_should_win_over_a_rule_that_allows_moves() {
        let desk = Desk::default();
        desk.set_rule(Group::Move, Rule::Allow);
        desk.hold();
        let id = call(&desk, Group::Move);

        let outcome = desk.permit(id, Group::Move).await;

        assert!(matches!(outcome, Err(Refusal::Held { .. })), "{outcome:?}");
    }

    #[tokio::test]
    async fn permit_should_let_looking_go_ahead_while_agents_are_held() {
        let desk = Desk::default();
        desk.hold();
        let id = call(&desk, Group::Read);

        assert_eq!(desk.permit(id, Group::Read).await, Ok(()));
    }

    #[tokio::test]
    async fn allow_again_should_let_agents_move_within_the_rules() {
        let desk = Desk::default();
        desk.set_rule(Group::Move, Rule::Allow);
        let since = desk.hold();

        assert_eq!(desk.allow_again(), Some(since));
        let id = call(&desk, Group::Move);
        assert_eq!(desk.permit(id, Group::Move).await, Ok(()));
        assert_eq!(desk.held_since(), None);
    }

    #[test]
    fn allow_again_should_say_when_nothing_was_held() {
        assert_eq!(Desk::default().allow_again(), None);
    }

    #[tokio::test]
    async fn hold_should_refuse_every_waiting_call() {
        let desk = std::sync::Arc::new(Desk::default());
        let id = call(&desk, Group::Move);
        let waiting = {
            let desk = std::sync::Arc::clone(&desk);
            tokio::spawn(async move { desk.permit(id, Group::Move).await })
        };
        put_to_the_operator(&desk).await;

        desk.hold();

        assert_eq!(waiting.await.unwrap(), Err(Refusal::Stopped));
    }

    #[test]
    fn hold_should_keep_the_time_it_began_when_stop_is_pressed_again() {
        let desk = Desk::default();
        let first = desk.hold();

        let second = desk.hold();

        assert_eq!(second, first);
        assert_eq!(desk.held_since(), Some(first));
        let (calls, _) = desk.calls(i64::MIN, i64::MAX, usize::MAX);
        assert_eq!(calls.len(), 1, "one hold is recorded once");
    }

    #[test]
    fn a_hold_and_its_end_should_be_recorded_as_the_operators() {
        let desk = Desk::default();
        let since = desk.hold();
        desk.allow_again();

        let (calls, _) = desk.calls(i64::MIN, i64::MAX, usize::MAX);

        let seen: Vec<_> = calls
            .iter()
            .map(|c| (c.kind, c.agent.as_str(), c.state, c.decided_by, c.group))
            .collect();
        assert_eq!(
            seen,
            [
                (
                    CallKind::Hold,
                    OPERATOR,
                    CallState::Done,
                    Decider::Operator,
                    None
                ),
                (
                    CallKind::Allow,
                    OPERATOR,
                    CallState::Done,
                    Decider::Operator,
                    None
                ),
            ]
        );
        assert_eq!(calls[0].t_start_ns, since);
        assert_eq!(calls[0].t_end_ns, Some(since));
        assert!(calls[1].t_start_ns >= since);
    }

    #[tokio::test]
    async fn recheck_should_refuse_a_move_let_through_before_a_hold() {
        let desk = Desk::default();
        desk.set_rule(Group::Move, Rule::Allow);
        let id = call(&desk, Group::Move);
        desk.permit(id, Group::Move).await.unwrap();
        let since = desk.hold();

        let outcome = desk.recheck(id, Group::Move);

        assert_eq!(outcome, Err(Refusal::Held { since_ns: since }));
        assert_eq!(state(&desk, id).state, CallState::Refused);
    }

    #[test]
    fn recheck_should_let_a_look_go_on_during_a_hold() {
        let desk = Desk::default();
        let id = call(&desk, Group::Read);
        desk.hold();

        assert_eq!(desk.recheck(id, Group::Read), Ok(()));
    }

    #[test]
    fn finish_should_leave_a_refused_call_refused() {
        let desk = Desk::default();
        let id = call(&desk, Group::Move);
        desk.hold();
        let _ = desk.recheck(id, Group::Move);

        desk.finish(id, Err("Not done".to_owned()));

        assert_eq!(state(&desk, id).state, CallState::Refused);
    }

    #[test]
    fn a_held_refusal_should_say_when_stop_was_pressed_in_unix_seconds() {
        let refusal = Refusal::Held {
            since_ns: 1_795_612_923_012_345_678,
        };

        assert_eq!(
            refusal.to_string(),
            "the operator pressed Stop at 1795612923.012345 (Unix seconds), and agents may not \
             move anything until the operator allows them again. Looking still works"
        );
    }

    /// Waits up to two seconds for `done`, which the thread keeping the hold makes true.
    fn soon(mut done: impl FnMut() -> bool) -> bool {
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while std::time::Instant::now() < deadline {
            if done() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        done()
    }

    #[test]
    fn a_kept_hold_should_be_in_force_when_the_app_starts_again() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("agent-hold.json");
        let since = Desk::default().keeping_hold(&path).hold();
        assert!(soon(|| path.exists()), "the hold is kept");

        let again = Desk::default().keeping_hold(&path);

        assert_eq!(again.held_since(), Some(since));
    }

    #[test]
    fn allowing_agents_again_should_end_the_kept_hold() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("agent-hold.json");
        let desk = Desk::default().keeping_hold(&path);
        desk.hold();
        assert!(soon(|| path.exists()), "the hold is kept");

        desk.allow_again();

        assert!(soon(|| !path.exists()), "the kept hold is removed");
        assert_eq!(Desk::default().keeping_hold(&path).held_since(), None);
    }

    #[test]
    fn a_kept_hold_that_cannot_be_read_should_hold_agents() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("agent-hold.json");
        std::fs::write(&path, "not a hold").unwrap();
        let before = now_ns();

        let desk = Desk::default().keeping_hold(&path);

        assert!(desk.held_since().is_some_and(|since| since >= before));
    }

    #[test]
    fn nothing_kept_should_hold_nothing() {
        let folder = tempfile::tempdir().unwrap();

        let desk = Desk::default().keeping_hold(&folder.path().join("agent-hold.json"));

        assert_eq!(desk.held_since(), None);
    }

    #[test]
    fn attach_plan_should_say_which_plan_a_call_shows() {
        let desk = Desk::default();
        let id = call(&desk, Group::Move);
        assert_eq!(state(&desk, id).plan, None);

        desk.attach_plan(id, 7);

        assert_eq!(state(&desk, id).plan, Some(7));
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
