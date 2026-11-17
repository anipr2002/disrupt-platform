//! The machines this app made: each one a viam-server configuration file in one folder
//! on this computer, which [`Connector::run`](crate::Connector::run) starts when the
//! machine is opened.
//!
//! A machine made with simulated parts gets one of viam-server's fake components of
//! each kind the app can drive, so every page has something real to show without any
//! hardware. One made with no parts is an empty viam-server, for hardware plugged into
//! this computer, to be filled in on its configuration.
//!
//! Each machine serves on `localhost` only, on a port of its own, so this computer is
//! the only one that can reach it until its configuration says otherwise.

use std::path::{Path, PathBuf};

use crate::MachineError;
use crate::local::address_of;

/// The longest name a machine may have, in characters.
pub const LONGEST_NAME: usize = 64;

/// The first port a new machine is given, viam-server's own default.
const FIRST_PORT: u16 = 8080;
/// How many ports from [`FIRST_PORT`] are tried before asking the system for any free one.
const PORTS_TRIED: u16 = 100;

/// What a new machine starts with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Parts {
    /// One of viam-server's fake components of each kind this app drives.
    Simulated,
    /// Nothing: an empty viam-server.
    None,
}

/// One machine this app made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MadeMachine {
    /// What it is called, which is also its file's name without `.json`.
    pub name: String,
    /// Its configuration file.
    pub config: PathBuf,
    /// Where viam-server serves it, from the configuration; `None` when the file cannot
    /// be read as one.
    pub address: Option<String>,
    /// The names of the components in its configuration, in the order written.
    pub components: Vec<String>,
    /// Why its file cannot be read as a configuration, if it cannot.
    pub problem: Option<String>,
}

/// The folder the machines this app made are kept in, or none at all.
#[derive(Debug, Clone)]
pub struct MadeMachines {
    folder: Option<PathBuf>,
}

impl MadeMachines {
    /// Machines kept in `folder`, which is made when the first machine is.
    pub fn at(folder: &Path) -> Self {
        Self {
            folder: Some(folder.to_owned()),
        }
    }

    /// No folder: nothing is listed and nothing can be made.
    pub fn off() -> Self {
        Self { folder: None }
    }

    /// Where machines are kept, if anywhere.
    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    fn folder_or_refuse(&self) -> Result<&Path, MachineError> {
        self.folder.as_deref().ok_or(MachineError::NoFolder)
    }

    /// Every machine in the folder, by name, ignoring case. A folder not made yet holds
    /// none. Reads files, so it does not belong on an async thread.
    pub fn list(&self) -> Result<Vec<MadeMachine>, MachineError> {
        let Some(folder) = self.folder.as_deref() else {
            return Ok(Vec::new());
        };
        let entries = match std::fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(files("read", folder, &error)),
        };
        let mut machines: Vec<MadeMachine> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter_map(|path| {
                let name = name_of(&path)?;
                Some(read(name, path))
            })
            .collect();
        machines.sort_by_key(|machine| machine.name.to_lowercase());
        Ok(machines)
    }

    /// Makes a machine called `name`, with `parts`, on a port no other machine here has
    /// and nothing on this computer holds now. Refuses a name that is taken, even in
    /// another case, since macOS does not tell such file names apart.
    pub fn make(&self, name: &str, parts: Parts) -> Result<MadeMachine, MachineError> {
        let folder = self.folder_or_refuse()?;
        let name = check_name(name)?;
        let others = self.list()?;
        if let Some(other) = others
            .iter()
            .find(|other| other.name.eq_ignore_ascii_case(name))
        {
            return Err(MachineError::BadName {
                reason: format!("there is a machine called {} already", other.name),
            });
        }
        let taken: Vec<u16> = others
            .iter()
            .filter_map(|other| other.address.as_deref().and_then(port_of))
            .collect();
        let port = pick_port(&taken, is_free)?;

        std::fs::create_dir_all(folder).map_err(|error| files("make", folder, &error))?;
        let config = folder.join(format!("{name}.json"));
        let text = configuration(port, parts);
        // Never over another file, even one that appeared since the list was read.
        let written = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&config)
            .and_then(|mut file| std::io::Write::write_all(&mut file, text.as_bytes()));
        if let Err(error) = written {
            return Err(files("write", &config, &error));
        }
        Ok(read(name.to_owned(), config))
    }

    /// Deletes the machine called `name`: its configuration file, which nothing else
    /// keeps a copy of.
    pub fn delete(&self, name: &str) -> Result<(), MachineError> {
        let machine = self.find(name)?;
        std::fs::remove_file(&machine.config)
            .map_err(|error| files("delete", &machine.config, &error))
    }

    /// The machine called `name`, ignoring case.
    pub fn find(&self, name: &str) -> Result<MadeMachine, MachineError> {
        self.folder_or_refuse()?;
        self.list()?
            .into_iter()
            .find(|machine| machine.name.eq_ignore_ascii_case(name.trim()))
            .ok_or_else(|| MachineError::UnknownMachine {
                name: name.trim().to_owned(),
            })
    }
}

/// The machine's name from its file's, or `None` for a file that is not a machine's.
fn name_of(path: &Path) -> Option<String> {
    if path.extension()? != "json" || !path.is_file() {
        return None;
    }
    let name = path.file_stem()?.to_str()?;
    check_name(name).ok().map(str::to_owned)
}

/// The machine in `config`, as much of it as can be read.
fn read(name: String, config: PathBuf) -> MadeMachine {
    let text = match std::fs::read_to_string(&config) {
        Ok(text) => text,
        Err(error) => {
            return MadeMachine {
                name,
                problem: Some(files("read", &config, &error).to_string()),
                config,
                address: None,
                components: Vec::new(),
            };
        }
    };
    match address_of(&text) {
        Ok(address) => MadeMachine {
            name,
            config,
            address: Some(address),
            components: components_of(&text),
            problem: None,
        },
        Err(error) => MadeMachine {
            name,
            config,
            address: None,
            components: Vec::new(),
            problem: Some(error.to_string()),
        },
    }
}

/// The names of the components in a configuration, in the order written.
fn components_of(config: &str) -> Vec<String> {
    let Ok(config) = serde_json::from_str::<serde_json::Value>(config) else {
        return Vec::new();
    };
    config
        .get("components")
        .and_then(serde_json::Value::as_array)
        .map(|components| {
            components
                .iter()
                .filter_map(|component| component.get("name")?.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// `name` without the spaces around it, if it can name a machine: letters, digits,
/// spaces, hyphens and underscores, starting with a letter or a digit. It becomes a
/// file's name, so nothing that means something to a file system is let through.
pub fn check_name(name: &str) -> Result<&str, MachineError> {
    let name = name.trim();
    let refuse = |reason: &str| {
        Err(MachineError::BadName {
            reason: reason.to_owned(),
        })
    };
    let Some(first) = name.chars().next() else {
        return refuse("a machine needs a name");
    };
    if name.chars().count() > LONGEST_NAME {
        return refuse("a machine's name can be at most 64 characters");
    }
    if !first.is_ascii_alphanumeric() {
        return refuse("a machine's name starts with a letter or a digit");
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_'))
    {
        return refuse("a machine's name can hold only letters, digits, spaces, - and _");
    }
    Ok(name)
}

/// The port in an address such as `localhost:8080`.
fn port_of(address: &str) -> Option<u16> {
    address.rsplit_once(':')?.1.parse().ok()
}

/// Whether nothing on this computer listens on `port` now. Binding alone does not
/// say: the system lets a socket bind `127.0.0.1` beside another program listening on
/// every address, which is what would then answer at `localhost`. So nothing may
/// answer there either, over IPv4 or IPv6.
fn is_free(port: u16) -> bool {
    let answers = |ip: std::net::IpAddr| {
        std::net::TcpStream::connect_timeout(
            &std::net::SocketAddr::new(ip, port),
            std::time::Duration::from_millis(100),
        )
        .is_ok()
    };
    !answers(std::net::Ipv4Addr::LOCALHOST.into())
        && !answers(std::net::Ipv6Addr::LOCALHOST.into())
        && std::net::TcpListener::bind(("127.0.0.1", port)).is_ok()
}

/// The first port from 8080 that is not `taken` and that `free` says nothing holds,
/// else any port the system says is free.
fn pick_port(taken: &[u16], free: impl Fn(u16) -> bool) -> Result<u16, MachineError> {
    if let Some(port) =
        (FIRST_PORT..FIRST_PORT + PORTS_TRIED).find(|port| !taken.contains(port) && free(*port))
    {
        return Ok(port);
    }
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .and_then(|listener| listener.local_addr())
        .map(|address| address.port())
        .map_err(|error| MachineError::Files {
            reason: format!("cannot find a free port: {error}"),
        })
}

/// The configuration of a new machine serving on `port`, written as people read it.
fn configuration(port: u16, parts: Parts) -> String {
    let components = match parts {
        Parts::Simulated => simulated_parts(),
        Parts::None => Vec::new(),
    };
    let config = serde_json::json!({
        "network": { "bind_address": format!("localhost:{port}") },
        "components": components,
    });
    let mut text = serde_json::to_string_pretty(&config).unwrap_or_default();
    text.push('\n');
    text
}

/// One fake component of each kind the control panel drives, plus the sensors, a
/// camera and a generic component for DoCommand. The motor counts its turns with the encoder,
/// so it can be told to go to a position.
fn simulated_parts() -> Vec<serde_json::Value> {
    let fake = |name: &str, api: &str| {
        serde_json::json!({
            "name": name,
            "api": format!("rdk:component:{api}"),
            "model": "rdk:builtin:fake",
        })
    };
    vec![
        fake("sensor-1", "sensor"),
        serde_json::json!({
            "name": "encoder-1",
            "api": "rdk:component:encoder",
            "model": "rdk:builtin:fake",
            "attributes": { "update_rate_msec": 10 },
        }),
        serde_json::json!({
            "name": "motor-1",
            "api": "rdk:component:motor",
            "model": "rdk:builtin:fake",
            "attributes": { "encoder": "encoder-1", "ticks_per_rotation": 1, "max_rpm": 1000 },
            "depends_on": ["encoder-1"],
        }),
        fake("servo-1", "servo"),
        fake("base-1", "base"),
        fake("gripper-1", "gripper"),
        fake("arm-1", "arm"),
        fake("movement-sensor-1", "movement_sensor"),
        fake("power-sensor-1", "power_sensor"),
        fake("camera-1", "camera"),
        fake("gantry-1", "gantry"),
        fake("switch-1", "switch"),
        fake("button-1", "button"),
        serde_json::json!({
            "name": "board-1",
            "api": "rdk:component:board",
            "model": "rdk:builtin:fake",
            "attributes": { "analogs": [{ "name": "out-1", "pin": "13" }] },
        }),
        fake("generic-1", "generic"),
        serde_json::json!({
            "name": "gamepad-1",
            "api": "rdk:component:input_controller",
            "model": "rdk:builtin:webgamepad",
        }),
    ]
}

/// A file operation that failed, in words.
fn files(doing: &str, path: &Path, error: &std::io::Error) -> MachineError {
    MachineError::Files {
        reason: format!("cannot {doing} {}: {error}", path.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> (tempfile::TempDir, MadeMachines) {
        let dir = tempfile::tempdir().expect("temporary folder");
        let machines = MadeMachines::at(&dir.path().join("machines"));
        (dir, machines)
    }

    fn config_of(machine: &MadeMachine) -> serde_json::Value {
        let text = std::fs::read_to_string(&machine.config).expect("the file was written");
        serde_json::from_str(&text).expect("the file is JSON")
    }

    #[test]
    fn list_should_be_empty_before_the_folder_is_made() {
        let (_dir, machines) = folder();

        assert_eq!(machines.list().expect("listed"), Vec::new());
    }

    #[test]
    fn make_should_write_a_configuration_named_for_the_machine() {
        let (dir, machines) = folder();

        let made = machines.make("bench arm", Parts::None).expect("made");

        assert_eq!(made.name, "bench arm");
        assert_eq!(
            made.config,
            dir.path().join("machines").join("bench arm.json")
        );
        assert!(made.config.is_file());
    }

    #[test]
    fn make_should_serve_the_machine_on_localhost_only() {
        let (_dir, machines) = folder();

        let made = machines.make("arm", Parts::None).expect("made");

        let bound = config_of(&made)["network"]["bind_address"]
            .as_str()
            .expect("a bind address")
            .to_owned();
        assert!(bound.starts_with("localhost:"), "{bound}");
        assert_eq!(made.address.as_deref(), Some(bound.as_str()));
    }

    #[test]
    fn make_should_give_simulated_parts_one_fake_of_each_kind() {
        let (_dir, machines) = folder();

        let made = machines.make("sim", Parts::Simulated).expect("made");

        let config = config_of(&made);
        let apis: Vec<&str> = config["components"]
            .as_array()
            .expect("components")
            .iter()
            .filter_map(|component| component["api"].as_str())
            .collect();
        for kind in [
            "motor",
            "servo",
            "base",
            "gripper",
            "arm",
            "gantry",
            "switch",
            "button",
            "board",
            "camera",
            "sensor",
            "movement_sensor",
            "power_sensor",
            "encoder",
            "generic",
            "input_controller",
        ] {
            assert!(
                apis.contains(&format!("rdk:component:{kind}").as_str()),
                "{kind}"
            );
        }
        assert_eq!(made.components.len(), apis.len());
    }

    #[test]
    fn make_should_give_no_parts_an_empty_machine() {
        let (_dir, machines) = folder();

        let made = machines.make("empty", Parts::None).expect("made");

        assert_eq!(config_of(&made)["components"], serde_json::json!([]));
        assert!(made.components.is_empty());
    }

    #[test]
    fn make_should_refuse_a_name_taken_in_any_case() {
        let (_dir, machines) = folder();
        machines.make("Arm", Parts::None).expect("made");

        let error = machines.make("arm", Parts::None).expect_err("taken");

        assert_eq!(error.to_string(), "there is a machine called Arm already");
    }

    #[test]
    fn make_should_give_each_machine_a_port_of_its_own() {
        let (_dir, machines) = folder();

        let first = machines.make("one", Parts::None).expect("made");
        let second = machines.make("two", Parts::None).expect("made");

        assert_ne!(first.address, second.address);
    }

    #[test]
    fn make_should_refuse_without_a_folder() {
        let error = MadeMachines::off()
            .make("arm", Parts::None)
            .expect_err("nowhere to keep it");

        assert_eq!(error, MachineError::NoFolder);
    }

    #[test]
    fn list_should_name_machines_alphabetically_ignoring_case() {
        let (_dir, machines) = folder();
        for name in ["delta", "Bravo", "alpha"] {
            machines.make(name, Parts::None).expect("made");
        }

        let names: Vec<String> = machines
            .list()
            .expect("listed")
            .into_iter()
            .map(|machine| machine.name)
            .collect();

        assert_eq!(names, ["alpha", "Bravo", "delta"]);
    }

    #[test]
    fn list_should_pass_over_files_that_are_not_machines() {
        let (dir, machines) = folder();
        machines.make("arm", Parts::None).expect("made");
        let kept = dir.path().join("machines");
        std::fs::write(kept.join("notes.txt"), "not a machine").expect("written");
        std::fs::write(kept.join(".hidden.json"), "{}").expect("written");

        let names: Vec<String> = machines
            .list()
            .expect("listed")
            .into_iter()
            .map(|machine| machine.name)
            .collect();

        assert_eq!(names, ["arm"]);
    }

    #[test]
    fn list_should_say_what_is_wrong_with_a_file_that_is_not_a_configuration() {
        let (dir, machines) = folder();
        machines.make("arm", Parts::None).expect("made");
        std::fs::write(dir.path().join("machines").join("arm.json"), "not json").expect("written");

        let listed = machines.list().expect("listed");

        assert_eq!(listed[0].address, None);
        assert!(
            listed[0]
                .problem
                .as_deref()
                .is_some_and(|p| p.starts_with("not JSON")),
            "{:?}",
            listed[0].problem
        );
    }

    #[test]
    fn delete_should_remove_the_machine_s_file() {
        let (_dir, machines) = folder();
        let made = machines.make("arm", Parts::None).expect("made");

        machines.delete("ARM").expect("deleted");

        assert!(!made.config.exists());
        assert_eq!(machines.list().expect("listed"), Vec::new());
    }

    #[test]
    fn delete_should_refuse_a_machine_that_does_not_exist() {
        let (_dir, machines) = folder();

        let error = machines.delete("arm").expect_err("nothing to delete");

        assert_eq!(
            error,
            MachineError::UnknownMachine {
                name: "arm".to_owned()
            }
        );
    }

    #[test]
    fn check_name_should_trim_the_spaces_around_a_name() {
        assert_eq!(check_name("  bench arm ").expect("a name"), "bench arm");
    }

    #[test]
    fn check_name_should_refuse_an_empty_name() {
        assert!(check_name("   ").is_err());
    }

    #[test]
    fn check_name_should_refuse_what_could_leave_the_folder() {
        for name in ["../arm", "arm/one", ".arm", "arm\\one", "-arm"] {
            assert!(check_name(name).is_err(), "{name}");
        }
    }

    #[test]
    fn check_name_should_refuse_a_name_longer_than_the_limit() {
        let long = "a".repeat(LONGEST_NAME + 1);

        assert!(check_name(&long).is_err());
        assert!(check_name(&long[1..]).is_ok());
    }

    #[test]
    fn is_free_should_be_false_for_a_port_another_program_listens_on_everywhere() {
        // As a dev server does: on every address, IPv6 and IPv4 alike.
        let listener = std::net::TcpListener::bind("[::]:0").expect("a free port");
        let port = listener.local_addr().expect("bound").port();

        assert!(!is_free(port));
    }

    #[test]
    fn is_free_should_be_true_for_a_port_nothing_holds() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
        let port = listener.local_addr().expect("bound").port();
        drop(listener);

        assert!(is_free(port));
    }

    #[test]
    fn pick_port_should_start_at_viam_server_s_default() {
        assert_eq!(pick_port(&[], |_| true).expect("a port"), 8080);
    }

    #[test]
    fn pick_port_should_pass_over_ports_taken_or_held() {
        let port = pick_port(&[8080, 8081], |port| port != 8082).expect("a port");

        assert_eq!(port, 8083);
    }

    #[test]
    fn pick_port_should_ask_the_system_when_every_port_tried_is_held() {
        let port = pick_port(&[], |_| false).expect("a port");

        assert!(port != 0 && !(FIRST_PORT..FIRST_PORT + PORTS_TRIED).contains(&port));
    }
}
