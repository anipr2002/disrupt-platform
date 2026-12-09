//! What Docker offers for starting a bridge: each of Docker's contexts (this
//! computer's engine, and remote ones a person reaches over `ssh://`), whether its
//! engine answers, the containers running ROS on it, and which of Disrupt's bridge
//! images it has built.
//!
//! Docker is asked through its own client, so a remote context is reached with the
//! person's own SSH setup and Disrupt keeps no keys. A container runs ROS when its
//! environment names `ROS_DISTRO`, as every image built from ROS's own does.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::Value;
use tokio::process::Command;

use super::native::RosVersion;

/// How long one context has to answer every question asked of it.
pub const ANSWER_WITHIN: Duration = Duration::from_secs(8);
/// How many contexts are asked, the current one first.
const CONTEXTS_ASKED: usize = 8;
/// The names this app gives its bridges' containers, which are not offered as ROS.
pub(crate) const BRIDGE_PREFIX: &str = "disrupt-bridge-";

/// How a bridge on a context's engine is reached from here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reach {
    /// The engine is on this computer: its port is forwarded to this computer's loopback.
    Loopback,
    /// The engine is on another computer, reached over SSH: its port is kept to that
    /// computer's loopback and carried here by `ssh -L`.
    Tunnel(Ssh),
}

/// An SSH destination, as a context's `ssh://` endpoint names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ssh {
    /// `user@host`, or `host`.
    pub destination: String,
    /// Its port, when not SSH's own.
    pub port: Option<u16>,
}

/// How a context's endpoint is reached, or why a bridge is not started over it.
pub fn reach_of(endpoint: &str) -> Result<Reach, String> {
    if endpoint.is_empty() || endpoint.starts_with("unix://") || endpoint.starts_with("npipe://") {
        return Ok(Reach::Loopback);
    }
    if let Some(rest) = endpoint.strip_prefix("ssh://") {
        let authority = rest.split('/').next().unwrap_or_default();
        let (destination, port) = match authority.rsplit_once(':') {
            Some((destination, port)) if port.chars().all(|c| c.is_ascii_digit()) => {
                (destination, port.parse().ok())
            }
            _ => (authority, None),
        };
        if destination.is_empty() {
            return Err(format!("{endpoint} names no computer"));
        }
        return Ok(Reach::Tunnel(Ssh {
            destination: destination.to_owned(),
            port,
        }));
    }
    Err(format!(
        "Reached over {}, where a bridge would be open to the network: add the computer as an ssh:// context to start one there",
        endpoint.split("://").next().unwrap_or(endpoint)
    ))
}

/// One of Docker's contexts, as `docker context ls` lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Context {
    /// Its name, given to `docker --context`.
    pub name: String,
    /// Whether it is the one Docker uses when not told.
    pub current: bool,
    /// Its endpoint, such as `unix:///var/run/docker.sock` or `ssh://pi@robot.local`.
    pub endpoint: String,
}

/// The contexts in `docker context ls --format '{{json .}}'`, the current one first.
pub fn contexts_of(text: &str) -> Vec<Context> {
    let mut contexts: Vec<Context> = text
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|context| {
            Some(Context {
                name: context["Name"].as_str()?.to_owned(),
                current: context["Current"].as_bool().unwrap_or(false),
                endpoint: context["DockerEndpoint"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            })
        })
        .collect();
    contexts.sort_by_key(|context| !context.current);
    contexts
}

/// Where a container's network is, for a bridge to start beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Network {
    /// The network of the computer its engine runs on.
    Host,
    /// A network of Docker's by name (`bridge` for Docker's default one).
    Named(String),
    /// Another container's network (`container:<id>`).
    Shared(String),
    /// No network.
    None,
}

/// A running container with ROS in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RosContainer {
    /// Its name, without Docker's leading `/`.
    pub name: String,
    /// Its image.
    pub image: String,
    /// The distribution its environment names.
    pub distro: String,
    /// ROS 1 or ROS 2.
    pub version: RosVersion,
    /// Its network.
    pub network: Network,
    /// Its address on that network, when it has one.
    pub address: Option<String>,
    /// Its `ROS_DOMAIN_ID`, when set.
    pub domain: Option<String>,
    /// Its `ROS_MASTER_URI`, when set (ROS 1).
    pub master: Option<String>,
    /// Whether its ROS keeps to its own loopback (`ROS_LOCALHOST_ONLY=1`, or a
    /// discovery range of `LOCALHOST` or `OFF`), where no other container can see it.
    pub localhost_only: bool,
}

/// The running containers with ROS in `docker inspect`'s answer, by name, leaving out
/// this app's own bridges.
pub fn containers_of(inspected: &Value) -> Vec<RosContainer> {
    let mut found: Vec<RosContainer> = inspected
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["State"]["Running"].as_bool().unwrap_or(false))
        .filter_map(|c| {
            let env: Vec<(&str, &str)> = c["Config"]["Env"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter_map(|pair| pair.split_once('='))
                .collect();
            let get = |key: &str| {
                env.iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, v)| (*v).to_owned())
                    .filter(|v| !v.is_empty())
            };
            let distro = get("ROS_DISTRO")?;
            let name = c["Name"].as_str()?.trim_start_matches('/').to_owned();
            if name.starts_with(BRIDGE_PREFIX) {
                return None;
            }
            let mode = c["HostConfig"]["NetworkMode"].as_str().unwrap_or("default");
            let networks = c["NetworkSettings"]["Networks"].as_object();
            let network = match mode {
                "host" => Network::Host,
                "none" => Network::None,
                shared if shared.starts_with("container:") => {
                    Network::Shared(shared["container:".len()..].to_owned())
                }
                "default" | "bridge" => Network::Named("bridge".to_owned()),
                named => Network::Named(named.to_owned()),
            };
            let address = match &network {
                Network::Named(net) => networks
                    .and_then(|n| n.get(net).or_else(|| n.values().next()))
                    .and_then(|n| n["IPAddress"].as_str())
                    .filter(|a| !a.is_empty())
                    .map(str::to_owned),
                _ => None,
            };
            let range = get("ROS_AUTOMATIC_DISCOVERY_RANGE").unwrap_or_default();
            Some(RosContainer {
                image: c["Config"]["Image"].as_str().unwrap_or_default().to_owned(),
                version: match get("ROS_VERSION").as_deref() {
                    Some("1") => RosVersion::One,
                    Some("2") => RosVersion::Two,
                    _ => RosVersion::of(&distro),
                },
                distro,
                network,
                address,
                domain: get("ROS_DOMAIN_ID"),
                master: get("ROS_MASTER_URI"),
                localhost_only: get("ROS_LOCALHOST_ONLY").as_deref() == Some("1")
                    || range == "LOCALHOST"
                    || range == "OFF",
                name,
            })
        })
        .collect();
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

/// What a context's engine is, from `docker info --format '{{json .}}'`: its name as a
/// person knows it, and whether a container sharing its host's network is on the
/// network of the computer it runs on (a Linux engine), or of a virtual machine's
/// (Docker Desktop, OrbStack, and any engine on a Mac or Windows).
pub fn engine_of(info: &Value, local: bool, linux_here: bool) -> (String, bool) {
    let os = info["OperatingSystem"].as_str().unwrap_or_default();
    let name = info["Name"].as_str().unwrap_or_default();
    let vm = os.contains("Docker Desktop")
        || os.contains("OrbStack")
        || name == "orbstack"
        || name == "colima"
        || name.starts_with("lima-");
    let linux = info["OSType"].as_str() == Some("linux");
    let shares_host = linux && !vm && (!local || linux_here);
    let title = if os.contains("Docker Desktop") {
        "Docker Desktop".to_owned()
    } else if os.contains("OrbStack") || name == "orbstack" {
        "OrbStack".to_owned()
    } else if os.is_empty() {
        "Docker".to_owned()
    } else {
        os.to_owned()
    };
    (title, shares_host)
}

/// The distributions whose bridge image a context has built, from
/// `docker image ls disrupt-bridge --format '{{.Tag}}'`.
pub fn built_of(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|tag| !tag.is_empty() && *tag != "<none>")
        .map(str::to_owned)
        .collect()
}

/// A context's engine, as it answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Engine {
    /// How a person knows it: `OrbStack`, `Docker Desktop`, `Ubuntu 24.04 LTS`.
    pub title: String,
    /// Whether a container on its host's network is on a real computer's network.
    pub shares_host: bool,
    /// The distributions whose bridge image it has.
    pub built: Vec<String>,
    /// Its containers running ROS.
    pub containers: Vec<RosContainer>,
}

/// A context and what its engine said, or why it said nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockerHost {
    /// The context.
    pub context: Context,
    /// How a bridge there is reached, or why one is not started there.
    pub reach: Result<Reach, String>,
    /// Its engine, or why it did not answer.
    pub engine: Result<Engine, String>,
}

/// Runs `docker --context <context> <args>`, answering its standard output or the
/// first thing it said wrong.
async fn ask(client: &Path, context: Option<&str>, args: &[&str]) -> Result<String, String> {
    let mut command = Command::new(client);
    if let Some(context) = context {
        command.args(["--context", context]);
    }
    let out = command
        .args(args)
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|e| format!("could not run {}: {e}", client.display()))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let said = String::from_utf8_lossy(&out.stderr);
        Err(said
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("Docker did not answer")
            .to_owned())
    }
}

/// What a context's engine says, within [`ANSWER_WITHIN`].
async fn engine(client: &Path, context: &Context, linux_here: bool) -> Result<Engine, String> {
    let name = Some(context.name.as_str());
    let local = matches!(reach_of(&context.endpoint), Ok(Reach::Loopback));
    let asked = async {
        let info = ask(client, name, &["info", "--format", "{{json .}}"])
            .await
            .map_err(|said| not_running(&said, local))?;
        let info: Value = serde_json::from_str(info.trim()).unwrap_or(Value::Null);
        if info["ServerVersion"].as_str().is_none_or(str::is_empty) {
            let errors = info["ServerErrors"]
                .as_array()
                .and_then(|e| e.first())
                .and_then(Value::as_str)
                .unwrap_or("Docker did not answer");
            return Err(not_running(errors, local));
        }
        let (title, shares_host) = engine_of(&info, local, linux_here);
        let ids = ask(client, name, &["ps", "-q", "--no-trunc"]).await?;
        let ids: Vec<&str> = ids.split_whitespace().collect();
        let containers = if ids.is_empty() {
            Vec::new()
        } else {
            let mut args = vec!["inspect"];
            args.extend(ids);
            let text = ask(client, name, &args).await?;
            containers_of(&serde_json::from_str(&text).unwrap_or(Value::Null))
        };
        let built = ask(
            client,
            name,
            &["image", "ls", "disrupt-bridge", "--format", "{{.Tag}}"],
        )
        .await
        .map(|text| built_of(&text))
        .unwrap_or_default();
        Ok(Engine {
            title,
            shares_host,
            built,
            containers,
        })
    };
    tokio::time::timeout(ANSWER_WITHIN, asked)
        .await
        .unwrap_or_else(|_| {
            Err(format!(
                "Did not answer within {} s",
                ANSWER_WITHIN.as_secs()
            ))
        })
}

/// Why an engine did not answer, in words a person acts on.
fn not_running(said: &str, local: bool) -> String {
    if local && (said.contains("Cannot connect") || said.contains("Is the docker daemon running")) {
        "Docker is installed but not running: start Docker Desktop or OrbStack and look again"
            .to_owned()
    } else {
        said.to_owned()
    }
}

/// Every context `client` knows, the current one first, each with what its engine
/// says. Contexts are asked at once, so a remote one that is slow holds up no other.
pub async fn survey(client: PathBuf, linux_here: bool) -> Vec<DockerHost> {
    let contexts = match ask(&client, None, &["context", "ls", "--format", "{{json .}}"]).await {
        Ok(text) => contexts_of(&text),
        Err(_) => Vec::new(),
    };
    // A client too old for contexts has only the engine it is pointed at.
    let contexts = if contexts.is_empty() {
        vec![Context {
            name: "default".to_owned(),
            current: true,
            endpoint: String::new(),
        }]
    } else {
        contexts
    };
    let asks: Vec<_> = contexts
        .into_iter()
        .take(CONTEXTS_ASKED)
        .map(|context| {
            let client = client.clone();
            tokio::spawn(async move {
                let reach = reach_of(&context.endpoint);
                let engine = match &reach {
                    Ok(_) => engine(&client, &context, linux_here).await,
                    Err(why) => Err(why.clone()),
                };
                DockerHost {
                    context,
                    reach,
                    engine,
                }
            })
        })
        .collect();
    let mut hosts = Vec::new();
    for asked in asks {
        if let Ok(host) = asked.await {
            hosts.push(host);
        }
    }
    hosts
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reach_of_should_keep_a_local_engine_on_loopback() {
        assert_eq!(reach_of("unix:///var/run/docker.sock"), Ok(Reach::Loopback));
        assert_eq!(reach_of(""), Ok(Reach::Loopback));
    }

    #[test]
    fn reach_of_should_tunnel_to_an_ssh_context_with_its_user_and_port() {
        assert_eq!(
            reach_of("ssh://pi@robot.local:2222"),
            Ok(Reach::Tunnel(Ssh {
                destination: "pi@robot.local".to_owned(),
                port: Some(2222),
            }))
        );
        assert_eq!(
            reach_of("ssh://robot"),
            Ok(Reach::Tunnel(Ssh {
                destination: "robot".to_owned(),
                port: None,
            }))
        );
    }

    #[test]
    fn reach_of_should_refuse_an_engine_reached_over_tcp() {
        let refused = reach_of("tcp://10.0.0.5:2375").expect_err("refused");
        assert!(refused.starts_with("Reached over tcp"), "{refused}");
        assert!(refused.contains("ssh://"), "{refused}");
    }

    #[test]
    fn contexts_of_should_list_the_current_context_first() {
        let text = concat!(
            r#"{"Current":false,"Description":"","DockerEndpoint":"unix:///var/run/docker.sock","Error":"","Name":"default"}"#,
            "\n",
            r#"{"Current":true,"Description":"OrbStack","DockerEndpoint":"unix:///Users/me/.orbstack/run/docker.sock","Error":"","Name":"orbstack"}"#,
            "\n",
        );
        let contexts = contexts_of(text);
        assert_eq!(contexts.len(), 2);
        assert_eq!(contexts[0].name, "orbstack");
        assert!(contexts[0].current);
        assert_eq!(contexts[1].endpoint, "unix:///var/run/docker.sock");
    }

    fn inspected(name: &str, env: &[&str], mode: &str, running: bool) -> Value {
        json!({
            "Name": format!("/{name}"),
            "State": {"Running": running},
            "Config": {"Image": "ros:jazzy-ros-base", "Env": env},
            "HostConfig": {"NetworkMode": mode},
            "NetworkSettings": {"Networks": {
                "robot_default": {"IPAddress": "172.20.0.3"},
                "bridge": {"IPAddress": "172.17.0.2"}
            }}
        })
    }

    #[test]
    fn containers_of_should_take_running_containers_whose_environment_names_ros() {
        let answer = json!([
            inspected(
                "talker",
                &["PATH=/usr/bin", "ROS_DISTRO=jazzy", "ROS_DOMAIN_ID=7"],
                "robot_default",
                true
            ),
            inspected("postgres", &["PATH=/usr/bin"], "bridge", true),
            inspected("stopped", &["ROS_DISTRO=humble"], "bridge", false),
            inspected("disrupt-bridge-8765", &["ROS_DISTRO=jazzy"], "bridge", true),
            inspected(
                "core",
                &["ROS_DISTRO=noetic", "ROS_MASTER_URI=http://core:11311"],
                "default",
                true
            ),
        ]);
        let found = containers_of(&answer);
        let names: Vec<&str> = found.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["core", "talker"]);
        let core = &found[0];
        assert_eq!(core.version, RosVersion::One);
        assert_eq!(core.network, Network::Named("bridge".to_owned()));
        assert_eq!(core.address.as_deref(), Some("172.17.0.2"));
        assert_eq!(core.master.as_deref(), Some("http://core:11311"));
        let talker = &found[1];
        assert_eq!(talker.version, RosVersion::Two);
        assert_eq!(talker.network, Network::Named("robot_default".to_owned()));
        assert_eq!(talker.address.as_deref(), Some("172.20.0.3"));
        assert_eq!(talker.domain.as_deref(), Some("7"));
        assert!(!talker.localhost_only);
    }

    #[test]
    fn containers_of_should_know_host_shared_and_localhost_only_containers() {
        let answer = json!([
            inspected(
                "a",
                &["ROS_DISTRO=jazzy", "ROS_LOCALHOST_ONLY=1"],
                "host",
                true
            ),
            inspected(
                "b",
                &[
                    "ROS_DISTRO=jazzy",
                    "ROS_AUTOMATIC_DISCOVERY_RANGE=LOCALHOST"
                ],
                "container:abc",
                true
            ),
            inspected("c", &["ROS_DISTRO=jazzy"], "none", true),
        ]);
        let found = containers_of(&answer);
        assert_eq!(found[0].network, Network::Host);
        assert!(found[0].localhost_only);
        assert_eq!(found[1].network, Network::Shared("abc".to_owned()));
        assert!(found[1].localhost_only);
        assert_eq!(found[2].network, Network::None);
        assert_eq!(found[2].address, None);
    }

    #[test]
    fn engine_of_should_share_the_host_network_only_on_a_linux_computer() {
        let ubuntu =
            json!({"OSType": "linux", "OperatingSystem": "Ubuntu 24.04 LTS", "Name": "robot"});
        let orbstack =
            json!({"OSType": "linux", "OperatingSystem": "OrbStack", "Name": "orbstack"});
        let desktop = json!({"OSType": "linux", "OperatingSystem": "Docker Desktop", "Name": "docker-desktop"});
        let colima =
            json!({"OSType": "linux", "OperatingSystem": "Ubuntu 24.04 LTS", "Name": "colima"});
        // A remote Linux engine is on the robot's own network.
        assert_eq!(
            engine_of(&ubuntu, false, false),
            ("Ubuntu 24.04 LTS".to_owned(), true)
        );
        // On this computer, only when this computer is Linux.
        assert!(engine_of(&ubuntu, true, true).1);
        assert!(!engine_of(&ubuntu, true, false).1);
        assert_eq!(
            engine_of(&orbstack, true, false),
            ("OrbStack".to_owned(), false)
        );
        assert_eq!(
            engine_of(&desktop, true, true),
            ("Docker Desktop".to_owned(), false)
        );
        assert!(!engine_of(&colima, false, false).1);
    }

    #[test]
    fn built_of_should_take_each_tag() {
        assert_eq!(built_of("jazzy\nnoetic\n<none>\n\n"), ["jazzy", "noetic"]);
    }

    /// A Docker client that answers as `script` says, for the survey's tests.
    fn fake_docker(dir: &Path, script: &str) -> PathBuf {
        let path = dir.join("docker");
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).expect("written");
        let made = std::process::Command::new("chmod")
            .args(["+x", &path.display().to_string()])
            .status()
            .expect("chmod");
        assert!(made.success());
        path
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn survey_should_ask_each_context_and_say_why_one_did_not_answer() {
        let dir = tempfile::tempdir().expect("made");
        let client = fake_docker(
            dir.path(),
            r#"
if [ "$1" = context ]; then
  echo '{"Current":true,"DockerEndpoint":"unix:///run/docker.sock","Name":"here"}'
  echo '{"Current":false,"DockerEndpoint":"ssh://pi@robot","Name":"robot"}'
  echo '{"Current":false,"DockerEndpoint":"tcp://10.0.0.9:2375","Name":"open"}'
  exit 0
fi
case "$2" in
  robot) echo "ssh: connect to host robot port 22: Connection refused" >&2; exit 1 ;;
esac
case "$3" in
  info) echo '{"ServerVersion":"27.0","OSType":"linux","OperatingSystem":"OrbStack","Name":"orbstack"}' ;;
  ps) echo abc123 ;;
  inspect) echo '[{"Name":"/talker","State":{"Running":true},"Config":{"Image":"ros:jazzy","Env":["ROS_DISTRO=jazzy"]},"HostConfig":{"NetworkMode":"demo"},"NetworkSettings":{"Networks":{"demo":{"IPAddress":"172.30.0.2"}}}}]' ;;
  image) echo jazzy ;;
esac
"#,
        );
        let hosts = survey(client, false).await;
        assert_eq!(hosts.len(), 3);
        let here = hosts[0].engine.as_ref().expect("answered");
        assert_eq!(here.title, "OrbStack");
        assert_eq!(here.built, ["jazzy"]);
        assert_eq!(here.containers[0].name, "talker");
        assert_eq!(
            hosts[1].engine.as_ref().expect_err("refused"),
            "ssh: connect to host robot port 22: Connection refused"
        );
        assert!(hosts[2].reach.is_err());
        assert!(hosts[2].engine.is_err());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn survey_should_say_docker_is_not_running_in_words_to_act_on() {
        let dir = tempfile::tempdir().expect("made");
        let client = fake_docker(
            dir.path(),
            r#"
[ "$1" = context ] && exit 1
echo "Cannot connect to the Docker daemon at unix:///var/run/docker.sock. Is the docker daemon running?" >&2
exit 1
"#,
        );
        let hosts = survey(client, false).await;
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].context.name, "default");
        assert!(
            hosts[0]
                .engine
                .as_ref()
                .expect_err("not running")
                .starts_with("Docker is installed but not running")
        );
    }
}
