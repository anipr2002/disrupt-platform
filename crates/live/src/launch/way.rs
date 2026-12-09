//! The ways a bridge can be started, as offered to the person, and what each runs.
//!
//! - **Under a ROS here**: the install's `setup.bash` sourced, then the bridge's launch
//!   file, listening on loopback.
//! - **Beside a container running ROS**: a container of Disrupt's bridge image of the
//!   same distribution, on that container's network, so it finds the container's ROS
//!   as two nodes on one network do, and changes nothing in the container itself. Its
//!   `ROS_DOMAIN_ID` is carried over, and a ROS 1 bridge is pointed at its master.
//! - **In a new container** of a distribution the person chooses: on a Linux engine it
//!   shares the host's network, and so the host's ROS graph; on a Mac's it sees only
//!   what runs in its own container.
//!
//! A container's port is published on its engine's loopback only. On a remote engine,
//! reached over `ssh://`, that loopback is the robot's, and `ssh -L` carries it to this
//! computer's: so no bridge Disrupt starts is ever open to a network.

use std::path::PathBuf;

use super::docker::{DockerHost, Network, Reach, RosContainer, Ssh};
use super::native::{RosInstall, RosVersion, Setup, capitalised};
use crate::live::Protocol;

/// The distributions a new container is offered in, newest ROS 2 first, then ROS 1.
pub const DISTROS: [&str; 5] = ["jazzy", "kilted", "humble", "rolling", "noetic"];
/// Whether ROS publishes an image of `distro` that the bridges install on: those
/// offered, and two since past their end that robots still run.
fn imaged(distro: &str) -> bool {
    DISTROS.contains(&distro) || ["iron", "melodic"].contains(&distro)
}

/// The distribution a new container runs when nothing here says which.
pub const DEFAULT_DISTRO: &str = "jazzy";

/// The ROS package a bridge is.
pub fn package(kind: Protocol) -> &'static str {
    match kind {
        Protocol::Foxglove => "foxglove_bridge",
        Protocol::Rosbridge => "rosbridge_server",
    }
}

/// Where in Docker a bridge's container goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// On its own.
    Alone,
    /// On the network of a container running ROS.
    Beside(RosContainer),
}

/// A bridge in a container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockerWay {
    /// Docker's client.
    pub client: PathBuf,
    /// The context it is started on.
    pub context: String,
    /// The distribution its image is of.
    pub distro: String,
    /// Where it goes.
    pub place: Place,
    /// How it is reached from here.
    pub reach: Reach,
    /// Whether its engine's host network is a real computer's.
    pub shares_host: bool,
}

impl DockerWay {
    /// ROS 1 or ROS 2.
    pub fn version(&self) -> RosVersion {
        RosVersion::of(&self.distro)
    }

    /// Whether it joins its engine's host network.
    fn host_network(&self) -> bool {
        match &self.place {
            Place::Alone => self.shares_host,
            Place::Beside(container) => container.network == Network::Host,
        }
    }
}

/// How a bridge would be run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Way {
    /// Under a ROS installed here.
    Ros(RosInstall),
    /// In a container.
    Docker(DockerWay),
}

impl Way {
    /// How it is said once started: `ROS 2 Jazzy`, `Docker, ROS 2 Jazzy beside talker`.
    pub fn title(&self) -> String {
        match self {
            Way::Ros(install) => install.title(),
            Way::Docker(way) => {
                let ros = ros_title(&way.distro);
                let on = match &way.reach {
                    Reach::Loopback => "Docker".to_owned(),
                    Reach::Tunnel(ssh) => format!("Docker on {}", ssh.destination),
                };
                match &way.place {
                    Place::Alone => format!("{on}, {ros}"),
                    Place::Beside(container) => format!("{on}, {ros} beside {}", container.name),
                }
            }
        }
    }
}

/// `ROS 2 Jazzy`.
pub fn ros_title(distro: &str) -> String {
    let number = match RosVersion::of(distro) {
        RosVersion::One => 1,
        RosVersion::Two => 2,
    };
    format!("ROS {number} {}", capitalised(distro))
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
    format!("{}{port}", super::docker::BRIDGE_PREFIX)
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
            let launch = launch_line(kind, install.version, port, "127.0.0.1");
            let (script, setup) = match &install.setup {
                // A conda environment's programs are in its `bin`, which only activating
                // it puts on the PATH.
                Setup::File(setup) if install.conda => (
                    format!(
                        "export PATH=\"$2/bin:$PATH\" CONDA_PREFIX=\"$2\" && source \"$1\" && {launch}"
                    ),
                    vec![
                        setup.display().to_string(),
                        install.root.display().to_string(),
                    ],
                ),
                Setup::File(setup) => (
                    format!("source \"$1\" && {launch}"),
                    vec![setup.display().to_string()],
                ),
                Setup::Sourced => (launch, Vec::new()),
            };
            let mut args = vec!["-c".to_owned(), script, "bash".to_owned()];
            args.extend(setup);
            Line {
                program: PathBuf::from("bash"),
                args,
            }
        }
        Way::Docker(way) => docker_command(kind, way, port),
    }
}

fn docker_command(kind: Protocol, way: &DockerWay, port: u16) -> Line {
    let mut args = vec![
        "--context".to_owned(),
        way.context.clone(),
        "run".to_owned(),
        "--rm".to_owned(),
        "--init".to_owned(),
        "--name".to_owned(),
        container(port),
    ];
    // On the host's network the bridge itself keeps to loopback, and shares the host's
    // memory too, which Fast DDS uses to talk to nodes it takes for its neighbours.
    // Otherwise it listens on the container's every address and Docker publishes only
    // its engine's loopback.
    let address = if way.host_network() {
        args.extend(["--network", "host", "--ipc", "host"].map(str::to_owned));
        "127.0.0.1"
    } else {
        if let Place::Beside(container) = &way.place
            && let Network::Named(network) = &container.network
        {
            args.extend(["--network".to_owned(), network.clone()]);
        }
        args.extend(["-p".to_owned(), format!("127.0.0.1:{port}:{port}")]);
        "0.0.0.0"
    };
    let mut prelude = String::new();
    if let Place::Beside(container) = &way.place {
        if let Some(domain) = &container.domain {
            args.extend(["-e".to_owned(), format!("ROS_DOMAIN_ID={domain}")]);
        }
        if way.version() == RosVersion::One {
            let master = master_of(container, way.host_network());
            args.extend(["-e".to_owned(), format!("ROS_MASTER_URI={master}")]);
            if !way.host_network() {
                // ROS 1's nodes call back the address a node gives, which must be this
                // container's own on the network it shares.
                prelude.push_str("export ROS_IP=$(hostname -i | cut -d' ' -f1) && ");
            }
        }
    }
    args.extend([
        image(&way.distro),
        "bash".to_owned(),
        "-c".to_owned(),
        format!(
            "{prelude}source /opt/ros/{}/setup.bash && {}",
            way.distro,
            launch_line(kind, way.version(), port, address)
        ),
    ]);
    Line {
        program: way.client.clone(),
        args,
    }
}

/// The ROS 1 master a bridge beside `container` uses: the container's own, with its
/// loopback taken as the container itself when the bridge is not on the same host.
fn master_of(container: &RosContainer, host_network: bool) -> String {
    let at = container
        .address
        .clone()
        .unwrap_or_else(|| container.name.clone());
    match &container.master {
        Some(uri) if host_network => uri.clone(),
        Some(uri) => uri
            .replace("://localhost", &format!("://{at}"))
            .replace("://127.0.0.1", &format!("://{at}")),
        None if host_network => "http://localhost:11311".to_owned(),
        None => format!("http://{at}:11311"),
    }
}

/// What carries a remote bridge's port to `local` on this computer's loopback.
pub fn tunnel(ssh: &Ssh, local: u16, remote: u16) -> Line {
    let mut args: Vec<String> = [
        "-N",
        "-T",
        "-o",
        "BatchMode=yes",
        "-o",
        "ExitOnForwardFailure=yes",
        "-o",
        "ServerAliveInterval=15",
        "-L",
    ]
    .map(str::to_owned)
    .to_vec();
    args.push(format!("127.0.0.1:{local}:127.0.0.1:{remote}"));
    if let Some(port) = ssh.port {
        args.extend(["-p".to_owned(), port.to_string()]);
    }
    args.push(ssh.destination.clone());
    Line {
        program: PathBuf::from("ssh"),
        args,
    }
}

/// A way offered, as the person sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    /// What it is asked for by (`source_launch_start`'s `way`).
    pub id: String,
    /// Its name: `ROS 2 Jazzy`, `Beside talker`, `A new container`.
    pub title: String,
    /// Where it is, or what it is beside.
    pub detail: String,
    /// Why this bridge cannot be started this way, if it cannot.
    pub cannot: Option<String>,
    /// The command that would make it possible, when one is known.
    pub install: Option<String>,
    /// What to know before starting it this way, if anything.
    pub caveat: Option<String>,
    /// The distributions a new container can run, the first preferred.
    pub distros: Vec<String>,
    /// The distributions whose image is built already; any other is built first.
    pub built: Vec<String>,
}

/// Ways offered together: this computer's ROS, or one Docker engine's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// `here`, or `docker:<context>`.
    pub id: String,
    /// `This computer`, `Docker, OrbStack`, `pi@robot.local`.
    pub title: String,
    /// What it is: the context and its endpoint.
    pub detail: Option<String>,
    /// Why nothing is offered in it, when nothing is.
    pub problem: Option<String>,
    /// Its ways.
    pub ways: Vec<Offer>,
}

/// What this computer has, looked for: its ROS, and Docker's engines.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Survey {
    /// The ROS installs here, preferred first.
    pub ros: Vec<RosInstall>,
    /// Docker's client, when installed.
    pub docker: Option<PathBuf>,
    /// Docker's contexts and what each said; empty until asked.
    pub hosts: Vec<DockerHost>,
    /// Whether Docker's contexts have been asked yet.
    pub asked: bool,
    /// Whether this is Linux.
    pub linux: bool,
}

/// The id of an install's way.
fn ros_id(install: &RosInstall) -> String {
    match install.setup {
        Setup::Sourced => "ros:sourced".to_owned(),
        Setup::File(_) => format!("ros:{}", install.root.display()),
    }
}

/// The distributions a new container is offered in, the one the ROS here runs first.
fn distros(survey: &Survey) -> Vec<String> {
    let mut list: Vec<String> = DISTROS.iter().map(|d| (*d).to_owned()).collect();
    if let Some(here) = survey
        .ros
        .iter()
        .find(|i| DISTROS.contains(&i.distro.as_str()))
    {
        list.retain(|d| *d != here.distro);
        list.insert(0, here.distro.clone());
    }
    list
}

/// Why a bridge cannot start beside `container` on an engine, if it cannot.
fn cannot_beside(container: &RosContainer, shares_host: bool) -> Option<String> {
    match &container.network {
        Network::None => Some("It has no network to share".to_owned()),
        Network::Shared(other) => Some(format!(
            "It uses the network of another container ({}): start beside that one",
            other.chars().take(12).collect::<String>()
        )),
        Network::Host if !shares_host => Some(
            "It uses the network of Docker's virtual machine, which this computer cannot reach"
                .to_owned(),
        ),
        _ if container.localhost_only && container.network != Network::Host => Some(
            "Its ROS keeps to its own loopback (ROS_LOCALHOST_ONLY or ROS_AUTOMATIC_DISCOVERY_RANGE), where no other container sees it"
                .to_owned(),
        ),
        _ if !imaged(&container.distro) => {
            Some(format!(
                "Disrupt has no bridge image of {}",
                ros_title(&container.distro)
            ))
        }
        _ => None,
    }
}

/// Every way `kind` could be started with what `survey` found, grouped.
pub fn offers(kind: Protocol, survey: &Survey) -> Vec<Group> {
    let name = package(kind);
    let mut groups = Vec::new();
    let here: Vec<Offer> = survey
        .ros
        .iter()
        .map(|install| {
            let has = install.has(name);
            Offer {
                id: ros_id(install),
                title: install.title(),
                detail: install.place(),
                cannot: (!has).then(|| format!("{name} is not installed in it")),
                install: (!has)
                    .then(|| install.install(name, survey.linux))
                    .flatten(),
                caveat: None,
                distros: Vec::new(),
                built: Vec::new(),
            }
        })
        .collect();
    groups.push(Group {
        id: "here".to_owned(),
        title: "This computer".to_owned(),
        detail: None,
        problem: here
            .is_empty()
            .then(|| "No ROS installed here: looked in /opt/ros and conda environments".to_owned()),
        ways: here,
    });
    if survey.docker.is_none() {
        groups.push(Group {
            id: "docker".to_owned(),
            title: "Docker".to_owned(),
            detail: None,
            problem: Some(
                "Not installed: looked on the PATH, and where Docker Desktop, OrbStack and Homebrew put it"
                    .to_owned(),
            ),
            ways: Vec::new(),
        });
        return groups;
    }
    for host in &survey.hosts {
        let context = &host.context;
        let remote = match &host.reach {
            Ok(Reach::Tunnel(ssh)) => Some(ssh.destination.clone()),
            _ => None,
        };
        let title = match (&remote, &host.engine) {
            (Some(destination), _) => destination.clone(),
            (None, Ok(engine)) => format!("Docker, {}", engine.title),
            (None, Err(_)) => "Docker".to_owned(),
        };
        let detail = Some(match (&remote, &host.engine) {
            (Some(_), Ok(engine)) => format!("Docker context {}, {}", context.name, engine.title),
            _ => format!("Docker context {}", context.name),
        });
        let problem = host
            .reach
            .as_ref()
            .err()
            .or(host.engine.as_ref().err())
            .cloned();
        let mut ways = Vec::new();
        if let Ok(engine) = &host.engine {
            for container in &engine.containers {
                let network = match &container.network {
                    Network::Host => "host network".to_owned(),
                    Network::Named(n) => n.clone(),
                    Network::Shared(_) => "another container's network".to_owned(),
                    Network::None => "no network".to_owned(),
                };
                ways.push(Offer {
                    id: format!("docker:{}:beside:{}", context.name, container.name),
                    title: format!("Beside {}", container.name),
                    detail: format!(
                        "{}, {}, on {network}",
                        ros_title(&container.distro),
                        container.image
                    ),
                    cannot: cannot_beside(container, engine.shares_host),
                    install: None,
                    caveat: None,
                    distros: vec![container.distro.clone()],
                    built: engine.built.clone(),
                });
            }
            ways.push(Offer {
                id: format!("docker:{}:new", context.name),
                title: "A new container".to_owned(),
                detail: if engine.shares_host {
                    format!(
                        "On {}'s network, so it sees the ROS running there",
                        remote.as_deref().unwrap_or("this computer")
                    )
                } else {
                    "Sees only what runs inside it: Docker here runs in a virtual machine"
                        .to_owned()
                },
                cannot: None,
                install: None,
                caveat: None,
                distros: distros(survey),
                built: engine.built.clone(),
            });
        }
        groups.push(Group {
            id: format!("docker:{}", context.name),
            title,
            detail,
            problem,
            ways,
        });
    }
    groups
}

/// The way `id` names (with `distro` for a new container), or why `kind` cannot be
/// started that way. With no id, the first that can: a ROS here with the bridge, else
/// a new container on Docker's current engine.
pub fn choose(
    kind: Protocol,
    survey: &Survey,
    id: Option<&str>,
    distro: Option<&str>,
) -> Result<Way, String> {
    let name = package(kind);
    let id = match id {
        Some(id) => id.to_owned(),
        None => offers(kind, survey)
            .iter()
            .flat_map(|group| &group.ways)
            .find(|offer| offer.cannot.is_none() && !offer.id.contains(":beside:"))
            .map(|offer| offer.id.clone())
            .ok_or_else(|| match survey.ros.first() {
                Some(install) => format!(
                    "{} is installed here without {name}, and Docker is not there to run it",
                    install.title()
                ),
                None => format!(
                    "Starting {name} here needs ROS (looked in /opt/ros and conda environments) or Docker, and neither was found"
                ),
            })?,
    };
    if let Some(root) = id.strip_prefix("ros:") {
        let install = survey
            .ros
            .iter()
            .find(|install| ros_id(install) == id || install.root.display().to_string() == root)
            .ok_or_else(|| format!("No ROS here at {root}: look again"))?;
        if !install.has(name) {
            return Err(format!("{name} is not installed in {}", install.title()));
        }
        return Ok(Way::Ros(install.clone()));
    }
    let rest = id
        .strip_prefix("docker:")
        .ok_or_else(|| format!("`{id}` is no way to start a bridge"))?;
    let client = survey
        .docker
        .clone()
        .ok_or_else(|| "Docker is not installed here".to_owned())?;
    let (context, what) = rest
        .split_once(':')
        .ok_or_else(|| format!("`{id}` is no way to start a bridge"))?;
    let host = survey
        .hosts
        .iter()
        .find(|host| host.context.name == context)
        .ok_or_else(|| format!("Docker has no context {context}: look again"))?;
    let reach = host.reach.clone()?;
    let engine = host.engine.as_ref().map_err(Clone::clone)?;
    let (place, distro) = if what == "new" {
        let distro = match distro {
            Some(distro) => distro.to_owned(),
            None => distros(survey)
                .into_iter()
                .next()
                .unwrap_or_else(|| DEFAULT_DISTRO.to_owned()),
        };
        if !imaged(&distro) {
            return Err(format!(
                "Disrupt has no bridge image of {}",
                ros_title(&distro)
            ));
        }
        (Place::Alone, distro)
    } else if let Some(name) = what.strip_prefix("beside:") {
        let container = engine
            .containers
            .iter()
            .find(|c| c.name == name)
            .ok_or_else(|| format!("{name} is not running on {context}: look again"))?;
        if let Some(why) = cannot_beside(container, engine.shares_host) {
            return Err(why);
        }
        (Place::Beside(container.clone()), container.distro.clone())
    } else {
        return Err(format!("`{id}` is no way to start a bridge"));
    };
    Ok(Way::Docker(DockerWay {
        client,
        context: context.to_owned(),
        distro,
        place,
        reach,
        shares_host: engine.shares_host,
    }))
}

#[cfg(test)]
mod tests {
    use super::super::docker::{Context, Engine};
    use super::super::native::find_ros;
    use super::*;
    use std::path::Path;

    fn install(root: &Path, distro: &str, packages: &[&str]) -> PathBuf {
        let dir = root.join(distro);
        std::fs::create_dir_all(&dir).expect("made");
        std::fs::write(dir.join("setup.bash"), "").expect("written");
        for package in packages {
            std::fs::create_dir_all(dir.join("share").join(package)).expect("made");
        }
        dir
    }

    fn talker(network: Network) -> RosContainer {
        RosContainer {
            name: "talker".to_owned(),
            image: "ros:jazzy-ros-base".to_owned(),
            distro: "jazzy".to_owned(),
            version: RosVersion::Two,
            network,
            address: Some("172.20.0.3".to_owned()),
            domain: Some("7".to_owned()),
            master: None,
            localhost_only: false,
        }
    }

    fn host(
        name: &str,
        endpoint: &str,
        shares_host: bool,
        containers: Vec<RosContainer>,
    ) -> DockerHost {
        DockerHost {
            context: Context {
                name: name.to_owned(),
                current: name == "here",
                endpoint: endpoint.to_owned(),
            },
            reach: super::super::docker::reach_of(endpoint),
            engine: Ok(Engine {
                title: if shares_host {
                    "Ubuntu 24.04 LTS"
                } else {
                    "OrbStack"
                }
                .to_owned(),
                shares_host,
                built: vec!["jazzy".to_owned()],
                containers,
            }),
        }
    }

    fn survey(ros: Vec<RosInstall>, hosts: Vec<DockerHost>) -> Survey {
        Survey {
            ros,
            docker: Some(PathBuf::from("/usr/bin/docker")),
            hosts,
            asked: true,
            linux: false,
        }
    }

    #[test]
    fn offers_should_list_every_ros_here_saying_which_lacks_the_bridge() {
        let root = tempfile::tempdir().expect("made");
        install(root.path(), "jazzy", &["foxglove_bridge"]);
        install(root.path(), "noetic", &[]);
        let mut found = survey(find_ros(&[root.path().to_owned()], None, None), Vec::new());
        found.linux = true;
        let groups = offers(Protocol::Foxglove, &found);
        let here = &groups[0];
        assert_eq!(here.title, "This computer");
        assert_eq!(here.ways.len(), 2);
        assert_eq!(here.ways[0].title, "ROS 2 Jazzy");
        assert_eq!(here.ways[0].cannot, None);
        assert_eq!(here.ways[1].title, "ROS 1 Noetic");
        assert_eq!(
            here.ways[1].cannot.as_deref(),
            Some("foxglove_bridge is not installed in it")
        );
        assert_eq!(
            here.ways[1].install.as_deref(),
            Some("sudo apt install ros-noetic-foxglove-bridge")
        );
    }

    #[test]
    fn offers_should_say_when_neither_ros_nor_docker_is_here() {
        let found = Survey {
            docker: None,
            ..Survey::default()
        };
        let groups = offers(Protocol::Foxglove, &found);
        assert!(
            groups[0]
                .problem
                .as_deref()
                .is_some_and(|p| p.starts_with("No ROS installed here"))
        );
        assert!(
            groups[1]
                .problem
                .as_deref()
                .is_some_and(|p| p.starts_with("Not installed"))
        );
    }

    #[test]
    fn offers_should_offer_each_ros_container_and_a_new_one_on_each_engine() {
        let found = survey(
            Vec::new(),
            vec![
                host(
                    "here",
                    "unix:///run/docker.sock",
                    false,
                    vec![talker(Network::Named("robot_default".to_owned()))],
                ),
                host(
                    "robot",
                    "ssh://pi@robot.local",
                    true,
                    vec![talker(Network::Host)],
                ),
            ],
        );
        let groups = offers(Protocol::Foxglove, &found);
        let here = &groups[1];
        assert_eq!(here.title, "Docker, OrbStack");
        assert_eq!(here.ways[0].id, "docker:here:beside:talker");
        assert_eq!(here.ways[0].title, "Beside talker");
        assert_eq!(
            here.ways[0].detail,
            "ROS 2 Jazzy, ros:jazzy-ros-base, on robot_default"
        );
        assert_eq!(here.ways[0].cannot, None);
        assert_eq!(here.ways[1].id, "docker:here:new");
        assert!(
            here.ways[1]
                .detail
                .starts_with("Sees only what runs inside it")
        );
        assert_eq!(here.ways[1].distros[0], "jazzy");
        let robot = &groups[2];
        assert_eq!(robot.title, "pi@robot.local");
        assert_eq!(
            robot.detail.as_deref(),
            Some("Docker context robot, Ubuntu 24.04 LTS")
        );
        assert_eq!(
            robot.ways[0].detail,
            "ROS 2 Jazzy, ros:jazzy-ros-base, on host network"
        );
        assert_eq!(robot.ways[0].cannot, None);
        assert_eq!(
            robot.ways[1].detail,
            "On pi@robot.local's network, so it sees the ROS running there"
        );
    }

    #[test]
    fn offers_should_say_why_a_container_cannot_have_a_bridge_beside_it() {
        let mut hidden = talker(Network::Named("x".to_owned()));
        hidden.localhost_only = true;
        let mut old = talker(Network::Named("x".to_owned()));
        old.distro = "foxy".to_owned();
        let cases = [
            (
                talker(Network::Host),
                "It uses the network of Docker's virtual machine",
            ),
            (talker(Network::None), "It has no network to share"),
            (
                talker(Network::Shared("0123456789abcdef".to_owned())),
                "It uses the network of another container (0123456789ab)",
            ),
            (hidden, "Its ROS keeps to its own loopback"),
            (old, "Disrupt has no bridge image of ROS 2 Foxy"),
        ];
        for (container, why) in cases {
            let found = survey(Vec::new(), vec![host("here", "", false, vec![container])]);
            let offer = &offers(Protocol::Foxglove, &found)[1].ways[0];
            assert!(
                offer.cannot.as_deref().is_some_and(|c| c.starts_with(why)),
                "{:?} should start {why}",
                offer.cannot
            );
        }
    }

    #[test]
    fn offers_should_say_why_an_engine_did_not_answer() {
        let mut robot = host("robot", "ssh://pi@robot", true, Vec::new());
        robot.engine = Err("ssh: connect to host robot port 22: Connection refused".to_owned());
        let found = survey(Vec::new(), vec![robot]);
        let group = &offers(Protocol::Foxglove, &found)[1];
        assert_eq!(
            group.problem.as_deref(),
            Some("ssh: connect to host robot port 22: Connection refused")
        );
        assert!(group.ways.is_empty());
    }

    #[test]
    fn choose_should_take_the_first_install_with_the_package_when_none_is_named() {
        let root = tempfile::tempdir().expect("made");
        install(root.path(), "jazzy", &[]);
        install(root.path(), "humble", &["rosbridge_server"]);
        let found = survey(find_ros(&[root.path().to_owned()], None, None), Vec::new());
        let way = choose(Protocol::Rosbridge, &found, None, None).expect("chosen");
        assert_eq!(way.title(), "ROS 2 Humble");
    }

    #[test]
    fn choose_should_fall_back_to_a_new_container_of_the_ros_2_here() {
        let root = tempfile::tempdir().expect("made");
        install(root.path(), "humble", &[]);
        let found = survey(
            find_ros(&[root.path().to_owned()], None, None),
            vec![host("here", "", false, Vec::new())],
        );
        let Way::Docker(way) = choose(Protocol::Foxglove, &found, None, None).expect("chosen")
        else {
            panic!("not docker");
        };
        assert_eq!(way.distro, "humble");
        assert_eq!(way.place, Place::Alone);
        assert_eq!(way.reach, Reach::Loopback);
    }

    #[test]
    fn choose_should_refuse_an_install_without_the_package() {
        let root = tempfile::tempdir().expect("made");
        let dir = install(root.path(), "jazzy", &[]);
        let found = survey(find_ros(&[root.path().to_owned()], None, None), Vec::new());
        let refused = choose(
            Protocol::Foxglove,
            &found,
            Some(&format!("ros:{}", dir.display())),
            None,
        )
        .expect_err("refused");
        assert_eq!(refused, "foxglove_bridge is not installed in ROS 2 Jazzy");
    }

    #[test]
    fn choose_should_say_neither_ros_nor_docker_was_found() {
        let found = Survey {
            docker: None,
            ..Survey::default()
        };
        let refused = choose(Protocol::Foxglove, &found, None, None).expect_err("refused");
        assert!(refused.contains("neither was found"), "{refused}");
    }

    #[test]
    fn choose_should_start_beside_a_container_in_its_distro_and_refuse_one_gone() {
        let found = survey(
            Vec::new(),
            vec![host(
                "here",
                "",
                false,
                vec![talker(Network::Named("robot_default".to_owned()))],
            )],
        );
        let Way::Docker(way) = choose(
            Protocol::Foxglove,
            &found,
            Some("docker:here:beside:talker"),
            None,
        )
        .expect("chosen") else {
            panic!("not docker");
        };
        assert_eq!(way.distro, "jazzy");
        assert!(matches!(way.place, Place::Beside(_)));
        let gone = choose(
            Protocol::Foxglove,
            &found,
            Some("docker:here:beside:listener"),
            None,
        )
        .expect_err("gone");
        assert_eq!(gone, "listener is not running on here: look again");
    }

    #[test]
    fn choose_should_take_the_distro_asked_for_a_new_container_and_refuse_unknown_ones() {
        let found = survey(Vec::new(), vec![host("here", "", false, Vec::new())]);
        let Way::Docker(way) = choose(
            Protocol::Rosbridge,
            &found,
            Some("docker:here:new"),
            Some("noetic"),
        )
        .expect("chosen") else {
            panic!("not docker");
        };
        assert_eq!(way.version(), RosVersion::One);
        assert_eq!(
            choose(
                Protocol::Rosbridge,
                &found,
                Some("docker:here:new"),
                Some("foxy")
            )
            .expect_err("refused"),
            "Disrupt has no bridge image of ROS 2 Foxy"
        );
    }

    fn args(line: &Line) -> String {
        line.args.join(" ")
    }

    #[test]
    fn command_should_source_ros_and_keep_the_bridge_on_loopback() {
        let root = tempfile::tempdir().expect("made");
        let dir = install(root.path(), "jazzy", &["foxglove_bridge"]);
        let found = find_ros(&[root.path().to_owned()], None, None);
        let line = command(Protocol::Foxglove, &Way::Ros(found[0].clone()), 8765);
        assert_eq!(line.program, PathBuf::from("bash"));
        assert_eq!(
            line.args,
            [
                "-c",
                "source \"$1\" && exec ros2 launch foxglove_bridge foxglove_bridge_launch.xml port:=8765 address:=127.0.0.1",
                "bash",
                &dir.join("setup.bash").display().to_string(),
            ]
        );
    }

    #[test]
    fn command_should_launch_rosbridge_on_ros_1_with_roslaunch() {
        let root = tempfile::tempdir().expect("made");
        install(root.path(), "noetic", &["rosbridge_server"]);
        let found = find_ros(&[root.path().to_owned()], None, None);
        let line = command(Protocol::Rosbridge, &Way::Ros(found[0].clone()), 9090);
        assert!(
            line.args[1].ends_with("exec roslaunch rosbridge_server rosbridge_websocket.launch port:=9090 address:=127.0.0.1"),
            "{}",
            line.args[1]
        );
    }

    #[test]
    fn command_should_put_a_conda_environments_programs_on_the_path() {
        let root = tempfile::tempdir().expect("made");
        let dir = install(root.path(), "robot", &["foxglove_bridge"]);
        std::fs::create_dir_all(dir.join("conda-meta")).expect("made");
        std::fs::create_dir_all(dir.join("share/ros_environment")).expect("made");
        let found = find_ros(&[root.path().to_owned()], None, None);
        let line = command(Protocol::Foxglove, &Way::Ros(found[0].clone()), 8765);
        assert!(
            line.args[1]
                .starts_with("export PATH=\"$2/bin:$PATH\" CONDA_PREFIX=\"$2\" && source \"$1\"")
        );
        assert_eq!(line.args[4], dir.display().to_string());
    }

    #[test]
    fn command_should_run_in_the_environment_disrupt_was_started_in_as_it_is() {
        let root = tempfile::tempdir().expect("made");
        let dir = install(root.path(), "ws", &["foxglove_bridge"]);
        let env = super::super::native::sourced(Some("jazzy"), Some(dir.as_os_str()), None)
            .expect("sourced");
        let line = command(Protocol::Foxglove, &Way::Ros(env), 8765);
        assert_eq!(
            line.args,
            [
                "-c",
                "exec ros2 launch foxglove_bridge foxglove_bridge_launch.xml port:=8765 address:=127.0.0.1",
                "bash"
            ]
        );
    }

    fn docker_way(place: Place, reach: Reach, shares_host: bool, distro: &str) -> Way {
        Way::Docker(DockerWay {
            client: PathBuf::from("/usr/bin/docker"),
            context: "here".to_owned(),
            distro: distro.to_owned(),
            place,
            reach,
            shares_host,
        })
    }

    #[test]
    fn command_should_forward_only_loopback_to_a_new_container_on_a_mac() {
        let line = command(
            Protocol::Foxglove,
            &docker_way(Place::Alone, Reach::Loopback, false, "jazzy"),
            8766,
        );
        assert_eq!(line.program, PathBuf::from("/usr/bin/docker"));
        assert_eq!(
            args(&line),
            "--context here run --rm --init --name disrupt-bridge-8766 -p 127.0.0.1:8766:8766 disrupt-bridge:jazzy bash -c source /opt/ros/jazzy/setup.bash && exec ros2 launch foxglove_bridge foxglove_bridge_launch.xml port:=8766 address:=0.0.0.0"
        );
    }

    #[test]
    fn command_should_share_the_hosts_network_and_memory_on_linux_and_keep_to_loopback() {
        let line = command(
            Protocol::Foxglove,
            &docker_way(Place::Alone, Reach::Loopback, true, "jazzy"),
            8765,
        );
        let said = args(&line);
        assert!(
            said.contains("--network host --ipc host disrupt-bridge:jazzy"),
            "{said}"
        );
        assert!(said.ends_with("address:=127.0.0.1"), "{said}");
        assert!(!said.contains(" -p "), "{said}");
    }

    #[test]
    fn command_should_put_a_bridge_on_a_containers_network_with_its_domain() {
        let line = command(
            Protocol::Foxglove,
            &docker_way(
                Place::Beside(talker(Network::Named("robot_default".to_owned()))),
                Reach::Loopback,
                false,
                "jazzy",
            ),
            8765,
        );
        assert_eq!(
            args(&line),
            "--context here run --rm --init --name disrupt-bridge-8765 --network robot_default -p 127.0.0.1:8765:8765 -e ROS_DOMAIN_ID=7 disrupt-bridge:jazzy bash -c source /opt/ros/jazzy/setup.bash && exec ros2 launch foxglove_bridge foxglove_bridge_launch.xml port:=8765 address:=0.0.0.0"
        );
    }

    #[test]
    fn command_should_point_a_ros_1_bridge_beside_a_container_at_its_master() {
        let mut core = talker(Network::Named("bridge".to_owned()));
        core.distro = "noetic".to_owned();
        core.version = RosVersion::One;
        core.domain = None;
        core.master = Some("http://localhost:11311".to_owned());
        let line = command(
            Protocol::Rosbridge,
            &docker_way(
                Place::Beside(core.clone()),
                Reach::Loopback,
                false,
                "noetic",
            ),
            9090,
        );
        let said = args(&line);
        assert!(
            said.contains("-e ROS_MASTER_URI=http://172.20.0.3:11311 disrupt-bridge:noetic"),
            "{said}"
        );
        assert!(
            said.ends_with("export ROS_IP=$(hostname -i | cut -d' ' -f1) && source /opt/ros/noetic/setup.bash && exec roslaunch rosbridge_server rosbridge_websocket.launch port:=9090 address:=0.0.0.0"),
            "{said}"
        );
        core.master = None;
        assert_eq!(master_of(&core, false), "http://172.20.0.3:11311");
        assert_eq!(master_of(&core, true), "http://localhost:11311");
    }

    #[test]
    fn command_should_keep_a_remote_bridge_on_the_robots_loopback_and_tunnel_to_it() {
        let ssh = Ssh {
            destination: "pi@robot.local".to_owned(),
            port: Some(2222),
        };
        let way = docker_way(
            Place::Beside(talker(Network::Host)),
            Reach::Tunnel(ssh.clone()),
            true,
            "jazzy",
        );
        let said = args(&command(Protocol::Foxglove, &way, 8765));
        assert!(said.contains("--network host --ipc host"), "{said}");
        assert!(said.ends_with("address:=127.0.0.1"), "{said}");
        assert_eq!(
            way.title(),
            "Docker on pi@robot.local, ROS 2 Jazzy beside talker"
        );
        assert_eq!(
            args(&tunnel(&ssh, 8770, 8765)),
            "-N -T -o BatchMode=yes -o ExitOnForwardFailure=yes -o ServerAliveInterval=15 -L 127.0.0.1:8770:127.0.0.1:8765 -p 2222 pi@robot.local"
        );
    }

    #[test]
    fn dockerfile_should_install_both_bridges_of_the_distro() {
        let file = dockerfile("humble");
        assert!(file.starts_with("FROM ros:humble-ros-base\n"));
        assert!(file.contains("ros-humble-foxglove-bridge ros-humble-rosbridge-server"));
    }
}
