//! A running agent program: lines of JSON to it and from it, and the last thing it
//! wrote to standard error, to say why it went.

use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdout, Command};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::Agent;

/// The longest line of standard error kept.
const MOST_SAID: usize = 300;

/// Sends lines to a program's standard input, in order.
pub(crate) type Out = mpsc::UnboundedSender<String>;

pub(crate) struct Program {
    pub(crate) agent: Agent,
    child: Child,
    pub(crate) lines: Lines<BufReader<ChildStdout>>,
    pub(crate) out: Out,
    said: Arc<Mutex<Option<String>>>,
    hearing: Option<JoinHandle<()>>,
}

impl Program {
    /// Starts the program at `path` with `args` and `env`, in the system's temporary
    /// folder so it picks up no project's instructions.
    pub(crate) fn start(
        agent: Agent,
        path: &Path,
        args: &[impl AsRef<std::ffi::OsStr>],
        env: &[(&str, &str)],
    ) -> std::io::Result<Self> {
        let mut child = Command::new(path)
            .args(args)
            .envs(env.iter().copied())
            .env("PATH", disrupt_usage_limits::child_path(path))
            .current_dir(std::env::temp_dir())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let missing = || std::io::Error::other("its standard input or output was not opened");
        let mut stdin = child.stdin.take().ok_or_else(missing)?;
        let stdout = child.stdout.take().ok_or_else(missing)?;
        let said = Arc::new(Mutex::new(None));
        let hearing = child.stderr.take().map(|stderr| {
            let said = Arc::clone(&said);
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let line = line.trim();
                    if !line.is_empty() {
                        *said.lock().unwrap_or_else(PoisonError::into_inner) =
                            Some(line.chars().take(MOST_SAID).collect());
                    }
                }
            })
        });
        let (out, mut sending) = mpsc::unbounded_channel::<String>();
        tokio::spawn(async move {
            while let Some(line) = sending.recv().await {
                let written = async {
                    stdin.write_all(line.as_bytes()).await?;
                    stdin.write_all(b"\n").await?;
                    stdin.flush().await
                };
                if written.await.is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            agent,
            child,
            lines: BufReader::new(stdout).lines(),
            out,
            said,
            hearing,
        })
    }

    /// Why the program went, once its output has ended: the last thing it wrote to
    /// standard error, if anything.
    pub(crate) async fn why_it_went(&mut self) -> String {
        if let Some(hearing) = self.hearing.take() {
            let _ = tokio::time::timeout(Duration::from_secs(1), hearing).await;
        }
        let said = self
            .said
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let name = crate::name(self.agent);
        match said {
            Some(said) => format!("{name} stopped: {said}"),
            None => format!("{name} stopped"),
        }
    }

    /// Ends the program.
    pub(crate) async fn end(mut self) {
        let _ = self.child.start_kill();
        let _ = tokio::time::timeout(Duration::from_secs(5), self.child.wait()).await;
    }
}
