//! A real PostgreSQL in Docker, for the tests of a catalogue kept there: one container
//! for the tests of a binary that are running, removed when the last lets go of it (and
//! by itself after half an hour), and a database of its own for each test.
//! `DISRUPT_SKIP_POSTGRES=1` skips these tests on a computer without Docker.

use std::net::TcpStream;
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use disrupt_platform_server::Database;

const IMAGE: &str = "postgres:16";
const PASSWORD: &str = "disrupt-test";

pub struct Postgres {
    name: String,
    port: u16,
}

static SHARED: Mutex<Weak<Postgres>> = Mutex::new(Weak::new());

fn docker(args: &[&str]) -> Result<String, String> {
    let out = Command::new("docker")
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}

/// The PostgreSQL the running tests share, or `None` when `DISRUPT_SKIP_POSTGRES` is set.
pub fn postgres() -> Option<Arc<Postgres>> {
    if std::env::var_os("DISRUPT_SKIP_POSTGRES").is_some() {
        eprintln!("DISRUPT_SKIP_POSTGRES is set: skipped");
        return None;
    }
    let mut shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(running) = shared.upgrade() {
        return Some(running);
    }
    let started = Arc::new(Postgres::start());
    *shared = Arc::downgrade(&started);
    Some(started)
}

impl Postgres {
    fn start() -> Self {
        let name = format!("disrupt-platform-postgres-{}", super::minio::fresh());
        docker(&[
            "run",
            "--detach",
            "--rm",
            "--name",
            &name,
            "--label",
            "disrupt.test=platform-postgres",
            "--memory",
            "256m",
            "--publish",
            "127.0.0.1::5432",
            "--env",
            &format!("POSTGRES_PASSWORD={PASSWORD}"),
            "--entrypoint",
            "timeout",
            IMAGE,
            "1800",
            "docker-entrypoint.sh",
            "postgres",
            "-c",
            "fsync=off",
        ])
        .expect("docker, which these tests need (DISRUPT_SKIP_POSTGRES=1 skips them)");
        let port = docker(&["port", &name, "5432/tcp"]).expect("its port");
        let port: u16 = port
            .lines()
            .find(|line| line.starts_with("127.0.0.1"))
            .and_then(|line| line.rsplit(':').next())
            .and_then(|port| port.parse().ok())
            .expect("a port on loopback");
        // While it first sets itself up it answers only on its own socket; once psql
        // reaches it over TCP inside the container, it is the server that stays.
        let until = Instant::now() + Duration::from_secs(60);
        while docker(&[
            "exec",
            &name,
            "psql",
            "-h",
            "127.0.0.1",
            "-U",
            "postgres",
            "-c",
            "SELECT 1",
        ])
        .is_err()
            || TcpStream::connect(("127.0.0.1", port)).is_err()
        {
            assert!(Instant::now() < until, "PostgreSQL did not start");
            std::thread::sleep(Duration::from_millis(200));
        }
        Self { name, port }
    }

    /// A new, empty database of its own.
    pub fn database(&self) -> Database {
        let name = format!("t_{}", super::minio::fresh().to_lowercase());
        docker(&[
            "exec",
            &self.name,
            "psql",
            "-h",
            "127.0.0.1",
            "-U",
            "postgres",
            "-c",
            &format!("CREATE DATABASE {name}"),
        ])
        .expect("a database");
        Database(format!(
            "postgres://postgres:{PASSWORD}@127.0.0.1:{}/{name}",
            self.port
        ))
    }
}

impl Drop for Postgres {
    fn drop(&mut self) {
        let _ = docker(&["rm", "--force", &self.name]);
    }
}
