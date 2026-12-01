//! A ROS bridge started on this computer, so a person with ROS here and no bridge
//! running can press one button and be looking at their topics.
//!
//! Two ways to run one, tried in order:
//!
//! 1. **The ROS installed here.** Each `/opt/ros/<distro>` with a `setup.bash` is a
//!    ROS; the bridge runs under it when its package is installed there
//!    (`share/foxglove_bridge` or `share/rosbridge_server`). An app opened from the
//!    Finder or a desktop menu has no ROS sourced, so the setup file is sourced here.
//! 2. **Docker**, when no ROS here has the package. The bridge runs in a container of
//!    `ros:<distro>-ros-base` with both bridges added, built once and kept as
//!    `disrupt-bridge:<distro>`. On Linux it shares the host's network, so it joins the
//!    host's ROS 2 graph (DDS finds peers by multicast on the host's interfaces). Docker
//!    on a Mac runs containers in a virtual machine, so there the bridge sees only what
//!    runs in its own container, and the offer says so.
//!
//! A bridge started here listens on loopback only (Docker on a Mac forwards only
//! loopback to it), so starting one never offers the robot's topics to the network. It
//! runs under `sh`, which stops it with SIGTERM as soon as this app's end of its standard
//! input closes, as `disrupt_machine` runs viam-server: so a bridge started here never
//! outlives the app, however the app ends. `ros2 launch` and `roslaunch` stop their nodes
//! on SIGTERM; Docker's client passes it to the container, which is removed once stopped.
//!
//! It is ready when it says it is listening (each bridge prints a line saying so), not
//! when its port first takes a connection: Docker's forwarding takes connections before
//! anything listens behind it.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::Notify;

use crate::live::Protocol;
use crate::sources::lock;

/// How many of a bridge's last lines are kept, to say why it stopped.
pub const LOG_LINES: usize = 40;
/// How long a bridge has to say it is listening once started, building aside.
pub const READY_WITHIN: Duration = Duration::from_secs(90);
/// How many ports past the usual one are tried when it is taken.
const PORTS_TRIED: u16 = 20;
/// ROS 1 distributions by name, for an install whose files do not say.
const ROS1_DISTROS: [&str; 6] = ["noetic", "melodic", "lunar", "kinetic", "jade", "indigo"];
/// ROS 2 distributions, newest first: the one a container runs when nothing here says
/// which, and the order installs are preferred in.
const ROS2_DISTROS: [&str; 8] = [
    "rolling", "kilted", "jazzy", "iron", "humble", "galactic", "foxy", "eloquent",
];
/// The distribution a container runs when no ROS 2 is installed here to match.
const DOCKER_DISTRO: &str = "jazzy";

/// Which ROS an install is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RosVersion {
    /// ROS 1, launched with `roslaunch`.
    One,
    /// ROS 2, launched with `ros2 launch`.
    Two,
}

/// A ROS installed on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RosInstall {
    /// Its distribution, such as `jazzy` or `noetic`.
    pub distro: String,
    /// ROS 1 or ROS 2.
    pub version: RosVersion,
    /// The folder it is installed in, such as `/opt/ros/jazzy`.
    pub root: PathBuf,
}

impl RosInstall {
    /// Whether the package `name` is installed in it.
    fn has(&self, name: &str) -> bool {
        self.root.join("share").join(name).is_dir()
    }

    /// How a person names it: `ROS 2 Jazzy`.
    pub fn title(&self) -> String {
        let number = match self.version {
            RosVersion::One => 1,
            RosVersion::Two => 2,
        };
        format!("ROS {number} {}", capitalised(&self.distro))
    }
}

fn capitalised(word: &str) -> String {
    let mut letters = word.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// What this computer has to start a bridge with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    /// The ROS installs here, preferred first.
    pub ros: Vec<RosInstall>,
    /// Docker's client, when installed.
    pub docker: Option<PathBuf>,
    /// Whether this is Linux, where a container can share the host's network.
    pub linux: bool,
}

/// Every ROS installed under `roots` (each a folder like `/opt/ros`), preferred first:
/// the one `ROS_DISTRO` names, then ROS 2 before ROS 1, newest first.
pub fn find_ros(roots: &[PathBuf], ros_distro: Option<&str>) -> Vec<RosInstall> {
    let mut found: Vec<RosInstall> = roots
        .iter()
        .filter_map(|root| std::fs::read_dir(root).ok())
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|dir| dir.join("setup.bash").is_file())
        .filter_map(|dir| {
            let distro = dir.file_name()?.to_str()?.to_owned();
            let one = dir.join("_setup_util.py").is_file()
                || dir.join("share").join("catkin").is_dir()
                || ROS1_DISTROS.contains(&distro.as_str());
            Some(RosInstall {
                distro,
                version: if one {
                    RosVersion::One
                } else {
                    RosVersion::Two
                },
                root: dir,
            })
        })
        .collect();
    let rank = |install: &RosInstall| {
        let named = Some(install.distro.as_str()) != ros_distro;
        let order = match install.version {
            RosVersion::Two => ROS2_DISTROS
                .iter()
                .position(|d| *d == install.distro)
                .unwrap_or(ROS2_DISTROS.len()),
            RosVersion::One => {
                ROS2_DISTROS.len()
                    + 1
                    + ROS1_DISTROS
                        .iter()
                        .position(|d| *d == install.distro)
                        .unwrap_or(ROS1_DISTROS.len())
            }
        };
        (named, order, install.distro.clone())
    };
    found.sort_by_key(rank);
    found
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

/// What this computer has, looked for where it usually is: ROS under `/opt/ros`, or
/// the folders `DISRUPT_ROS` lists (separated as `PATH` is); Docker where
/// [`find_docker`] looks, or at `DISRUPT_DOCKER`, which set empty means none.
pub fn look() -> Found {
    look_with(
        std::env::var_os("DISRUPT_ROS"),
        std::env::var_os("DISRUPT_DOCKER"),
        std::env::var("ROS_DISTRO").ok().as_deref(),
    )
}

fn look_with(
    roots: Option<std::ffi::OsString>,
    docker: Option<std::ffi::OsString>,
    ros_distro: Option<&str>,
) -> Found {
    let roots: Vec<PathBuf> = match roots {
        Some(listed) => std::env::split_paths(&listed).collect(),
        None => vec![PathBuf::from("/opt/ros")],
    };
    let docker = match docker {
        Some(path) if path.is_empty() => None,
        Some(path) => Some(PathBuf::from(path)),
        None => find_docker(),
    };
    Found {
        ros: find_ros(&roots, ros_distro),
        docker,
        linux: cfg!(target_os = "linux"),
    }
}

/// The ROS package a bridge is.
pub fn package(kind: Protocol) -> &'static str {
    match kind {
        Protocol::Foxglove => "foxglove_bridge",
        Protocol::Rosbridge => "rosbridge_server",
    }
}

/// How a bridge would be run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Way {
    /// Under the ROS installed here.
    Ros(RosInstall),
    /// In a container.
    Docker {
        /// Docker's client.
        docker: PathBuf,
        /// The ROS 2 distribution the container runs.
        distro: String,
        /// Whether it shares the host's network (Linux), or has its port forwarded.
        host_network: bool,
    },
}

impl Way {
    /// How it is said to the person: `ROS 2 Jazzy` or `Docker, ROS 2 Jazzy`.
    pub fn title(&self) -> String {
        match self {
            Way::Ros(install) => install.title(),
            Way::Docker { distro, .. } => format!("Docker, ROS 2 {}", capitalised(distro)),
        }
    }

    /// What the person should know before starting it this way, if anything.
    pub fn caveat(&self) -> Option<&'static str> {
        match self {
            Way::Docker {
                host_network: false,
                ..
            } => Some(
                "On a Mac it sees only topics published inside its container, since Docker runs it in a virtual machine",
            ),
            _ => None,
        }
    }
}

/// How `kind` would be started on a computer with `found`, or why it cannot be.
pub fn choose(kind: Protocol, found: &Found) -> Result<Way, String> {
    let name = package(kind);
    if let Some(install) = found.ros.iter().find(|install| install.has(name)) {
        return Ok(Way::Ros(install.clone()));
    }
    if let Some(docker) = &found.docker {
        // The container runs the ROS 2 here, if any, so their messages agree.
        let distro = found
            .ros
            .iter()
            .find(|install| install.version == RosVersion::Two)
            .map_or(DOCKER_DISTRO, |install| install.distro.as_str());
        return Ok(Way::Docker {
            docker: docker.clone(),
            distro: distro.to_owned(),
            host_network: found.linux,
        });
    }
    Err(match found.ros.first() {
        Some(install) => format!(
            "{} is installed here without {name}: install ros-{}-{} and try again",
            install.title(),
            install.distro,
            name.replace('_', "-"),
        ),
        None => format!(
            "Starting {name} here needs ROS (looked in /opt/ros) or Docker, and neither was found"
        ),
    })
}

/// The image a container is started from: `disrupt-bridge:<distro>`.
pub fn image(distro: &str) -> String {
    format!("disrupt-bridge:{distro}")
}

/// The Dockerfile of [`image`]: the distribution's own image with both bridges.
pub fn dockerfile(distro: &str) -> String {
    format!(
        "FROM ros:{distro}-ros-base\n\
         RUN apt-get update \\\n \
         && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
         ros-{distro}-foxglove-bridge ros-{distro}-rosbridge-server \\\n \
         && rm -rf /var/lib/apt/lists/*\n"
    )
}

/// The name a container for the bridge on `port` is given, so one left behind by an
/// app that died is found and removed before another takes its place.
pub fn container(port: u16) -> String {
    format!("disrupt-bridge-{port}")
}

/// The shell line that launches `kind` on `port`, listening on `address`, once ROS is
/// sourced.
fn launch_line(kind: Protocol, version: RosVersion, port: u16, address: &str) -> String {
    let file = match (kind, version) {
        (Protocol::Foxglove, RosVersion::Two) => "foxglove_bridge foxglove_bridge_launch.xml",
        (Protocol::Foxglove, RosVersion::One) => "foxglove_bridge foxglove_bridge.launch",
        (Protocol::Rosbridge, RosVersion::Two) => "rosbridge_server rosbridge_websocket_launch.xml",
        (Protocol::Rosbridge, RosVersion::One) => "rosbridge_server rosbridge_websocket.launch",
    };
    let launcher = match version {
        RosVersion::One => "roslaunch",
        RosVersion::Two => "ros2 launch",
    };
    format!("exec {launcher} {file} port:={port} address:={address}")
}

/// A program and its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// The program.
    pub program: PathBuf,
    /// Its arguments.
    pub args: Vec<String>,
}

/// What runs the bridge `kind` on `port` the way `way` says.
pub fn command(kind: Protocol, way: &Way, port: u16) -> Line {
    match way {
        Way::Ros(install) => {
            let setup = install.root.join("setup.bash");
            Line {
                program: PathBuf::from("bash"),
                args: vec![
                    "-c".to_owned(),
                    format!(
                        "source \"$1\" && {}",
                        launch_line(kind, install.version, port, "127.0.0.1")
                    ),
                    "bash".to_owned(),
                    setup.display().to_string(),
                ],
            }
        }
        Way::Docker {
            docker,
            distro,
            host_network,
        } => {
            let mut args = vec![
                "run".to_owned(),
                "--rm".to_owned(),
                "--init".to_owned(),
                "--name".to_owned(),
                container(port),
            ];
            // Sharing the host's network, the bridge itself keeps to loopback; with its
            // port forwarded, it listens on the container's every address and Docker
            // forwards only this computer's loopback to it.
            let address = if *host_network {
                args.extend(["--network".to_owned(), "host".to_owned()]);
                "127.0.0.1"
            } else {
                args.extend(["-p".to_owned(), format!("127.0.0.1:{port}:{port}")]);
                "0.0.0.0"
            };
            args.extend([
                image(distro),
                "bash".to_owned(),
                "-c".to_owned(),
                format!(
                    "source /opt/ros/{distro}/setup.bash && {}",
                    launch_line(kind, RosVersion::Two, port, address)
                ),
            ]);
            Line {
                program: docker.clone(),
                args,
            }
        }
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

/// What starting one kind of bridge here would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    /// The bridge.
    pub kind: Protocol,
    /// How it would run (`ROS 2 Jazzy`, `Docker, ROS 2 Jazzy`), or why it cannot.
    pub way: Result<String, String>,
    /// What to know before starting it, if anything.
    pub caveat: Option<String>,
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
    /// Its address, once its port is chosen.
    pub url: Option<String>,
    /// Why it failed, when it did.
    pub problem: Option<String>,
    /// Its last lines, oldest first.
    pub log: Vec<String>,
    /// What starting each kind would do.
    pub offers: Vec<Offer>,
}

/// Where to look for what runs a bridge; the usual places unless a test says.
pub type Probe = Arc<dyn Fn() -> Found + Send + Sync>;

/// The bridge started on this computer: one at a time, as the app shows one source.
pub struct Launcher {
    probe: Probe,
    inner: Arc<Mutex<Inner>>,
}

struct Inner {
    /// Counts starts and stops, so a task of a bridge since stopped changes nothing.
    generation: u64,
    state: LaunchState,
    kind: Option<Protocol>,
    way: Option<String>,
    url: Option<String>,
    problem: Option<String>,
    log: VecDeque<String>,
    /// Closing it stops the bridge.
    stop: Option<ChildStdin>,
    /// The container to remove once stopped, if it runs in one.
    container: Option<(PathBuf, String)>,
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
                url: None,
                problem: None,
                log: VecDeque::new(),
                stop: None,
                container: None,
            })),
        }
    }

    /// How it stands, and what starting each kind would do.
    pub fn status(&self) -> LaunchStatus {
        let found = (self.probe)();
        let offers = [Protocol::Foxglove, Protocol::Rosbridge]
            .into_iter()
            .map(|kind| {
                let way = choose(kind, &found);
                Offer {
                    kind,
                    caveat: way.as_ref().ok().and_then(Way::caveat).map(str::to_owned),
                    way: way.map(|way| way.title()),
                }
            })
            .collect();
        let inner = lock(&self.inner);
        LaunchStatus {
            state: inner.state,
            kind: inner.kind,
            way: inner.way.clone(),
            url: inner.url.clone(),
            problem: inner.problem.clone(),
            log: inner.log.iter().cloned().collect(),
            offers,
        }
    }

    /// Starts `kind` here, stopping any bridge started before, and calls `ready` with
    /// its address once it listens. Answers at once, with it building or starting; an
    /// error says why it cannot be started at all.
    pub fn start(
        &self,
        kind: Protocol,
        ready: impl FnOnce(String) + Send + 'static,
    ) -> Result<LaunchStatus, String> {
        let way = choose(kind, &(self.probe)())?;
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
            inner.way = Some(way.title());
            inner.url = Some(url.clone());
            inner.problem = None;
            inner.log.clear();
            inner.generation
        };
        let inner = Arc::clone(&self.inner);
        tokio::spawn(run(inner, generation, kind, way, port, url, ready));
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

impl Drop for Launcher {
    fn drop(&mut self) {
        stop_locked(&mut lock(&self.inner));
    }
}

/// Stops whatever runs: its standard input closed, and its container removed in case
/// Docker's client went before passing the signal on.
fn stop_locked(inner: &mut Inner) {
    inner.stop = None;
    if let Some((docker, name)) = inner.container.take() {
        remove_container(&docker, &name);
    }
}

/// Removes the container `name`, waiting for nobody: the app may be on its way out.
fn remove_container(docker: &Path, name: &str) {
    let _ = std::process::Command::new(docker)
        .args(["rm", "-f", name])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

/// Whether `generation` is still the bridge asked for.
fn current(inner: &Mutex<Inner>, generation: u64) -> bool {
    lock(inner).generation == generation
}

/// Builds what it needs, starts the bridge, waits for it to listen and watches it stop.
async fn run(
    inner: Arc<Mutex<Inner>>,
    generation: u64,
    kind: Protocol,
    way: Way,
    port: u16,
    url: String,
    ready: impl FnOnce(String) + Send + 'static,
) {
    if let Way::Docker { docker, distro, .. } = &way {
        if let Err(problem) = prepare_docker(&inner, generation, docker, distro).await {
            let mut inner = lock(&inner);
            if inner.generation == generation {
                inner.fail(problem);
            }
            return;
        }
        // One left behind by an app that died would hold the port and the name.
        let _ = Command::new(docker)
            .args(["rm", "-f", &container(port)])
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
    let mut child = match spawn_supervised(&line, &inner, generation, &heard) {
        Ok(child) => child,
        Err(problem) => {
            let mut locked = lock(&inner);
            if locked.generation == generation {
                locked.fail(problem);
            }
            return;
        }
    };
    {
        let mut locked = lock(&inner);
        if locked.generation != generation {
            return;
        }
        locked.stop = child.stdin.take();
        if let Way::Docker { docker, .. } = &way {
            locked.container = Some((docker.clone(), container(port)));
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
    {
        let mut locked = lock(&inner);
        if locked.generation != generation {
            return;
        }
        locked.state = LaunchState::Running;
    }
    ready(url);

    let exited = child.wait().await;
    let mut locked = lock(&inner);
    if locked.generation == generation {
        let words = locked.last_words();
        let how = exited.map_or_else(|e| e.to_string(), |status| status.to_string());
        locked.container = None;
        locked.fail(format!("{name} stopped by itself ({how}){words}"));
    }
}

/// Starts `sh` running the bridge, stopping it with SIGTERM once its standard input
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
    heard: &Arc<Notify>,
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
        let heard = Arc::clone(heard);
        tokio::spawn(async move {
            let mut lines = BufReader::new(output).lines();
            while let Ok(Some(text)) = lines.next_line().await {
                let mut locked = lock(&inner);
                if locked.generation != generation {
                    return;
                }
                locked.line(&text);
                if says_ready(&text) {
                    heard.notify_one();
                }
            }
        });
    }
    Ok(child)
}

/// Makes sure Docker answers and the bridge's image is there, building it the first
/// time, with its output in the log.
async fn prepare_docker(
    inner: &Arc<Mutex<Inner>>,
    generation: u64,
    docker: &Path,
    distro: &str,
) -> Result<(), String> {
    let info = Command::new(docker)
        .args(["info", "--format", "{{.ServerVersion}}"])
        .stdin(Stdio::null())
        .output()
        .await
        .map_err(|e| format!("could not run {}: {e}", docker.display()))?;
    if !info.status.success() {
        return Err(
            "Docker is installed but not running: start Docker Desktop or OrbStack and try again"
                .to_owned(),
        );
    }
    let tag = image(distro);
    let there = Command::new(docker)
        .args(["image", "inspect", &tag])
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
        .args(["build", "--progress", "plain", "-t", &tag, "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("could not build {tag}: {e}"))?;
    if let Some(mut input) = build.stdin.take() {
        input
            .write_all(dockerfile(distro).as_bytes())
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
        std::fs::create_dir_all(dir.join("share")).expect("made");
        std::fs::write(dir.join("setup.bash"), "").expect("written");
        for package in packages {
            std::fs::create_dir_all(dir.join("share").join(package)).expect("made");
        }
        dir
    }

    #[test]
    fn find_ros_should_take_each_folder_with_a_setup_file() {
        let root = tempfile::tempdir().expect("made");
        install(root.path(), "jazzy", &[]);
        std::fs::create_dir_all(root.path().join("notes")).expect("made");
        let found = find_ros(&[root.path().to_owned()], None);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].distro, "jazzy");
        assert_eq!(found[0].version, RosVersion::Two);
    }

    #[test]
    fn find_ros_should_know_ros_1_by_its_setup_utility_whatever_its_name() {
        let root = tempfile::tempdir().expect("made");
        let dir = install(root.path(), "custom", &[]);
        std::fs::write(dir.join("_setup_util.py"), "").expect("written");
        let found = find_ros(&[root.path().to_owned()], None);
        assert_eq!(found[0].version, RosVersion::One);
    }

    #[test]
    fn find_ros_should_prefer_the_distro_ros_distro_names_then_ros_2_newest_first() {
        let root = tempfile::tempdir().expect("made");
        for distro in ["noetic", "humble", "jazzy"] {
            install(root.path(), distro, &[]);
        }
        let names = |found: Vec<RosInstall>| -> Vec<String> {
            found.into_iter().map(|install| install.distro).collect()
        };
        assert_eq!(
            names(find_ros(&[root.path().to_owned()], None)),
            ["jazzy", "humble", "noetic"]
        );
        assert_eq!(
            names(find_ros(&[root.path().to_owned()], Some("noetic"))),
            ["noetic", "jazzy", "humble"]
        );
    }

    #[test]
    fn find_ros_should_find_nothing_where_there_is_no_folder() {
        assert!(find_ros(&[PathBuf::from("/no/such/ros")], None).is_empty());
    }

    #[test]
    fn look_should_take_the_folders_and_docker_it_is_told_and_none_when_told_empty() {
        let root = tempfile::tempdir().expect("made");
        install(root.path(), "jazzy", &[]);
        let told = look_with(
            Some(root.path().as_os_str().to_owned()),
            Some("/somewhere/docker".into()),
            None,
        );
        assert_eq!(told.ros.len(), 1);
        assert_eq!(told.docker, Some(PathBuf::from("/somewhere/docker")));
        let none = look_with(
            Some(root.path().as_os_str().to_owned()),
            Some("".into()),
            None,
        );
        assert_eq!(none.docker, None);
    }

    #[test]
    fn choose_should_take_the_first_install_with_the_package() {
        let root = tempfile::tempdir().expect("made");
        install(root.path(), "jazzy", &[]);
        install(root.path(), "humble", &["foxglove_bridge"]);
        let found = Found {
            ros: find_ros(&[root.path().to_owned()], None),
            docker: Some(PathBuf::from("/usr/bin/docker")),
            linux: true,
        };
        let Ok(Way::Ros(chosen)) = choose(Protocol::Foxglove, &found) else {
            panic!("ROS should be chosen");
        };
        assert_eq!(chosen.distro, "humble");
    }

    #[test]
    fn choose_should_fall_back_to_docker_on_the_ros_2_installed_here() {
        let root = tempfile::tempdir().expect("made");
        install(root.path(), "humble", &["foxglove_bridge"]);
        let found = Found {
            ros: find_ros(&[root.path().to_owned()], None),
            docker: Some(PathBuf::from("/usr/bin/docker")),
            linux: true,
        };
        assert_eq!(
            choose(Protocol::Rosbridge, &found),
            Ok(Way::Docker {
                docker: PathBuf::from("/usr/bin/docker"),
                distro: "humble".to_owned(),
                host_network: true,
            })
        );
    }

    #[test]
    fn choose_should_run_docker_on_jazzy_with_its_port_forwarded_on_a_mac() {
        let found = Found {
            ros: Vec::new(),
            docker: Some(PathBuf::from("/usr/local/bin/docker")),
            linux: false,
        };
        let way = choose(Protocol::Foxglove, &found).expect("docker");
        assert_eq!(way.title(), "Docker, ROS 2 Jazzy");
        assert!(way.caveat().is_some_and(|c| c.contains("virtual machine")));
    }

    #[test]
    fn choose_should_say_which_package_to_install_when_ros_lacks_it() {
        let root = tempfile::tempdir().expect("made");
        install(root.path(), "jazzy", &[]);
        let found = Found {
            ros: find_ros(&[root.path().to_owned()], None),
            docker: None,
            linux: true,
        };
        assert_eq!(
            choose(Protocol::Foxglove, &found),
            Err(
                "ROS 2 Jazzy is installed here without foxglove_bridge: install ros-jazzy-foxglove-bridge and try again"
                    .to_owned()
            )
        );
    }

    #[test]
    fn choose_should_say_neither_ros_nor_docker_was_found() {
        let refused = choose(Protocol::Rosbridge, &Found::default()).expect_err("refused");
        assert!(refused.contains("needs ROS"), "{refused}");
        assert!(refused.contains("rosbridge_server"), "{refused}");
    }

    #[test]
    fn command_should_source_ros_and_keep_the_bridge_on_loopback() {
        let way = Way::Ros(RosInstall {
            distro: "jazzy".to_owned(),
            version: RosVersion::Two,
            root: PathBuf::from("/opt/ros/jazzy"),
        });
        let line = command(Protocol::Foxglove, &way, 8766);
        assert_eq!(line.program, PathBuf::from("bash"));
        assert_eq!(
            line.args,
            [
                "-c",
                "source \"$1\" && exec ros2 launch foxglove_bridge foxglove_bridge_launch.xml port:=8766 address:=127.0.0.1",
                "bash",
                "/opt/ros/jazzy/setup.bash",
            ]
        );
    }

    #[test]
    fn command_should_launch_rosbridge_on_ros_1_with_roslaunch() {
        let way = Way::Ros(RosInstall {
            distro: "noetic".to_owned(),
            version: RosVersion::One,
            root: PathBuf::from("/opt/ros/noetic"),
        });
        let line = command(Protocol::Rosbridge, &way, 9090);
        assert!(
            line.args[1].ends_with(
                "exec roslaunch rosbridge_server rosbridge_websocket.launch port:=9090 address:=127.0.0.1"
            ),
            "{}",
            line.args[1]
        );
    }

    #[test]
    fn command_should_forward_only_loopback_to_a_container_on_a_mac() {
        let way = Way::Docker {
            docker: PathBuf::from("/usr/local/bin/docker"),
            distro: "jazzy".to_owned(),
            host_network: false,
        };
        let line = command(Protocol::Foxglove, &way, 8765);
        assert_eq!(
            line.args[..7],
            [
                "run",
                "--rm",
                "--init",
                "--name",
                "disrupt-bridge-8765",
                "-p",
                "127.0.0.1:8765:8765"
            ]
        );
        assert_eq!(line.args[7], "disrupt-bridge:jazzy");
        assert!(line.args[10].contains("address:=0.0.0.0"));
    }

    #[test]
    fn command_should_share_the_hosts_network_on_linux_and_keep_to_loopback() {
        let way = Way::Docker {
            docker: PathBuf::from("/usr/bin/docker"),
            distro: "humble".to_owned(),
            host_network: true,
        };
        let line = command(Protocol::Rosbridge, &way, 9090);
        assert_eq!(line.args[5..7], ["--network", "host"]);
        assert_eq!(line.args[7..10], ["disrupt-bridge:humble", "bash", "-c"]);
        assert!(line.args[10].starts_with("source /opt/ros/humble/setup.bash && "));
        assert!(line.args[10].contains("address:=127.0.0.1"));
    }

    #[test]
    fn dockerfile_should_install_both_bridges_of_the_distro() {
        let file = dockerfile("humble");
        assert!(file.starts_with("FROM ros:humble-ros-base\n"));
        assert!(file.contains("ros-humble-foxglove-bridge ros-humble-rosbridge-server"));
    }

    #[test]
    fn says_ready_should_hear_each_bridge_say_it_listens() {
        assert!(says_ready(
            "[INFO] [1795905510.17] [foxglove_bridge]: Server listening on port 8765"
        ));
        assert!(says_ready(
            "[2026-11-28T22:38:30Z INFO  foxglove::websocket::server] Started server on 0.0.0.0:8765"
        ));
        assert!(says_ready(
            "[rosbridge_websocket-1] [INFO] [rosbridge_websocket]: Rosbridge WebSocket server started on port 9090"
        ));
        assert!(!says_ready(
            "[INFO] [rosapi_node-2]: process started with pid [133]"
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
        let made = std::process::Command::new("chmod")
            .args(["+x", &ros2.display().to_string()])
            .status()
            .expect("chmod");
        assert!(made.success());
        std::fs::write(
            dir.join("setup.bash"),
            format!("export PATH=\"{}:$PATH\"\n", bin.display()),
        )
        .expect("written");
    }

    fn launcher_on(root: &Path) -> Launcher {
        let roots = vec![root.to_owned()];
        Launcher::new(Arc::new(move || Found {
            ros: find_ros(&roots, None),
            docker: None,
            linux: true,
        }))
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
            .start(Protocol::Foxglove, move |url| {
                let _ = sent.send(url);
            })
            .expect("started");
        assert_eq!(started.state, LaunchState::Starting);
        assert_eq!(started.way.as_deref(), Some("ROS 2 Jazzy"));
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
        launcher.start(Protocol::Foxglove, |_| {}).expect("started");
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
        launcher.start(Protocol::Foxglove, |_| {}).expect("started");
        let failed = until(&launcher, LaunchState::Failed).await;
        let problem = failed.problem.expect("a problem");
        assert!(
            problem.starts_with("foxglove_bridge stopped before it listened"),
            "{problem}"
        );
        assert!(problem.ends_with("ros2: not found"), "{problem}");
    }

    #[test]
    fn status_should_offer_each_kind_with_how_it_would_run() {
        let root = tempfile::tempdir().expect("made");
        install(root.path(), "jazzy", &["foxglove_bridge"]);
        let status = launcher_on(root.path()).status();
        assert_eq!(status.state, LaunchState::Idle);
        assert_eq!(status.offers.len(), 2);
        assert_eq!(status.offers[0].kind, Protocol::Foxglove);
        assert_eq!(status.offers[0].way, Ok("ROS 2 Jazzy".to_owned()));
        assert!(status.offers[1].way.is_err());
    }
}
