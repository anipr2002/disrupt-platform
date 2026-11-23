//! A real viam-server with fake components, started for one test and stopped when the
//! test ends.
//!
//! Needs `viam-server` on the `PATH`, or its path in `VIAM_SERVER`. On macOS:
//! `brew tap viamrobotics/brews && brew install viam-server`.

#![allow(dead_code, reason = "each test file uses a different part of this")]
#![allow(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Every kind of component the connector reads, one of each.
pub const COMPONENTS: &str = r#"[
    { "name": "sensor1", "api": "rdk:component:sensor", "model": "rdk:builtin:fake" },
    { "name": "motor1", "api": "rdk:component:motor", "model": "rdk:builtin:fake" },
    { "name": "imu1", "api": "rdk:component:movement_sensor", "model": "rdk:builtin:fake" },
    { "name": "arm1", "api": "rdk:component:arm", "model": "rdk:builtin:fake" },
    { "name": "servo1", "api": "rdk:component:servo", "model": "rdk:builtin:fake" },
    { "name": "encoder1", "api": "rdk:component:encoder", "model": "rdk:builtin:fake" },
    { "name": "power1", "api": "rdk:component:power_sensor", "model": "rdk:builtin:fake" },
    { "name": "gantry1", "api": "rdk:component:gantry", "model": "rdk:builtin:fake" },
    { "name": "switch1", "api": "rdk:component:switch", "model": "rdk:builtin:fake" },
    { "name": "cam1", "api": "rdk:component:camera", "model": "rdk:builtin:fake" },
    { "name": "ctl1", "api": "rdk:component:input_controller", "model": "rdk:builtin:fake" }
]"#;

/// One of each kind of component that can be told to do something. The motor has an
/// encoder, so it knows where it is. The input controller is the kind Viam's own app
/// sends a browser's gamepad to, because the fake one refuses events from outside.
pub const MOVERS: &str = r#"[
    { "name": "encoder1", "api": "rdk:component:encoder", "model": "rdk:builtin:fake",
      "attributes": { "update_rate_msec": 10 } },
    { "name": "motor1", "api": "rdk:component:motor", "model": "rdk:builtin:fake",
      "attributes": { "encoder": "encoder1", "ticks_per_rotation": 1, "max_rpm": 1000 },
      "depends_on": ["encoder1"] },
    { "name": "servo1", "api": "rdk:component:servo", "model": "rdk:builtin:fake" },
    { "name": "base1", "api": "rdk:component:base", "model": "rdk:builtin:fake" },
    { "name": "gripper1", "api": "rdk:component:gripper", "model": "rdk:builtin:fake" },
    { "name": "arm1", "api": "rdk:component:arm", "model": "rdk:builtin:fake",
      "attributes": { "arm-model": "ur5e" } },
    { "name": "gantry1", "api": "rdk:component:gantry", "model": "rdk:builtin:fake" },
    { "name": "switch1", "api": "rdk:component:switch", "model": "rdk:builtin:fake",
      "attributes": { "position_count": 3 } },
    { "name": "button1", "api": "rdk:component:button", "model": "rdk:builtin:fake" },
    { "name": "board1", "api": "rdk:component:board", "model": "rdk:builtin:fake",
      "attributes": { "analogs": [ { "name": "out1", "pin": "13" } ] } },
    { "name": "generic1", "api": "rdk:component:generic", "model": "rdk:builtin:fake" },
    { "name": "sensor1", "api": "rdk:component:sensor", "model": "rdk:builtin:fake" },
    { "name": "pad1", "api": "rdk:component:input_controller", "model": "rdk:builtin:webgamepad" },
    { "name": "cam1", "api": "rdk:component:camera", "model": "rdk:builtin:fake" }
]"#;

/// A running viam-server. Stopped when dropped.
pub struct FakeMachine {
    /// `localhost:<port>`.
    pub address: String,
    port: u16,
    config: PathBuf,
    /// The `auth` part of the configuration, if the machine wants an API key.
    auth: Option<String>,
    /// Whether viam-server runs Disrupt's own module beside its fakes.
    module: bool,
    /// The configuration's `modules`, as JSON, when a test gives its own.
    modules: Option<String>,
    /// The configuration's `services`, as JSON, when a test gives its own.
    services: Option<String>,
    /// How long viam-server waits for a session's heartbeat, as its configuration
    /// writes it (`"6s"`), when not its default of 2 s.
    heartbeat_window: Option<String>,
    /// Where viam-server writes its log, and whether Disrupt's access service, which
    /// serves that log and the configuration, runs beside it.
    pub log_file: Option<PathBuf>,
    process: Option<Child>,
}

impl FakeMachine {
    /// Starts viam-server with `components` (a JSON list) on a free port.
    pub fn start(components: &str) -> Self {
        Self::start_with(components, None, false)
    }

    /// Starts viam-server with `components`, which may use the models of Disrupt's
    /// own module (`modules/robot`), built first if need be.
    pub fn start_with_module(components: &str) -> Self {
        Self::start_with(components, None, true)
    }

    /// Starts viam-server with `components`, refusing anyone without the API key
    /// `key_id` / `key`.
    pub fn start_with_key(components: &str, key_id: &str, key: &str) -> Self {
        let auth = format!(
            r#"{{ "handlers": [ {{ "type": "api-key", "config": {{ "keys": ["{key_id}"], "{key_id}": "{key}" }} }} ] }}"#
        );
        Self::start_with(components, Some(auth), false)
    }

    /// Starts viam-server with `components`, writing its log to a file, with Disrupt's
    /// access service (`disrupt:robot:access`) serving that log and the configuration.
    pub fn start_with_access(components: &str) -> Self {
        Self::start_with(components, None, true).logging()
    }

    /// Starts viam-server with `components` and the modules `modules` (a JSON list).
    pub fn start_with_modules(modules: &str, components: &str) -> Self {
        Self::start_from(components, None, false, Some(modules.to_owned()), None)
    }

    /// Starts viam-server with `components` and the services `services` (a JSON list).
    pub fn start_with_services(services: &str, components: &str) -> Self {
        Self::start_from(components, None, false, None, Some(services.to_owned()))
    }

    /// Starts viam-server with Disrupt's module, the services `services` (a JSON list)
    /// and `components`, which may use the module's models.
    pub fn start_with_module_and_services(services: &str, components: &str) -> Self {
        Self::start_from(components, None, true, None, Some(services.to_owned()))
    }

    fn start_with(components: &str, auth: Option<String>, module: bool) -> Self {
        Self::start_from(components, auth, module, None, None)
    }

    fn start_from(
        components: &str,
        auth: Option<String>,
        module: bool,
        modules: Option<String>,
        services: Option<String>,
    ) -> Self {
        let port = free_port();
        let config = std::env::temp_dir().join(format!("disrupt-fake-machine-{port}.json"));
        let mut machine = Self {
            address: format!("localhost:{port}"),
            port,
            config,
            auth,
            module,
            modules,
            services,
            heartbeat_window: None,
            log_file: None,
            process: None,
        };
        machine.configure(components);
        machine.resume();
        machine
    }

    /// Starts viam-server with `components`, waiting `window` (`"6s"`) for each
    /// session's heartbeat rather than its default 2 s.
    pub fn start_with_heartbeat_window(components: &str, window: &str) -> Self {
        let mut machine = Self::start_from(components, None, false, None, None);
        machine.heartbeat_window = Some(window.to_owned());
        machine.kill();
        machine.configure(components);
        machine.resume();
        machine
    }

    /// Replaces the machine's components. viam-server notices the file change itself.
    pub fn configure(&self, components: &str) {
        let auth = self
            .auth
            .as_ref()
            .map(|auth| format!(r#""auth": {auth}, "#))
            .unwrap_or_default();
        let modules = if let Some(modules) = &self.modules {
            format!(r#""modules": {modules}, "#)
        } else if self.module {
            format!(
                r#""modules": [ {{ "type": "local", "name": "disrupt", "executable_path": {:?} }} ], "#,
                robot_module()
            )
        } else {
            String::new()
        };
        let services = if let Some(services) = &self.services {
            format!(r#""services": {services}, "#)
        } else if self.log_file.is_some() {
            r#""services": [ { "name": "disrupt", "api": "rdk:service:generic", "model": "disrupt:robot:access" } ], "#.to_owned()
        } else {
            String::new()
        };
        let sessions = self
            .heartbeat_window
            .as_ref()
            .map(|window| format!(r#", "sessions": {{ "heartbeat_window": "{window}" }}"#))
            .unwrap_or_default();
        let config = format!(
            r#"{{ "network": {{ "bind_address": "localhost:{}"{sessions} }}, {auth}{modules}{services}"components": {components} }}"#,
            self.port
        );
        std::fs::write(&self.config, config).expect("the temporary folder is writable");
    }

    /// Replaces the machine's services and components. viam-server notices the file
    /// change itself.
    pub fn configure_services(&mut self, services: &str, components: &str) {
        self.services = Some(services.to_owned());
        self.configure(components);
    }

    /// The configuration file viam-server reads.
    pub fn config_path(&self) -> &PathBuf {
        &self.config
    }

    /// The same machine, started again writing its log to a file, with the access
    /// service in its configuration.
    fn logging(mut self) -> Self {
        self.kill();
        let log = std::env::temp_dir().join(format!("disrupt-fake-machine-{}.log", self.port));
        let _ = std::fs::remove_file(&log);
        self.log_file = Some(log);
        let components =
            std::fs::read_to_string(&self.config).expect("the configuration was written");
        let components: serde_json::Value =
            serde_json::from_str(&components).expect("the configuration is JSON");
        self.configure(&components["components"].to_string());
        self.resume();
        self
    }

    /// The port viam-server listens on.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// The process id of viam-server, while it runs.
    pub fn pid(&self) -> Option<u32> {
        self.process.as_ref().map(Child::id)
    }

    /// Kills viam-server at once, as a crash or a pulled cable would.
    pub fn kill(&mut self) {
        if let Some(mut process) = self.process.take() {
            let _ = process.kill();
            let _ = process.wait();
        }
    }

    /// Starts viam-server again on the same port and waits until it answers.
    pub fn resume(&mut self) {
        let program = std::env::var("VIAM_SERVER").unwrap_or_else(|_| "viam-server".to_owned());
        let mut command = Command::new(&program);
        command.arg("-config").arg(&self.config);
        // The shell service starts $SHELL; the plain one, rather than whatever the person
        // running the tests has set up.
        command.env("SHELL", "/bin/sh");
        if let Some(log) = &self.log_file {
            command.arg("-log-file").arg(log);
        }
        let process = command
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap_or_else(|error| {
                panic!(
                    "could not start {program} ({error}). These tests need viam-server: \
                     see crates/machine/tests/support/mod.rs"
                )
            });
        self.process = Some(process);
        let deadline = Instant::now() + Duration::from_secs(30);
        while TcpStream::connect(("127.0.0.1", self.port)).is_err() {
            assert!(
                Instant::now() < deadline,
                "viam-server did not start listening"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for FakeMachine {
    fn drop(&mut self) {
        self.kill();
        let _ = std::fs::remove_file(&self.config);
        if let Some(log) = &self.log_file {
            let _ = std::fs::remove_file(log);
        }
    }
}

/// Disrupt's module for viam-server, built from `modules/robot` once per test run.
/// Needs `go` on the `PATH`.
pub fn robot_module() -> PathBuf {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT
        .get_or_init(|| {
            let root = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
            let program = root.join("target/robot-module/disrupt-robot");
            let built = Command::new("go")
                .args(["build", "-o"])
                .arg(&program)
                .arg(".")
                .current_dir(root.join("modules/robot"))
                .status()
                .unwrap_or_else(|error| {
                    panic!("could not run go ({error}); these tests need Go to build modules/robot")
                });
            assert!(built.success(), "modules/robot did not build");
            program.canonicalize().expect("the module was built")
        })
        .clone()
}

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
    listener.local_addr().expect("a bound address").port()
}

/// Waits up to `limit` for `done` to say yes, checking every 20 ms.
pub async fn eventually(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if done() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    done()
}
