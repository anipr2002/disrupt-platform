//! What viam-server says about the health of each part of a machine: whether each
//! component, service and module is ready, still starting, or failed, and why.
//!
//! This is viam-server's own `GetMachineStatus`. A part whose configuration is wrong,
//! or whose driver failed to start, is left out of the machine's resources, so without
//! this a person sees only that it is missing.
//!
//! [`HealthBook`] keeps what changed between one answer and the next: a part or module
//! failing, recovering, or a module being started again. viam-server restarts a
//! crashed module within about a tenth of a second, so a module is seldom caught
//! unhealthy; a module that was ready, and is ready again since a later time, was
//! restarted in between.

use std::collections::{HashMap, VecDeque};

use crate::MachineError;
use crate::client::{Client, ResourceName};
use crate::proto::viam::robot::v1 as robot;

/// The most changes kept for one connection; the oldest go first.
pub const MOST_CHANGES: usize = 1_000;

/// viam-server's own parts, which it lists among the rest but are not in a
/// configuration: its web server, frame system, package manager and so on.
const INTERNAL: &str = "rdk-internal:";

/// How a component or service stands, as viam-server tells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartState {
    /// In the configuration, not yet built.
    Unconfigured,
    /// Being built, or built again after a change.
    Configuring,
    /// Built and working.
    Ready,
    /// Being taken out.
    Removing,
    /// Failed to build, or failed since.
    Unhealthy,
}

/// How a module stands, as viam-server tells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleState {
    /// Configured, not started yet (a package it needs may still be downloading).
    Pending,
    /// Started, and not yet ready.
    Starting,
    /// Running, with its models registered.
    Ready,
    /// Failed to start, or exited, and may be being restarted.
    Unhealthy,
    /// Shutting down, to be removed or restarted.
    Closing,
}

/// One component or service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartHealth {
    /// Its kind, `rdk:component:motor`, and name.
    pub name: ResourceName,
    /// How it stands.
    pub state: PartState,
    /// Why it failed, while it is unhealthy.
    pub error: Option<String>,
    /// When it last changed state, in nanoseconds since 1970 by the machine's clock.
    pub since_ns: Option<i64>,
}

/// One module: a program viam-server runs beside itself, providing models.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleHealth {
    /// Its name in the configuration.
    pub name: String,
    /// How it stands.
    pub state: ModuleState,
    /// Why it failed, until it is ready again.
    pub error: Option<String>,
    /// How many times in a row it has failed since it was last ready, as viam-server
    /// counts. A module that crashes after it is ready is restarted and counts none;
    /// see `restarts`.
    pub failures: u32,
    /// How many times this app has seen it started again since connecting.
    pub restarts: u32,
    /// When it last changed state, in nanoseconds since 1970 by the machine's clock.
    pub since_ns: Option<i64>,
}

/// The health of a whole machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Health {
    /// True while viam-server is still building its parts for the first time.
    pub starting: bool,
    /// Every component and service in its configuration, in order of kind and name.
    pub parts: Vec<PartHealth>,
    /// Every module in its configuration, in order of name.
    pub modules: Vec<ModuleHealth>,
}

/// What changed: a component or service, or a module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Subject {
    /// A component or service.
    Part(ResourceName),
    /// A module, by its name in the configuration.
    Module(String),
}

/// How it changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// It became unhealthy, or was unhealthy when first seen.
    Failed,
    /// It was unhealthy and is ready again.
    Recovered,
    /// A module that was ready was started again: it crashed and viam-server restarted
    /// it, or its configuration changed.
    Restarted,
}

/// One change in a machine's health.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HealthChange {
    /// When, in nanoseconds since 1970: viam-server's time for it, by the machine's
    /// clock, as for its log, or this computer's when viam-server gave none.
    pub t_ns: i64,
    /// What changed.
    pub subject: Subject,
    /// How.
    pub change: Change,
    /// Why it failed, for a failure.
    pub error: Option<String>,
}

fn ns(at: Option<&prost_types::Timestamp>) -> Option<i64> {
    let at = at?;
    if at.seconds <= 0 && at.nanos <= 0 {
        return None;
    }
    at.seconds
        .checked_mul(1_000_000_000)?
        .checked_add(i64::from(at.nanos))
}

fn error(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

impl Health {
    /// Asks the machine. Fails on a viam-server too old to say.
    pub(crate) async fn of(client: &Client) -> Result<Self, MachineError> {
        let reply: robot::GetMachineStatusResponse = client
            .call(
                "/viam.robot.v1.RobotService/GetMachineStatus",
                robot::GetMachineStatusRequest {},
            )
            .await?;
        Ok(Self::from_reply(reply))
    }

    fn from_reply(reply: robot::GetMachineStatusResponse) -> Self {
        use robot::module_status::State as M;
        use robot::resource_status::State as R;
        let starting = reply.state() == robot::get_machine_status_response::State::Initializing;
        let mut parts: Vec<PartHealth> = reply
            .resources
            .iter()
            .filter_map(|status| {
                let state = match status.state() {
                    R::Unconfigured => PartState::Unconfigured,
                    R::Configuring => PartState::Configuring,
                    R::Ready => PartState::Ready,
                    R::Removing => PartState::Removing,
                    R::Unhealthy => PartState::Unhealthy,
                    R::Unspecified => return None,
                };
                let name = ResourceName::from(status.name.clone()?);
                if name.api.starts_with(INTERNAL) {
                    return None;
                }
                Some(PartHealth {
                    name,
                    state,
                    error: error(&status.error),
                    since_ns: ns(status.last_updated.as_ref()),
                })
            })
            .collect();
        parts.sort_by(|a, b| a.name.cmp(&b.name));
        let mut modules: Vec<ModuleHealth> = reply
            .modules
            .iter()
            .filter_map(|status| {
                let state = match status.state() {
                    M::Pending => ModuleState::Pending,
                    M::Starting => ModuleState::Starting,
                    M::Ready => ModuleState::Ready,
                    M::Unhealthy => ModuleState::Unhealthy,
                    M::Closing => ModuleState::Closing,
                    M::Unspecified => return None,
                };
                Some(ModuleHealth {
                    name: status.module_name.clone(),
                    state,
                    error: error(&status.error),
                    failures: status.consecutive_failures,
                    restarts: 0,
                    since_ns: ns(status.last_updated.as_ref()),
                })
            })
            .collect();
        modules.sort_by(|a, b| a.name.cmp(&b.name));
        Self {
            starting,
            parts,
            modules,
        }
    }
}

/// The changes seen in one machine's health, and how often each module was restarted.
#[derive(Debug, Default)]
pub(crate) struct HealthBook {
    last: Option<Health>,
    restarts: HashMap<String, u32>,
    /// In order of time.
    changes: VecDeque<HealthChange>,
}

impl HealthBook {
    /// Forgets everything, for another machine.
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    /// Takes what the machine says now, keeps what changed since it last said, and
    /// returns it with each module's restarts counted. `now_ns` is this computer's time,
    /// for a change viam-server gave no time for.
    pub(crate) fn observe(&mut self, mut health: Health, now_ns: i64) -> Health {
        let mut seen = Vec::new();
        let before = self.last.take();
        for part in &health.parts {
            let was = before.as_ref().and_then(|b| {
                b.parts
                    .iter()
                    .find(|p| p.name == part.name)
                    .map(|p| p.state)
            });
            let change = match (was, part.state) {
                (Some(PartState::Unhealthy), PartState::Unhealthy) => None,
                (_, PartState::Unhealthy) => Some(Change::Failed),
                (Some(PartState::Unhealthy), PartState::Ready) => Some(Change::Recovered),
                _ => None,
            };
            if let Some(change) = change {
                seen.push(HealthChange {
                    t_ns: part.since_ns.unwrap_or(now_ns),
                    subject: Subject::Part(part.name.clone()),
                    change,
                    error: part.error.clone().filter(|_| change == Change::Failed),
                });
            }
        }
        for module in &mut health.modules {
            let was = before.as_ref().and_then(|b| {
                b.modules
                    .iter()
                    .find(|m| m.name == module.name)
                    .map(|m| (m.state, m.since_ns))
            });
            let change = match (was, module.state) {
                (Some((ModuleState::Unhealthy, _)), ModuleState::Unhealthy) => None,
                (_, ModuleState::Unhealthy) => Some(Change::Failed),
                (Some((ModuleState::Unhealthy, _)), ModuleState::Ready) => Some(Change::Recovered),
                (Some((ModuleState::Ready, since)), ModuleState::Ready)
                    if since != module.since_ns =>
                {
                    Some(Change::Restarted)
                }
                (Some((ModuleState::Ready, _)), ModuleState::Pending | ModuleState::Starting) => {
                    Some(Change::Restarted)
                }
                _ => None,
            };
            if change == Some(Change::Restarted) {
                *self.restarts.entry(module.name.clone()).or_default() += 1;
            }
            module.restarts = self.restarts.get(&module.name).copied().unwrap_or(0);
            if let Some(change) = change {
                seen.push(HealthChange {
                    t_ns: module.since_ns.unwrap_or(now_ns),
                    subject: Subject::Module(module.name.clone()),
                    change,
                    error: module.error.clone().filter(|_| change == Change::Failed),
                });
            }
        }
        for change in seen {
            self.keep(change);
        }
        self.last = Some(health.clone());
        health
    }

    fn keep(&mut self, change: HealthChange) {
        // Times come from the machine, so one found late may be older than the newest.
        let at = self.changes.partition_point(|c| c.t_ns <= change.t_ns);
        self.changes.insert(at, change);
        while self.changes.len() > MOST_CHANGES {
            self.changes.pop_front();
        }
    }

    /// The newest `limit` changes from `t0_ns` to `t1_ns`, oldest first, and how many
    /// there were then in all.
    pub(crate) fn window(
        &self,
        t0_ns: i64,
        t1_ns: i64,
        limit: usize,
    ) -> (Vec<HealthChange>, usize) {
        let start = self.changes.partition_point(|c| c.t_ns < t0_ns);
        let end = self.changes.partition_point(|c| c.t_ns <= t1_ns);
        let total = end.saturating_sub(start);
        let from = end.saturating_sub(limit).max(start);
        (self.changes.range(from..end).cloned().collect(), total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::viam::common::v1 as common;

    fn name(api: &str, name: &str) -> common::ResourceName {
        let mut parts = api.split(':');
        common::ResourceName {
            namespace: parts.next().unwrap_or_default().to_owned(),
            r#type: parts.next().unwrap_or_default().to_owned(),
            subtype: parts.next().unwrap_or_default().to_owned(),
            name: name.to_owned(),
        }
    }

    fn at(seconds: i64) -> Option<prost_types::Timestamp> {
        Some(prost_types::Timestamp { seconds, nanos: 0 })
    }

    fn resource(
        api: &str,
        part: &str,
        state: robot::resource_status::State,
        error: &str,
    ) -> robot::ResourceStatus {
        robot::ResourceStatus {
            name: Some(name(api, part)),
            state: state as i32,
            error: error.to_owned(),
            last_updated: at(100),
            ..Default::default()
        }
    }

    fn module(module: &str, state: robot::module_status::State, since: i64) -> robot::ModuleStatus {
        robot::ModuleStatus {
            module_name: module.to_owned(),
            state: state as i32,
            last_updated: at(since),
            ..Default::default()
        }
    }

    fn part(part: &str, state: PartState, since: i64) -> PartHealth {
        PartHealth {
            name: ResourceName {
                api: "rdk:component:motor".to_owned(),
                name: part.to_owned(),
            },
            state,
            error: (state == PartState::Unhealthy).then(|| format!("{part} is broken")),
            since_ns: Some(since),
        }
    }

    fn running(module: &str, state: ModuleState, since: i64) -> ModuleHealth {
        ModuleHealth {
            name: module.to_owned(),
            state,
            error: (state == ModuleState::Unhealthy).then(|| "exited".to_owned()),
            failures: 0,
            restarts: 0,
            since_ns: Some(since),
        }
    }

    fn health(parts: Vec<PartHealth>, modules: Vec<ModuleHealth>) -> Health {
        Health {
            starting: false,
            parts,
            modules,
        }
    }

    fn changes(book: &HealthBook) -> Vec<(i64, Change)> {
        book.window(i64::MIN, i64::MAX, usize::MAX)
            .0
            .iter()
            .map(|c| (c.t_ns, c.change))
            .collect()
    }

    #[test]
    fn from_reply_should_leave_out_viam_server_s_own_parts() {
        use robot::resource_status::State;
        let reply = robot::GetMachineStatusResponse {
            resources: vec![
                resource("rdk-internal:service:web", "$web", State::Ready, ""),
                resource("rdk:component:motor", "motor1", State::Ready, ""),
            ],
            ..Default::default()
        };

        let parts = Health::from_reply(reply).parts;

        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].name.name, "motor1");
    }

    #[test]
    fn from_reply_should_keep_why_a_part_failed_and_since_when() {
        use robot::resource_status::State;
        let reply = robot::GetMachineStatusResponse {
            resources: vec![resource(
                "rdk:component:motor",
                "motor1",
                State::Unhealthy,
                "resource build error: no board\n",
            )],
            ..Default::default()
        };

        let part = &Health::from_reply(reply).parts[0];

        assert_eq!(part.state, PartState::Unhealthy);
        assert_eq!(
            part.error.as_deref(),
            Some("resource build error: no board")
        );
        assert_eq!(part.since_ns, Some(100_000_000_000));
    }

    #[test]
    fn from_reply_should_order_parts_by_kind_then_name() {
        use robot::resource_status::State;
        let reply = robot::GetMachineStatusResponse {
            resources: vec![
                resource("rdk:component:sensor", "a", State::Ready, ""),
                resource("rdk:component:motor", "b", State::Ready, ""),
                resource("rdk:component:motor", "a", State::Ready, ""),
            ],
            ..Default::default()
        };

        let parts = Health::from_reply(reply).parts;

        let names: Vec<_> = parts
            .iter()
            .map(|p| format!("{}/{}", p.name.api, p.name.name))
            .collect();
        assert_eq!(
            names,
            [
                "rdk:component:motor/a",
                "rdk:component:motor/b",
                "rdk:component:sensor/a"
            ]
        );
    }

    #[test]
    fn from_reply_should_drop_a_state_it_does_not_know() {
        use robot::resource_status::State;
        let reply = robot::GetMachineStatusResponse {
            resources: vec![resource("rdk:component:motor", "m", State::Unspecified, "")],
            modules: vec![module("m", robot::module_status::State::Unspecified, 1)],
            ..Default::default()
        };

        let health = Health::from_reply(reply);

        assert!(health.parts.is_empty() && health.modules.is_empty());
    }

    #[test]
    fn from_reply_should_say_when_viam_server_is_still_starting() {
        let reply = robot::GetMachineStatusResponse {
            state: robot::get_machine_status_response::State::Initializing as i32,
            ..Default::default()
        };

        assert!(Health::from_reply(reply).starting);
    }

    #[test]
    fn from_reply_should_keep_a_module_s_failures_in_a_row() {
        let mut status = module("crasher", robot::module_status::State::Unhealthy, 5);
        status.error = "exited too quickly".to_owned();
        status.consecutive_failures = 3;
        let reply = robot::GetMachineStatusResponse {
            modules: vec![status],
            ..Default::default()
        };

        let module = &Health::from_reply(reply).modules[0];

        assert_eq!(module.state, ModuleState::Unhealthy);
        assert_eq!(module.failures, 3);
        assert_eq!(module.error.as_deref(), Some("exited too quickly"));
    }

    #[test]
    fn observe_should_note_a_part_already_failed_when_first_seen_at_viam_server_s_time() {
        let mut book = HealthBook::default();

        book.observe(health(vec![part("m", PartState::Unhealthy, 7)], vec![]), 99);

        assert_eq!(changes(&book), [(7, Change::Failed)]);
        let kept = &book.window(0, 10, 10).0[0];
        assert_eq!(kept.error.as_deref(), Some("m is broken"));
    }

    #[test]
    fn observe_should_note_a_failure_once_while_it_lasts() {
        let mut book = HealthBook::default();
        let broken = health(vec![part("m", PartState::Unhealthy, 7)], vec![]);

        book.observe(broken.clone(), 99);
        book.observe(broken, 100);

        assert_eq!(changes(&book).len(), 1);
    }

    #[test]
    fn observe_should_note_a_part_recovering_without_its_old_error() {
        let mut book = HealthBook::default();

        book.observe(health(vec![part("m", PartState::Unhealthy, 7)], vec![]), 99);
        book.observe(health(vec![part("m", PartState::Ready, 20)], vec![]), 99);

        assert_eq!(
            changes(&book),
            [(7, Change::Failed), (20, Change::Recovered)]
        );
        assert_eq!(book.window(20, 20, 1).0[0].error, None);
    }

    #[test]
    fn observe_should_note_nothing_for_parts_that_stay_ready() {
        let mut book = HealthBook::default();

        book.observe(health(vec![part("m", PartState::Ready, 7)], vec![]), 99);
        book.observe(health(vec![part("m", PartState::Ready, 9)], vec![]), 99);

        assert!(changes(&book).is_empty());
    }

    #[test]
    fn observe_should_count_a_module_ready_again_since_a_later_time_as_restarted() {
        let mut book = HealthBook::default();

        book.observe(
            health(vec![], vec![running("d", ModuleState::Ready, 5)]),
            99,
        );
        let now = book.observe(
            health(vec![], vec![running("d", ModuleState::Ready, 9)]),
            99,
        );

        assert_eq!(changes(&book), [(9, Change::Restarted)]);
        assert_eq!(now.modules[0].restarts, 1);
    }

    #[test]
    fn observe_should_count_a_module_caught_starting_again_as_restarted() {
        let mut book = HealthBook::default();

        book.observe(
            health(vec![], vec![running("d", ModuleState::Ready, 5)]),
            99,
        );
        book.observe(
            health(vec![], vec![running("d", ModuleState::Starting, 6)]),
            99,
        );
        let now = book.observe(
            health(vec![], vec![running("d", ModuleState::Ready, 7)]),
            99,
        );

        assert_eq!(changes(&book), [(6, Change::Restarted)]);
        assert_eq!(now.modules[0].restarts, 1);
    }

    #[test]
    fn observe_should_keep_counting_restarts_across_answers() {
        let mut book = HealthBook::default();

        let mut now = None;
        for since in [1, 2, 3, 4] {
            now = Some(book.observe(
                health(vec![], vec![running("d", ModuleState::Ready, since)]),
                99,
            ));
        }

        assert_eq!(now.map(|h| h.modules[0].restarts), Some(3));
    }

    #[test]
    fn observe_should_not_count_a_module_closing_as_restarted() {
        let mut book = HealthBook::default();

        book.observe(
            health(vec![], vec![running("d", ModuleState::Ready, 5)]),
            99,
        );
        book.observe(
            health(vec![], vec![running("d", ModuleState::Closing, 6)]),
            99,
        );

        assert!(changes(&book).is_empty());
    }

    #[test]
    fn observe_should_note_a_module_failing_and_recovering() {
        let mut book = HealthBook::default();

        book.observe(
            health(vec![], vec![running("d", ModuleState::Unhealthy, 5)]),
            99,
        );
        book.observe(
            health(vec![], vec![running("d", ModuleState::Ready, 8)]),
            99,
        );

        assert_eq!(
            changes(&book),
            [(5, Change::Failed), (8, Change::Recovered)]
        );
    }

    #[test]
    fn observe_should_use_this_computer_s_time_when_viam_server_gives_none() {
        let mut book = HealthBook::default();
        let mut broken = part("m", PartState::Unhealthy, 0);
        broken.since_ns = None;

        book.observe(health(vec![broken], vec![]), 42);

        assert_eq!(changes(&book), [(42, Change::Failed)]);
    }

    #[test]
    fn clear_should_forget_changes_and_restarts() {
        let mut book = HealthBook::default();
        book.observe(
            health(vec![], vec![running("d", ModuleState::Ready, 5)]),
            99,
        );
        book.observe(
            health(vec![], vec![running("d", ModuleState::Ready, 6)]),
            99,
        );

        book.clear();
        let now = book.observe(
            health(vec![], vec![running("d", ModuleState::Ready, 7)]),
            99,
        );

        assert!(changes(&book).is_empty());
        assert_eq!(now.modules[0].restarts, 0);
    }

    #[test]
    fn window_should_give_the_newest_changes_in_time_order_and_the_total() {
        let mut book = HealthBook::default();
        for (i, since) in [30, 10, 20, 40].into_iter().enumerate() {
            book.observe(
                health(
                    vec![part(&format!("m{i}"), PartState::Unhealthy, since)],
                    vec![],
                ),
                99,
            );
        }

        let (shown, total) = book.window(10, 30, 2);

        assert_eq!(total, 3);
        assert_eq!(shown.iter().map(|c| c.t_ns).collect::<Vec<_>>(), [20, 30]);
    }

    #[test]
    fn keep_should_drop_the_oldest_beyond_the_most_kept() {
        let mut book = HealthBook::default();
        for since in 0..=i64::try_from(MOST_CHANGES).unwrap_or(0) {
            book.keep(HealthChange {
                t_ns: since,
                subject: Subject::Module("d".to_owned()),
                change: Change::Restarted,
                error: None,
            });
        }

        let (shown, total) = book.window(i64::MIN, i64::MAX, usize::MAX);

        assert_eq!(total, MOST_CHANGES);
        assert_eq!(shown.first().map(|c| c.t_ns), Some(1));
    }
}
