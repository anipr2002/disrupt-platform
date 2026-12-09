//! A ROS bridge started from the app, so a person with ROS somewhere they can reach and
//! no bridge running can press one button and be looking at their topics.
//!
//! Every way there is to start one is offered, not one chosen for the person:
//!
//! 1. **The ROS installed here** ([`native`]): each distribution under `/opt/ros`, ROS
//!    in conda environments (RoboStack), and the environment Disrupt was started in when
//!    it has a workspace sourced. One without the bridge's package says the command that
//!    installs it.
//! 2. **Docker** ([`docker`]), on each of Docker's contexts: beside a container already
//!    running ROS, on its network, so the bridge sees that container's topics (which on
//!    a Mac a container on its own cannot); or in a new container of a distribution the
//!    person chooses. A context on another computer, reached over `ssh://`, offers the
//!    same there: that is how a robot's computer is reached, with the person's own SSH
//!    setup, and Disrupt keeps no keys.
//!
//! How each runs is in [`way`]. A bridge started here listens on loopback only, a
//! remote one on its computer's loopback with `ssh -L` carrying it here, so starting one
//! never offers the robot's topics to a network. It runs under `sh`, which stops it with
//! SIGTERM as soon as this app's end of its standard input closes, as `disrupt_machine`
//! runs viam-server: so a bridge started here never outlives the app, however the app
//! ends. `ros2 launch` and `roslaunch` stop their nodes on SIGTERM; Docker's client
//! passes it to the container, which is removed once stopped.
//!
//! It is ready when it says it is listening (each bridge prints a line saying so), not
//! when its port first takes a connection: Docker's forwarding takes connections before
//! anything listens behind it.
//!
//! Docker's contexts are asked in the background and the answer kept for a while,
//! since a remote one can take seconds; what is installed here is looked at each time.

pub mod docker;
pub mod native;
pub mod way;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::Notify;

pub use docker::{DockerHost, Network, Reach, RosContainer, Ssh};
pub use native::{RosInstall, RosVersion, Setup, find_ros, sourced, usual_roots};
pub use way::{
    DockerWay, Group, Line, Offer, Place, Survey, Way, choose, command, container, dockerfile,
    image, offers, package, tunnel,
};

use crate::live::Protocol;
use crate::sources::lock;

/// How many of a bridge's last lines are kept, to say why it stopped.
pub const LOG_LINES: usize = 40;
/// How long a bridge has to say it is listening once started, building aside.
pub const READY_WITHIN: Duration = Duration::from_secs(90);
/// How long a tunnel to a remote bridge has to carry its port here.
pub const TUNNEL_WITHIN: Duration = Duration::from_secs(20);
/// How long what Docker's contexts said is kept before they are asked again.
pub const DOCKER_KEPT: Duration = Duration::from_secs(20);
/// How many ports past the usual one are tried when it is taken.
const PORTS_TRIED: u16 = 20;

/// What this computer has to start a bridge with, looked at each time it is asked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    /// The ROS installs here, preferred first.
    pub ros: Vec<RosInstall>,
    /// Docker's client, when installed.
    pub docker: Option<PathBuf>,
    /// Whether this is Linux, where a container can share the host's network.
    pub linux: bool,
}

/// Docker's client: the first `docker` on the `PATH` or where Docker Desktop, OrbStack
/// and Homebrew put it, since an app opened from the Finder gets a short `PATH`.
pub fn find_docker() -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    std::env::split_paths(&path)
        .chain(
            [
                "/usr/local/bin",
                "/opt/homebrew/bin",
                "/usr/bin",
                "/Applications/Docker.app/Contents/Resources/bin",
            ]
            .into_iter()
            .map(PathBuf::from),
        )
        .chain(home.map(|home| home.join(".orbstack").join("bin")))
        .map(|dir| dir.join("docker"))
        .find(|candidate| candidate.is_file())
}

/// What this computer has, looked for where it usually is: ROS where [`usual_roots`]
/// says, or in the folders `DISRUPT_ROS` lists (separated as `PATH` is), with the
/// environment Disrupt was started in; Docker where [`find_docker`] looks, or at
/// `DISRUPT_DOCKER`, which set empty means none.
pub fn look() -> Found {
    let started_in = sourced(
        std::env::var("ROS_DISTRO").ok().as_deref(),
        std::env::var_os("AMENT_PREFIX_PATH").as_deref(),
        std::env::var_os("CMAKE_PREFIX_PATH").as_deref(),
    );
    look_with(
        std::env::var_os("DISRUPT_ROS"),
        std::env::var_os("DISRUPT_DOCKER"),
        std::env::var("ROS_DISTRO").ok().as_deref(),
        started_in,
    )
}

fn look_with(
    roots: Option<std::ffi::OsString>,
    docker: Option<std::ffi::OsString>,
    ros_distro: Option<&str>,
    started_in: Option<RosInstall>,
) -> Found {
    // Told where to look, it looks only there: so tests see only their own.
    let (roots, started_in) = match roots {
        Some(listed) => (std::env::split_paths(&listed).collect(), None),
        None => (
            usual_roots(std::env::var_os("HOME").map(PathBuf::from).as_deref()),
            started_in,
        ),
    };
    let docker = match docker {
        Some(path) if path.is_empty() => None,
        Some(path) => Some(PathBuf::from(path)),
        None => find_docker(),
    };
    Found {
        ros: find_ros(&roots, ros_distro, started_in),
        docker,
        linux: cfg!(target_os = "linux"),
    }
}

/// Whether a bridge's line says it is listening: foxglove_bridge's "Server listening
/// on port", the Foxglove SDK's "Started server on", rosbridge's "WebSocket server
/// started".
pub fn says_ready(line: &str) -> bool {
    line.contains("Server listening on port")
        || line.contains("Started server on")
        || line.contains("WebSocket server started")
}

/// The first port from `first` on that nothing on this computer's loopback holds.
pub fn free_port(first: u16) -> Option<u16> {
    (0..PORTS_TRIED)
        .filter_map(|step| first.checked_add(step))
        .find(|port| std::net::TcpListener::bind(("127.0.0.1", *port)).is_ok())
}

/// How a bridge started here stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchState {
    /// None started, or the last one was stopped.
    Idle,
    /// Its container's image is being built, the first time only.
    Building,
    /// Started, not yet listening.
    Starting,
    /// Listening, and the app connected to it.
    Running,
    /// It could not be started, or stopped by itself.
    Failed,
}

impl LaunchState {
    /// Its name on the data link.
    pub fn name(self) -> &'static str {
        match self {
            LaunchState::Idle => "idle",
            LaunchState::Building => "building",
            LaunchState::Starting => "starting",
            LaunchState::Running => "running",
            LaunchState::Failed => "failed",
        }
    }
}

/// Every way one kind of bridge could be started, and the one a single press takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KindOffers {
    /// The bridge.
    pub kind: Protocol,
    /// How a press with no way named would run it (`ROS 2 Jazzy`), or why it cannot.
    pub way: Result<String, String>,
    /// Every way, grouped by where.
    pub groups: Vec<Group>,
}

/// How the bridge started here stands, and what starting one would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchStatus {
    /// Where it is.
    pub state: LaunchState,
    /// Which bridge, once one was started.
    pub kind: Option<Protocol>,
    /// How it runs, once one was started.
    pub way: Option<String>,
    /// The way it was started by ([`Offer::id`]), once one was started.
    pub way_id: Option<String>,
    /// Its address, once its port is chosen.
    pub url: Option<String>,
    /// Why it failed, when it did.
    pub problem: Option<String>,
    /// Its last lines, oldest first.
    pub log: Vec<String>,
    /// What starting each kind would do.
    pub offers: Vec<KindOffers>,
    /// Whether Docker's contexts are being asked now.
    pub looking: bool,
}

/// Where to look for what runs a bridge; the usual places unless a test says.
pub type Probe = Arc<dyn Fn() -> Found + Send + Sync>;

/// What Docker's contexts last said.
#[derive(Default)]
struct Hosts {
    /// The client they were asked through.
    client: Option<PathBuf>,
    list: Vec<DockerHost>,
    at: Option<Instant>,
    looking: bool,
}

/// The bridge started from here: one at a time, as the app shows one source.
pub struct Launcher {
    probe: Probe,
    inner: Arc<Mutex<Inner>>,
    hosts: Arc<Mutex<Hosts>>,
}

struct Inner {
    /// Counts starts and stops, so a task of a bridge since stopped changes nothing.
    generation: u64,
    state: LaunchState,
    kind: Option<Protocol>,
    way: Option<String>,
    way_id: Option<String>,
    url: Option<String>,
    problem: Option<String>,
    log: VecDeque<String>,
    /// Closing it stops the bridge.
    stop: Option<ChildStdin>,
    /// Closing it stops the tunnel to a remote bridge.
    tunnel: Option<ChildStdin>,
    /// The container to remove once stopped, if it runs in one: client, context, name.
    container: Option<(PathBuf, String, String)>,
}

impl Inner {
    fn line(&mut self, text: &str) {
        if self.log.len() == LOG_LINES {
            self.log.pop_front();
        }
        self.log.push_back(text.to_owned());
    }

    fn fail(&mut self, problem: String) {
        self.state = LaunchState::Failed;
        self.problem = Some(problem);
        self.stop = None;
        self.tunnel = None;
    }

    /// The last line it printed, to say why it stopped.
    fn last_words(&self) -> String {
        self.log
            .iter()
            .rev()
            .find(|line| !line.trim().is_empty())
            .map_or_else(String::new, |line| format!(": {}", line.trim()))
    }
}

impl Default for Launcher {
    fn default() -> Self {
        Self::new(Arc::new(look))
    }
}

impl Launcher {
    /// A launcher that looks for ROS and Docker with `probe`.
    pub fn new(probe: Probe) -> Self {
        Self {
            probe,
            inner: Arc::new(Mutex::new(Inner {
                generation: 0,
                state: LaunchState::Idle,
                kind: None,
                way: None,
                way_id: None,
                url: None,
                problem: None,
                log: VecDeque::new(),
                stop: None,
                tunnel: None,
                container: None,
            })),
            hosts: Arc::new(Mutex::new(Hosts::default())),
        }
    }

    /// What is here now, with what Docker's contexts last said.
    fn survey(&self) -> Survey {
        let found = (self.probe)();
        let hosts = lock(&self.hosts);
        let current = hosts.client == found.docker && hosts.at.is_some();
        Survey {
            ros: found.ros,
            docker: found.docker,
            hosts: if current {
                hosts.list.clone()
            } else {
                Vec::new()
            },
            asked: current,
            linux: found.linux,
        }
    }

    /// Asks Docker's contexts again, in the background, unless it is asking already or
    /// asked a moment ago (or `now`, unless asking already).
    fn refresh(&self, now: bool) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let found = (self.probe)();
        {
            let mut hosts = lock(&self.hosts);
            let fresh = hosts.client == found.docker
                && hosts.at.is_some_and(|at| at.elapsed() < DOCKER_KEPT);
            if hosts.looking || (fresh && !now) {
                return;
            }
            hosts.looking = true;
        }
        let hosts = Arc::clone(&self.hosts);
        runtime.spawn(async move {
            let list = match &found.docker {
                Some(client) => docker::survey(client.clone(), found.linux).await,
                None => Vec::new(),
            };
            let mut kept = lock(&hosts);
            kept.client = found.docker;
            kept.list = list;
            kept.at = Some(Instant::now());
            kept.looking = false;
        });
    }

    /// How it stands, and what starting each kind would do. Docker's contexts are asked
    /// again in the background when what they said is old.
    pub fn status(&self) -> LaunchStatus {
        self.refresh(false);
        let survey = self.survey();
        let offers = [Protocol::Foxglove, Protocol::Rosbridge]
            .into_iter()
            .map(|kind| KindOffers {
                kind,
                way: choose(kind, &survey, None, None).map(|way| way.title()),
                groups: offers(kind, &survey),
            })
            .collect();
        let looking = lock(&self.hosts).looking;
        let inner = lock(&self.inner);
        LaunchStatus {
            state: inner.state,
            kind: inner.kind,
            way: inner.way.clone(),
            way_id: inner.way_id.clone(),
            url: inner.url.clone(),
            problem: inner.problem.clone(),
            log: inner.log.iter().cloned().collect(),
            offers,
            looking,
        }
    }

    /// Asks Docker's contexts again now, and answers once they have all said.
    pub async fn look_again(&self) -> LaunchStatus {
        self.refresh(true);
        for _ in 0..((docker::ANSWER_WITHIN.as_millis() / 50) + 40) {
            if !lock(&self.hosts).looking {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        self.status()
    }

    /// Starts `kind` the way `way` names (its [`Offer::id`]; with no id, the first way
    /// that can), in `distro` for a new container, stopping any bridge started before,
    /// and calls `ready` with its address once it listens. Answers at once, with it
    /// building or starting; an error says why it cannot be started that way at all.
    pub fn start(
        &self,
        kind: Protocol,
        way: Option<&str>,
        distro: Option<&str>,
        ready: impl FnOnce(String) + Send + 'static,
    ) -> Result<LaunchStatus, String> {
        let survey = self.survey();
        let chosen = choose(kind, &survey, way, distro)?;
        let port = free_port(kind.default_port()).ok_or_else(|| {
            format!(
                "Ports {} to {} are all taken on this computer",
                kind.default_port(),
                kind.default_port().saturating_add(PORTS_TRIED - 1)
            )
        })?;
        let url = format!("ws://localhost:{port}");
        let generation = {
            let mut inner = lock(&self.inner);
            stop_locked(&mut inner);
            inner.generation += 1;
            inner.state = LaunchState::Starting;
            inner.kind = Some(kind);
            inner.way = Some(chosen.title());
            inner.way_id = Some(match way {
                Some(id) => id.to_owned(),
                None => way_id(&chosen),
            });
            inner.url = Some(url.clone());
            inner.problem = None;
            inner.log.clear();
            inner.generation
        };
        let inner = Arc::clone(&self.inner);
        tokio::spawn(run(inner, generation, kind, chosen, port, url, ready));
        Ok(self.status())
    }

    /// Stops the bridge started here, if one runs.
    pub fn stop(&self) -> LaunchStatus {
        {
            let mut inner = lock(&self.inner);
            stop_locked(&mut inner);
            inner.generation += 1;
            inner.state = LaunchState::Idle;
            inner.problem = None;
        }
        self.status()
    }
}

/// The id of the offer `way` is, for one chosen without an id.
fn way_id(way: &Way) -> String {
    match way {
        Way::Ros(install) => match install.setup {
            Setup::Sourced => "ros:sourced".to_owned(),
            Setup::File(_) => format!("ros:{}", install.root.display()),
        },
        Way::Docker(docker) => match &docker.place {
            Place::Alone => format!("docker:{}:new", docker.context),
            Place::Beside(container) => {
                format!("docker:{}:beside:{}", docker.context, container.name)
            }
        },
    }
}

impl Drop for Launcher {
    fn drop(&mut self) {
        stop_locked(&mut lock(&self.inner));
    }
}

/// Stops whatever runs: its standard input and its tunnel's closed, and its container
/// removed in case Docker's client went before passing the signal on.
fn stop_locked(inner: &mut Inner) {
    inner.stop = None;
    inner.tunnel = None;
    if let Some((docker, context, name)) = inner.container.take() {
        remove_container(&docker, &context, &name);
    }
}

/// Removes the container `name`, waiting for nobody: the app may be on its way out.
fn remove_container(docker: &Path, context: &str, name: &str) {
    let _ = std::process::Command::new(docker)
        .args(["--context", context, "rm", "-f", name])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

/// Whether `generation` is still the bridge asked for.
fn current(inner: &Mutex<Inner>, generation: u64) -> bool {
    lock(inner).generation == generation
}

fn fail_if_current(inner: &Mutex<Inner>, generation: u64, problem: String) {
    let mut locked = lock(inner);
    if locked.generation == generation {
        locked.fail(problem);
    }
}

/// Builds what it needs, starts the bridge, waits for it to listen, carries a remote
/// one here, and watches it stop.
async fn run(
    inner: Arc<Mutex<Inner>>,
    generation: u64,
    kind: Protocol,
    way: Way,
    port: u16,
    url: String,
    ready: impl FnOnce(String) + Send + 'static,
) {
    if let Way::Docker(docker) = &way {
        if let Err(problem) = prepare_docker(&inner, generation, docker).await {
            fail_if_current(&inner, generation, problem);
            return;
        }
        // One left behind by an app that died would hold the port and the name.
        let _ = Command::new(&docker.client)
            .args(["--context", &docker.context, "rm", "-f", &container(port)])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
    }
    if !current(&inner, generation) {
        return;
    }
    let line = command(kind, &way, port);
    let heard = Arc::new(Notify::new());
    let mut child = match spawn_supervised(&line, &inner, generation, Some(&heard)) {
        Ok(child) => child,
        Err(problem) => {
            fail_if_current(&inner, generation, problem);
            return;
        }
    };
    {
        let mut locked = lock(&inner);
        if locked.generation != generation {
            return;
        }
        locked.stop = child.stdin.take();
        if let Way::Docker(docker) = &way {
            locked.container = Some((
                docker.client.clone(),
                docker.context.clone(),
                container(port),
            ));
        }
    }

    let name = package(kind);
    tokio::select! {
        () = heard.notified() => {}
        exited = child.wait() => {
            let mut locked = lock(&inner);
            if locked.generation == generation {
                let words = locked.last_words();
                let how = exited.map_or_else(|e| e.to_string(), |status| status.to_string());
                locked.fail(format!("{name} stopped before it listened ({how}){words}"));
            }
            return;
        }
        () = tokio::time::sleep(READY_WITHIN) => {
            let mut locked = lock(&inner);
            if locked.generation == generation {
                let words = locked.last_words();
                stop_locked(&mut locked);
                locked.fail(format!(
                    "{name} did not say it was listening within {} s{words}",
                    READY_WITHIN.as_secs()
                ));
            }
            return;
        }
    }

    // A remote bridge listens on its own computer's loopback: carried here by SSH.
    let mut tunnelled: Option<(Child, String)> = None;
    if let Way::Docker(DockerWay {
        reach: Reach::Tunnel(ssh),
        ..
    }) = &way
    {
        match carry(&inner, generation, ssh, port).await {
            Ok(child) => tunnelled = Some((child, ssh.destination.clone())),
            Err(problem) => {
                let mut locked = lock(&inner);
                if locked.generation == generation {
                    stop_locked(&mut locked);
                    locked.fail(problem);
                }
                return;
            }
        }
    }
    {
        let mut locked = lock(&inner);
        if locked.generation != generation {
            return;
        }
        locked.state = LaunchState::Running;
    }
    ready(url);

    let ended = match &mut tunnelled {
        Some((tunnel, destination)) => tokio::select! {
            exited = child.wait() => Ended::Bridge(exited),
            exited = tunnel.wait() => Ended::Tunnel(exited, destination.clone()),
        },
        None => Ended::Bridge(child.wait().await),
    };
    let mut locked = lock(&inner);
    if locked.generation == generation {
        let words = locked.last_words();
        let problem = match ended {
            Ended::Bridge(exited) => {
                let how = exited.map_or_else(|e| e.to_string(), |status| status.to_string());
                locked.container = None;
                format!("{name} stopped by itself ({how}){words}")
            }
            Ended::Tunnel(exited, destination) => {
                let how = exited.map_or_else(|e| e.to_string(), |status| status.to_string());
                stop_locked(&mut locked);
                format!("The connection to {destination} closed ({how}){words}")
            }
        };
        locked.fail(problem);
    }
}

/// What ended a bridge that was running.
enum Ended {
    Bridge(std::io::Result<std::process::ExitStatus>),
    Tunnel(std::io::Result<std::process::ExitStatus>, String),
}

/// Starts `ssh -L` carrying the remote bridge's `port` to the same port here, and
/// answers once this computer's end takes connections.
async fn carry(
    inner: &Arc<Mutex<Inner>>,
    generation: u64,
    ssh: &Ssh,
    port: u16,
) -> Result<Child, String> {
    let line = tunnel(ssh, port, port);
    let mut child = spawn_supervised(&line, inner, generation, None)?;
    {
        let mut locked = lock(inner);
        if locked.generation != generation {
            return Err("stopped".to_owned());
        }
        locked.tunnel = child.stdin.take();
    }
    let started = Instant::now();
    while started.elapsed() < TUNNEL_WITHIN {
        if let Ok(Some(status)) = child.try_wait() {
            let words = lock(inner).last_words();
            return Err(format!(
                "Could not carry the bridge here from {} ({status}){words}",
                ssh.destination
            ));
        }
        if tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .is_ok()
        {
            return Ok(child);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Err(format!(
        "Could not carry the bridge here from {} within {} s",
        ssh.destination,
        TUNNEL_WITHIN.as_secs()
    ))
}

/// Starts `sh` running `line`, stopping it with SIGTERM once its standard input
/// closes; every line it prints goes to the log, and a line saying it listens wakes
/// `heard`.
const SUPERVISE: &str = r#"
exec 3<&0
"$@" 3<&- </dev/null &
pid=$!
{ read -r _ <&3; kill -TERM "$pid"; } >/dev/null 2>&1 &
exec 3<&-
wait "$pid"
"#;

fn spawn_supervised(
    line: &Line,
    inner: &Arc<Mutex<Inner>>,
    generation: u64,
    heard: Option<&Arc<Notify>>,
) -> Result<Child, String> {
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(SUPERVISE)
        .arg("sh")
        .arg(&line.program)
        .args(&line.args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("could not start {}: {e}", line.program.display()))?;
    for output in [
        child
            .stdout
            .take()
            .map(|out| Box::new(out) as Box<dyn AsyncRead + Send + Unpin>),
        child
            .stderr
            .take()
            .map(|err| Box::new(err) as Box<dyn AsyncRead + Send + Unpin>),
    ]
    .into_iter()
    .flatten()
    {
        let inner = Arc::clone(inner);
        let heard = heard.cloned();
        tokio::spawn(async move {
            let mut lines = BufReader::new(output).lines();
            while let Ok(Some(text)) = lines.next_line().await {
                let mut locked = lock(&inner);
                if locked.generation != generation {
                    return;
                }
                locked.line(&text);
                if let Some(heard) = &heard
                    && says_ready(&text)
                {
                    heard.notify_one();
                }
            }
        });
    }
    Ok(child)
}

/// Makes sure the context's engine answers and the bridge's image is there, building
/// it the first time, with its output in the log.
async fn prepare_docker(
    inner: &Arc<Mutex<Inner>>,
    generation: u64,
    way: &DockerWay,
) -> Result<(), String> {
    let docker = &way.client;
    let context = way.context.as_str();
    let info = Command::new(docker)
        .args([
            "--context",
            context,
            "info",
            "--format",
            "{{.ServerVersion}}",
        ])
        .stdin(Stdio::null())
        .output()
        .await
        .map_err(|e| format!("could not run {}: {e}", docker.display()))?;
    if !info.status.success() {
        return Err(match way.reach {
            Reach::Loopback => "Docker is installed but not running: start Docker Desktop or OrbStack and try again".to_owned(),
            Reach::Tunnel(ref ssh) => format!("Docker on {} did not answer", ssh.destination),
        });
    }
    let tag = image(&way.distro);
    let there = Command::new(docker)
        .args(["--context", context, "image", "inspect", &tag])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await
        .is_ok_and(|status| status.success());
    if there {
        return Ok(());
    }
    {
        let mut locked = lock(inner);
        if locked.generation != generation {
            return Ok(());
        }
        locked.state = LaunchState::Building;
    }
    let mut build = Command::new(docker)
        .args([
            "--context",
            context,
            "build",
            "--progress",
            "plain",
            "-t",
            &tag,
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("could not build {tag}: {e}"))?;
    if let Some(mut input) = build.stdin.take() {
        input
            .write_all(dockerfile(&way.distro).as_bytes())
            .await
            .map_err(|e| format!("could not build {tag}: {e}"))?;
    }
    let mut readers = Vec::new();
    for output in [
        build
            .stdout
            .take()
            .map(|out| Box::new(out) as Box<dyn AsyncRead + Send + Unpin>),
        build
            .stderr
            .take()
            .map(|err| Box::new(err) as Box<dyn AsyncRead + Send + Unpin>),
    ]
    .into_iter()
    .flatten()
    {
        let inner = Arc::clone(inner);
        readers.push(tokio::spawn(async move {
            let mut lines = BufReader::new(output).lines();
            while let Ok(Some(text)) = lines.next_line().await {
                let mut locked = lock(&inner);
                if locked.generation == generation {
                    locked.line(&text);
                }
            }
        }));
    }
    let status = build
        .wait()
        .await
        .map_err(|e| format!("could not build {tag}: {e}"))?;
    for reader in readers {
        let _ = reader.await;
    }
    if status.success() {
        let mut locked = lock(inner);
        if locked.generation == generation {
            locked.state = LaunchState::Starting;
        }
        Ok(())
    } else {
        let words = lock(inner).last_words();
        Err(format!("Building {tag} failed{words}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn install(root: &Path, distro: &str, packages: &[&str]) -> PathBuf {
        let dir = root.join(distro);
        std::fs::create_dir_all(&dir).expect("made");
        std::fs::write(dir.join("setup.bash"), "").expect("written");
        for package in packages {
            std::fs::create_dir_all(dir.join("share").join(package)).expect("made");
        }
        dir
    }

    #[test]
    fn look_should_take_the_folders_and_docker_it_is_told_and_none_when_told_empty() {
        let root = tempfile::tempdir().expect("made");
        install(root.path(), "jazzy", &[]);
        let found = look_with(
            Some(root.path().as_os_str().to_owned()),
            Some("/somewhere/docker".into()),
            None,
            None,
        );
        assert_eq!(found.ros.len(), 1);
        assert_eq!(found.docker, Some(PathBuf::from("/somewhere/docker")));
        let none = look_with(
            Some(root.path().as_os_str().to_owned()),
            Some("".into()),
            None,
            None,
        );
        assert_eq!(none.docker, None);
    }

    #[test]
    fn says_ready_should_hear_each_bridge_say_it_listens() {
        assert!(says_ready(
            "[INFO] [foxglove_bridge]: Server listening on port 8765"
        ));
        assert!(says_ready("Started server on 127.0.0.1:8765"));
        assert!(says_ready(
            "[INFO] [rosbridge_websocket]: Rosbridge WebSocket server started on port 9090"
        ));
        assert!(!says_ready(
            "[INFO] [launch]: All log files can be found below"
        ));
    }

    #[test]
    fn free_port_should_pass_over_a_port_taken() {
        let taken = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("bound");
        let port = taken.local_addr().expect("address").port();
        let free = free_port(port).expect("a free port");
        assert_ne!(free, port);
        assert!(free > port);
    }

    /// A ROS 2 install whose `ros2` says it listens and then waits, as the real one does.
    fn fake_ros(root: &Path, says: &str) {
        let dir = install(root, "jazzy", &["foxglove_bridge", "rosbridge_server"]);
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).expect("made");
        let ros2 = bin.join("ros2");
        std::fs::write(
            &ros2,
            // Waits in a loop of its own rather than as `sleep`, so it keeps the root's path
            // in its command line and is found by it.
            format!(
                "#!/bin/sh\necho \"launching $*\"\necho \"{says}\"\nwhile :; do sleep 1; done\n"
            ),
        )
        .expect("written");
        chmod(&ros2);
        std::fs::write(
            dir.join("setup.bash"),
            format!("export PATH=\"{}:$PATH\"\n", bin.display()),
        )
        .expect("written");
    }

    fn chmod(path: &Path) {
        let made = std::process::Command::new("chmod")
            .args(["+x", &path.display().to_string()])
            .status()
            .expect("chmod");
        assert!(made.success());
    }

    fn launcher_with(root: &Path, docker: Option<PathBuf>) -> Launcher {
        let roots = vec![root.to_owned()];
        Launcher::new(Arc::new(move || Found {
            ros: find_ros(&roots, None, None),
            docker: docker.clone(),
            linux: true,
        }))
    }

    fn launcher_on(root: &Path) -> Launcher {
        launcher_with(root, None)
    }

    async fn until(launcher: &Launcher, state: LaunchState) -> LaunchStatus {
        for _ in 0..200 {
            let status = launcher.status();
            if status.state == state {
                return status;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("never {state:?}: {:?}", launcher.status());
    }

    fn alive(pid: &str) -> bool {
        std::process::Command::new("kill")
            .args(["-0", pid])
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    }

    fn sleeper_pids(marker: &str) -> Vec<String> {
        let out = std::process::Command::new("pgrep")
            .args(["-f", marker])
            .output()
            .expect("pgrep");
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::to_owned)
            .collect()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn start_should_run_the_bridge_under_ros_and_connect_once_it_listens() {
        let root = tempfile::tempdir().expect("made");
        fake_ros(root.path(), "Server listening on port 8765");
        let launcher = launcher_on(root.path());
        let (sent, connected) = tokio::sync::oneshot::channel();
        let started = launcher
            .start(Protocol::Foxglove, None, None, move |url| {
                let _ = sent.send(url);
            })
            .expect("started");
        assert_eq!(started.state, LaunchState::Starting);
        assert_eq!(started.way.as_deref(), Some("ROS 2 Jazzy"));
        assert_eq!(
            started.way_id,
            Some(format!("ros:{}", root.path().join("jazzy").display()))
        );
        let url = tokio::time::timeout(Duration::from_secs(5), connected)
            .await
            .expect("in time")
            .expect("sent");
        assert_eq!(Some(url.clone()), started.url);
        assert!(url.starts_with("ws://localhost:"));
        let running = until(&launcher, LaunchState::Running).await;
        assert!(
            running.log.iter().any(|line| line
                .contains("launching launch foxglove_bridge foxglove_bridge_launch.xml port:=")),
            "{:?}",
            running.log
        );
        launcher.stop();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn stop_should_end_the_bridge_process() {
        let root = tempfile::tempdir().expect("made");
        fake_ros(root.path(), "Server listening on port 8765");
        let launcher = launcher_on(root.path());
        launcher
            .start(Protocol::Foxglove, None, None, |_| {})
            .expect("started");
        until(&launcher, LaunchState::Running).await;
        let marker = root.path().display().to_string();
        // The supervisor and the fake bridge both name the root in their command lines.
        let before: Vec<String> = sleeper_pids(&marker);
        assert!(!before.is_empty(), "the bridge's supervisor should run");
        let stopped = launcher.stop();
        assert_eq!(stopped.state, LaunchState::Idle);
        for _ in 0..100 {
            if before.iter().all(|pid| !alive(pid)) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the bridge outlived its stop");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn start_should_fail_saying_the_last_line_when_the_bridge_stops_before_listening() {
        let root = tempfile::tempdir().expect("made");
        // A setup file that puts no `ros2` on the PATH, as a broken install's does.
        install(root.path(), "jazzy", &["foxglove_bridge"]);
        let launcher = launcher_on(root.path());
        launcher
            .start(Protocol::Foxglove, None, None, |_| {})
            .expect("started");
        let failed = until(&launcher, LaunchState::Failed).await;
        let problem = failed.problem.expect("a problem");
        assert!(
            problem.starts_with("foxglove_bridge stopped before it listened"),
            "{problem}"
        );
        assert!(problem.ends_with("ros2: not found"), "{problem}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn start_should_refuse_a_way_that_lacks_the_bridge() {
        let root = tempfile::tempdir().expect("made");
        let dir = install(root.path(), "jazzy", &[]);
        let launcher = launcher_on(root.path());
        let refused = launcher
            .start(
                Protocol::Foxglove,
                Some(&format!("ros:{}", dir.display())),
                None,
                |_| {},
            )
            .expect_err("refused");
        assert_eq!(refused, "foxglove_bridge is not installed in ROS 2 Jazzy");
        assert_eq!(launcher.status().state, LaunchState::Idle);
    }

    #[test]
    fn status_should_offer_each_kind_with_every_way_and_the_one_a_press_takes() {
        let root = tempfile::tempdir().expect("made");
        install(root.path(), "jazzy", &["foxglove_bridge"]);
        let status = launcher_on(root.path()).status();
        assert_eq!(status.state, LaunchState::Idle);
        assert_eq!(status.offers.len(), 2);
        assert_eq!(status.offers[0].kind, Protocol::Foxglove);
        assert_eq!(status.offers[0].way, Ok("ROS 2 Jazzy".to_owned()));
        assert_eq!(status.offers[0].groups[0].ways[0].title, "ROS 2 Jazzy");
        assert!(status.offers[1].way.is_err());
        assert_eq!(
            status.offers[1].groups[0].ways[0].cannot.as_deref(),
            Some("rosbridge_server is not installed in it")
        );
    }

    /// A Docker client that answers the survey as a Mac's OrbStack with one container
    /// running ROS on its own network, and runs any container as a fake bridge that says
    /// it listens, writing each command it is given to `calls`.
    fn fake_docker(dir: &Path) -> PathBuf {
        let path = dir.join("docker");
        let calls = dir.join("calls");
        std::fs::write(
            &path,
            format!(
                r#"#!/bin/sh
echo "$*" >> "{calls}"
if [ "$1" = context ]; then
  echo '{{"Current":true,"DockerEndpoint":"unix:///run/docker.sock","Name":"here"}}'
  exit 0
fi
case "$3" in
  info) echo '{{"ServerVersion":"27.0","OSType":"linux","OperatingSystem":"OrbStack","Name":"orbstack"}}' ;;
  ps) echo abc123 ;;
  inspect) echo '[{{"Name":"/talker","State":{{"Running":true}},"Config":{{"Image":"ros:jazzy","Env":["ROS_DISTRO=jazzy","ROS_DOMAIN_ID=4"]}},"HostConfig":{{"NetworkMode":"demo"}},"NetworkSettings":{{"Networks":{{"demo":{{"IPAddress":"172.30.0.2"}}}}}}}}]' ;;
  image) [ "$4" = ls ] && echo jazzy; exit 0 ;;
  run) echo "Server listening on port 8765"; while :; do sleep 1; done ;;
esac
"#,
                calls = calls.display()
            ),
        )
        .expect("written");
        chmod(&path);
        path
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn look_again_should_offer_a_bridge_beside_each_container_running_ros() {
        let root = tempfile::tempdir().expect("made");
        let client = fake_docker(root.path());
        let launcher = launcher_with(root.path(), Some(client));
        let status = launcher.look_again().await;
        assert!(!status.looking);
        let groups = &status.offers[0].groups;
        assert_eq!(groups[1].title, "Docker, OrbStack");
        let ids: Vec<&str> = groups[1].ways.iter().map(|w| w.id.as_str()).collect();
        assert_eq!(ids, ["docker:here:beside:talker", "docker:here:new"]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn start_should_run_a_bridge_beside_a_container_on_its_network() {
        let root = tempfile::tempdir().expect("made");
        let client = fake_docker(root.path());
        let launcher = launcher_with(root.path(), Some(client));
        launcher.look_again().await;
        let started = launcher
            .start(
                Protocol::Foxglove,
                Some("docker:here:beside:talker"),
                None,
                |_| {},
            )
            .expect("started");
        assert_eq!(
            started.way.as_deref(),
            Some("Docker, ROS 2 Jazzy beside talker")
        );
        until(&launcher, LaunchState::Running).await;
        launcher.stop();
        let calls = std::fs::read_to_string(root.path().join("calls")).expect("read");
        let run = calls
            .lines()
            .find(|line| line.contains(" run "))
            .expect("a run");
        assert!(
            run.starts_with("--context here run --rm --init --name disrupt-bridge-"),
            "{run}"
        );
        assert!(run.contains("--network demo -p 127.0.0.1:"), "{run}");
        assert!(
            run.contains("-e ROS_DOMAIN_ID=4 disrupt-bridge:jazzy"),
            "{run}"
        );
        // Its image was there, so nothing was built.
        assert!(!calls.contains(" build "), "{calls}");
    }
}
