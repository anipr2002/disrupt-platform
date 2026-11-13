//! Keeps the app connected to one machine at a time and feeds its numbers into the
//! engine, reconnecting by itself when the machine goes away and comes back.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use disrupt_engine::{Engine, SignalId};
use tokio::task::{AbortHandle, JoinHandle, JoinSet};
use tokio::time::MissedTickBehavior;

use crate::MachineError;
use crate::client::{ApiKey, Client, ResourceName};
use crate::watch::{self, Kind};

/// How often each component is read, at most.
pub const READS_PER_SECOND: f64 = 50.0;
/// How long a single call may take before the machine counts as not answering.
const CALL_TIMEOUT: Duration = Duration::from_secs(2);
/// How long to keep trying to reach a machine before trying again.
const DIAL_TIMEOUT: Duration = Duration::from_secs(5);
/// Longest wait between attempts to reach a machine.
const MOST_PATIENCE: Duration = Duration::from_secs(5);
/// How often to check whether components were added or removed.
const RECHECK: Duration = Duration::from_secs(2);
/// How long a component that failed to answer is left alone before it is asked again.
const AFTER_A_FAILURE: Duration = Duration::from_secs(1);

/// Where the connection stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Not connected to anything, and not trying.
    Idle,
    /// Trying to reach the machine for the first time.
    Connecting,
    /// Connected and reading.
    Connected,
    /// Was connected, lost the machine, and is trying to reach it again.
    Reconnecting,
}

/// Why a machine would not let this app in, when an API key is the trouble.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyProblem {
    /// The machine wants an API key and none was given.
    Needed,
    /// The machine refused the API key given.
    Refused,
}

impl KeyProblem {
    /// The key problem behind `error`, if it is one.
    fn of(error: &MachineError) -> Option<Self> {
        match error {
            MachineError::NeedsKey { .. } => Some(Self::Needed),
            MachineError::KeyRefused { .. } => Some(Self::Refused),
            _ => None,
        }
    }
}

/// One component or service on the connected machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resource {
    /// Its kind, as `namespace:type:subtype`: `rdk:component:motor`.
    pub api: String,
    /// Its name in the machine's configuration.
    pub name: String,
    /// Whether this app reads numbers from it.
    pub plotted: bool,
    /// Why the last attempt to read it failed, while it keeps failing.
    pub problem: Option<String>,
}

/// What the connection is doing, for showing to a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// Where the connection stands.
    pub state: State,
    /// The address being connected to. Every signal read from the machine has this
    /// as its source.
    pub address: Option<String>,
    /// What is on the machine, in order of kind and name. Empty until connected.
    pub resources: Vec<Resource>,
    /// Why the last attempt to connect failed, or why the connection was lost.
    pub problem: Option<String>,
    /// Whether viam-server will stop what this app set moving if the app goes quiet.
    /// False on a machine with sessions turned off.
    pub session: bool,
    /// The id of the API key presented, if any. The key itself is never shown.
    pub key_id: Option<String>,
    /// Set while the last attempt failed for want of a working API key, so a person
    /// can be asked for one.
    pub key_problem: Option<KeyProblem>,
}

impl Status {
    fn idle() -> Self {
        Self {
            state: State::Idle,
            address: None,
            resources: Vec::new(),
            problem: None,
            session: false,
            key_id: None,
            key_problem: None,
        }
    }
}

struct Inner {
    /// Bumped by every connect and disconnect, so a task left over from an earlier
    /// connection can tell it is no longer wanted and change nothing.
    generation: u64,
    status: Status,
    client: Option<Client>,
    /// Signals this connection has fed, to mark a gap in when it stops.
    signals: HashSet<SignalId>,
    /// The last key given for each address, kept for as long as the app runs, so a
    /// machine connected to before can be connected to again by its address alone.
    keys: HashMap<String, ApiKey>,
}

struct Shared {
    engine: Arc<Engine>,
    /// Samples kept per signal read from a machine.
    capacity: usize,
    inner: Mutex<Inner>,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `change` if `generation` is still the current connection, and says whether
    /// it was.
    fn update(&self, generation: u64, change: impl FnOnce(&mut Inner)) -> bool {
        let mut inner = self.lock();
        if inner.generation != generation {
            return false;
        }
        change(&mut inner);
        true
    }

    /// Ends every signal of the current connection with a gap at `t_ns`.
    fn gap(&self, inner: &mut Inner, t_ns: i64) {
        for &id in &inner.signals {
            // Fails only if a newer sample already arrived, which leaves no gap to show.
            let _ = self.engine.append(id, &[t_ns], &[f64::NAN]);
        }
    }
}

/// Connects the app to at most one machine at a time and feeds every number it can
/// read from it into the engine, as signals whose source is the machine's address.
///
/// While connected it keeps a session alive, so viam-server stops anything the app
/// set moving if the app stops answering. It notices components being added and
/// removed. When the machine stops answering, every one of its signals gets a gap and
/// the connector keeps trying to reach it again until told to disconnect.
pub struct Connector {
    shared: Arc<Shared>,
    task: Mutex<Option<JoinHandle<()>>>,
}

impl Connector {
    /// A connector, not yet connected, that keeps `history` of every signal it reads.
    pub fn new(engine: Arc<Engine>, history: Duration) -> Self {
        // Truncation is fine: this is a sample count, not a measurement.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a positive count well inside usize"
        )]
        let capacity = (history.as_secs_f64() * READS_PER_SECOND).ceil().max(1.0) as usize;
        Self {
            shared: Arc::new(Shared {
                engine,
                capacity,
                inner: Mutex::new(Inner {
                    generation: 0,
                    status: Status::idle(),
                    client: None,
                    signals: HashSet::new(),
                    keys: HashMap::new(),
                }),
            }),
            task: Mutex::new(None),
        }
    }

    /// Starts connecting to the viam-server at `address` (`host:port`), dropping any
    /// current connection first, and presenting `key` if given or else the key last
    /// given for this address. Returns at once; [`Connector::status`] says how it goes.
    /// Must be called from inside a Tokio runtime.
    pub fn connect(&self, address: &str, key: Option<ApiKey>) {
        let address = address.trim().to_owned();
        self.disconnect();
        let (generation, key) = {
            let mut inner = self.shared.lock();
            if let Some(key) = key {
                inner.keys.insert(address.clone(), key);
            }
            let key = inner.keys.get(&address).cloned();
            inner.generation += 1;
            inner.status = Status {
                state: State::Connecting,
                address: Some(address.clone()),
                key_id: key.as_ref().map(|k| k.id.clone()),
                ..Status::idle()
            };
            (inner.generation, key)
        };
        let task = tokio::spawn(run(Arc::clone(&self.shared), generation, address, key));
        let old = self
            .task
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace(task);
        if let Some(old) = old {
            old.abort();
        }
    }

    /// Drops the current connection, if any, and ends its signals with a gap.
    pub fn disconnect(&self) {
        if let Some(task) = self
            .task
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            task.abort();
        }
        let mut inner = self.shared.lock();
        inner.generation += 1;
        self.shared.gap(&mut inner, now_ns());
        inner.signals.clear();
        inner.client = None;
        inner.status = Status::idle();
    }

    /// What the connection is doing now.
    pub fn status(&self) -> Status {
        self.shared.lock().status.clone()
    }

    /// Stops every component on the connected machine that can move.
    pub async fn stop_all(&self) -> Result<(), MachineError> {
        let client = self
            .shared
            .lock()
            .client
            .clone()
            .ok_or(MachineError::NotConnected)?;
        client.stop_all().await
    }
}

impl Drop for Connector {
    fn drop(&mut self) {
        if let Some(task) = self
            .task
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            task.abort();
        }
    }
}

/// Connects, reads until the connection is lost, and tries again, for as long as
/// `generation` is the current connection.
async fn run(shared: Arc<Shared>, generation: u64, address: String, key: Option<ApiKey>) {
    let mut wait = Duration::from_millis(250);
    let mut session = String::new();
    loop {
        let (problem, was_connected) =
            connected(&shared, generation, &address, key.as_ref(), &mut session).await;
        let still_wanted = shared.update(generation, |inner| {
            shared.gap(inner, now_ns());
            inner.client = None;
            inner.status.problem = Some(problem.to_string());
            inner.status.key_problem = KeyProblem::of(&problem);
            if was_connected || inner.status.state == State::Reconnecting {
                inner.status.state = State::Reconnecting;
            }
        });
        if !still_wanted {
            return;
        }
        if was_connected {
            wait = Duration::from_millis(250);
        }
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(MOST_PATIENCE);
    }
}

/// Connects to `address` and reads from it until something goes wrong. Returns what
/// went wrong, and whether it got as far as connecting.
async fn connected(
    shared: &Arc<Shared>,
    generation: u64,
    address: &str,
    key: Option<&ApiKey>,
    session: &mut String,
) -> (MachineError, bool) {
    let mut client = match Client::connect(address, key, DIAL_TIMEOUT).await {
        Ok(client) => client.with_timeout(CALL_TIMEOUT),
        Err(error) => return (error, false),
    };
    // A machine may have sessions turned off. It can still be watched, but nothing
    // will stop on its own if this app goes quiet, and the status says so.
    let window = match client.start_session(session).await {
        Ok(window) => {
            *session = client.session().unwrap_or_default().to_owned();
            Some(window)
        }
        Err(_) => None,
    };
    let mut resources = match client.resource_names().await {
        Ok(resources) => resources,
        Err(error) => return (error, false),
    };
    let wanted = shared.update(generation, |inner| {
        inner.client = Some(client.clone());
        inner.status.state = State::Connected;
        inner.status.problem = None;
        inner.status.key_problem = None;
        inner.status.session = window.is_some();
        inner.status.resources = described(&resources, &inner.status.resources);
    });
    if !wanted {
        return (MachineError::NotConnected, false);
    }

    // Dropping this set, when this function returns, stops every reader.
    let mut readers = JoinSet::new();
    let mut reading: HashMap<ResourceName, AbortHandle> = HashMap::new();
    let start_readers = |resources: &[ResourceName],
                         readers: &mut JoinSet<()>,
                         reading: &mut HashMap<ResourceName, AbortHandle>| {
        reading.retain(|name, handle| {
            let keep = resources.contains(name);
            if !keep {
                handle.abort();
            }
            keep
        });
        for resource in resources {
            if reading.contains_key(resource) {
                continue;
            }
            if let Some(kind) = Kind::of(resource) {
                let handle = readers.spawn(read_forever(
                    Arc::clone(shared),
                    generation,
                    client.clone(),
                    resource.clone(),
                    kind,
                    address.to_owned(),
                ));
                reading.insert(resource.clone(), handle);
            }
        }
    };
    start_readers(&resources, &mut readers, &mut reading);

    let heartbeats = async {
        let Some(window) = window else {
            return std::future::pending::<MachineError>().await;
        };
        // Five beats a window, as Viam's own clients do, so one late reply is not fatal.
        let mut beat = tokio::time::interval((window / 5).max(Duration::from_millis(20)));
        beat.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            beat.tick().await;
            if let Err(error) = client.heartbeat().await {
                return error;
            }
        }
    };
    let rechecks = async {
        let mut check = tokio::time::interval(RECHECK);
        check.set_missed_tick_behavior(MissedTickBehavior::Delay);
        check.tick().await;
        loop {
            check.tick().await;
            match client.resource_names().await {
                Ok(now) if now != resources => {
                    resources = now;
                    start_readers(&resources, &mut readers, &mut reading);
                    shared.update(generation, |inner| {
                        inner.status.resources = described(&resources, &inner.status.resources);
                    });
                }
                Ok(_) => {}
                // With no session, this is the only sign the machine has gone.
                Err(error) if window.is_none() => return error,
                Err(_) => {}
            }
        }
    };
    let lost = tokio::select! {
        error = heartbeats => error,
        error = rechecks => error,
    };
    (lost, true)
}

/// `resources` as shown to a person: components first, keeping any problem already
/// known for one that is still there.
fn described(resources: &[ResourceName], before: &[Resource]) -> Vec<Resource> {
    let mut described: Vec<Resource> = resources
        .iter()
        .map(|resource| Resource {
            api: resource.api.clone(),
            name: resource.name.clone(),
            plotted: Kind::of(resource).is_some(),
            problem: before
                .iter()
                .find(|b| b.api == resource.api && b.name == resource.name)
                .and_then(|b| b.problem.clone()),
        })
        .collect();
    described.sort_by(|a, b| {
        let component = |r: &Resource| !r.api.contains(":component:");
        (component(a), &a.api, &a.name).cmp(&(component(b), &b.api, &b.name))
    });
    described
}

/// Reads one component as often as [`READS_PER_SECOND`] allows, until stopped.
async fn read_forever(
    shared: Arc<Shared>,
    generation: u64,
    client: Client,
    resource: ResourceName,
    kind: Kind,
    source: String,
) {
    let mut ids: HashMap<String, SignalId> = HashMap::new();
    let mut tick = tokio::time::interval(Duration::from_secs_f64(1.0 / READS_PER_SECOND));
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut failing = false;
    let mut newest_ns = i64::MIN;
    loop {
        tick.tick().await;
        let asked_ns = now_ns();
        let result = watch::read(&client, kind, &resource.name).await;
        // Halfway between asking and hearing back is the best guess at when the value
        // was true. The machine's own clock is not available through this API.
        let t_ns = (asked_ns + (now_ns() - asked_ns) / 2).max(newest_ns);
        newest_ns = t_ns;
        match result {
            Ok(values) => {
                for value in values {
                    let id = *ids.entry(value.name).or_insert_with_key(|name| {
                        let id = shared.engine.signal(
                            &source,
                            &format!("{}/{name}", resource.name),
                            value.unit,
                            shared.capacity,
                        );
                        shared.update(generation, |inner| {
                            inner.signals.insert(id);
                        });
                        id
                    });
                    // Fails only for a sample older than the newest, which is dropped.
                    let _ = shared.engine.append(id, &[t_ns], &[value.value]);
                }
                if failing {
                    failing = false;
                    set_problem(&shared, generation, &resource, None);
                }
            }
            Err(error) => {
                if !failing {
                    failing = true;
                    for &id in ids.values() {
                        let _ = shared.engine.append(id, &[t_ns], &[f64::NAN]);
                    }
                    set_problem(&shared, generation, &resource, Some(error.to_string()));
                }
                tokio::time::sleep(AFTER_A_FAILURE).await;
            }
        }
    }
}

fn set_problem(shared: &Shared, generation: u64, resource: &ResourceName, problem: Option<String>) {
    shared.update(generation, |inner| {
        if let Some(shown) = inner
            .status
            .resources
            .iter_mut()
            .find(|r| r.api == resource.api && r.name == resource.name)
        {
            shown.problem = problem;
        }
    });
}

fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_nanos()).ok())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(api: &str, name: &str) -> ResourceName {
        ResourceName {
            api: api.to_owned(),
            name: name.to_owned(),
        }
    }

    #[test]
    fn described_should_put_components_before_services() {
        let shown = described(
            &[
                name("rdk:service:motion", "builtin"),
                name("rdk:component:motor", "left"),
            ],
            &[],
        );

        let names: Vec<&str> = shown.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["left", "builtin"]);
    }

    #[test]
    fn described_should_order_components_by_kind_then_name() {
        let shown = described(
            &[
                name("rdk:component:sensor", "a"),
                name("rdk:component:motor", "b"),
                name("rdk:component:motor", "a"),
            ],
            &[],
        );

        let names: Vec<(&str, &str)> = shown
            .iter()
            .map(|r| (r.api.as_str(), r.name.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("rdk:component:motor", "a"),
                ("rdk:component:motor", "b"),
                ("rdk:component:sensor", "a")
            ]
        );
    }

    #[test]
    fn described_should_say_which_resources_are_plotted() {
        let shown = described(
            &[
                name("rdk:component:camera", "cam"),
                name("rdk:component:motor", "m"),
            ],
            &[],
        );

        let plotted: Vec<bool> = shown.iter().map(|r| r.plotted).collect();
        assert_eq!(plotted, [false, true]);
    }

    #[test]
    fn described_should_keep_a_known_problem() {
        let before = [Resource {
            api: "rdk:component:motor".to_owned(),
            name: "m".to_owned(),
            plotted: true,
            problem: Some("driver fault".to_owned()),
        }];

        let shown = described(&[name("rdk:component:motor", "m")], &before);

        assert_eq!(shown[0].problem.as_deref(), Some("driver fault"));
    }

    #[test]
    fn new_should_size_history_from_the_read_rate() {
        let connector = Connector::new(Arc::new(Engine::new(1)), Duration::from_secs(10));

        assert_eq!(connector.shared.capacity, 500);
    }

    #[test]
    fn status_should_be_idle_before_connecting() {
        let connector = Connector::new(Arc::new(Engine::new(1)), Duration::from_secs(1));

        assert_eq!(connector.status(), Status::idle());
    }
}
