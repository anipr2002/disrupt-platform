//! Talking to an agent's program over its standard input and output, one JSON message
//! a line, as both Claude Code's control protocol and Codex's app server do.

use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

use crate::LimitsError;
use crate::locate::child_path;

/// How long a program is let finish what it started once it has answered, before it
/// is stopped. Codex starts fetching its plugins with git at launch, and stopping it
/// in the middle can leave ssh waiting on the SSH agent.
const WIND_DOWN: Duration = Duration::from_secs(60);

/// The most of a program's standard error kept to say why it stopped.
const MOST_SAID: usize = 300;

/// A program being talked to.
pub(crate) struct Talk {
    program: &'static str,
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Lines<BufReader<ChildStdout>>,
    /// The last line the program wrote to its standard error.
    said: Arc<Mutex<Option<String>>>,
    /// Reads its standard error into `said`, and ends when the program closes it.
    hearing: Option<tokio::task::JoinHandle<()>>,
}

impl Talk {
    /// Starts `path`, which is the agent's program `program`, with `args` and `env`, in
    /// the system's temporary folder so that nothing of any project is read.
    pub(crate) fn start(
        program: &'static str,
        path: &Path,
        args: &[&str],
        env: &[(&str, &str)],
    ) -> Result<Self, LimitsError> {
        let mut child = Command::new(path)
            .args(args)
            .envs(env.iter().copied())
            .env("PATH", child_path(path))
            .current_dir(std::env::temp_dir())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| LimitsError::Start {
                program,
                reason: e.to_string(),
            })?;
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(LimitsError::Start {
                program,
                reason: "its standard streams were not opened".into(),
            });
        };
        let said = Arc::new(Mutex::new(None));
        let keeping = Arc::clone(&said);
        let hearing = tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let line = line.trim();
                if !line.is_empty() {
                    let kept: String = line.chars().take(MOST_SAID).collect();
                    *keeping.lock().unwrap_or_else(PoisonError::into_inner) = Some(kept);
                }
            }
        });
        Ok(Self {
            program,
            child,
            stdin: Some(stdin),
            lines: BufReader::new(stdout).lines(),
            said,
            hearing: Some(hearing),
        })
    }

    /// Writes `message` as one line.
    pub(crate) async fn send(&mut self, message: &Value) -> Result<(), LimitsError> {
        let mut line = message.to_string();
        line.push('\n');
        let written = match self.stdin.as_mut() {
            Some(stdin) => match stdin.write_all(line.as_bytes()).await {
                Ok(()) => stdin.flush().await,
                Err(e) => Err(e),
            },
            None => return Err(self.stopped()),
        };
        written.map_err(|_| self.stopped())
    }

    /// Reads lines until `pick` takes one, passing over lines that are not JSON.
    pub(crate) async fn until<T>(
        &mut self,
        mut pick: impl FnMut(Value) -> Option<T>,
    ) -> Result<T, LimitsError> {
        loop {
            match self.lines.next_line().await {
                Ok(Some(line)) => {
                    if let Ok(message) = serde_json::from_str::<Value>(&line)
                        && let Some(picked) = pick(message)
                    {
                        return Ok(picked);
                    }
                }
                Ok(None) | Err(_) => {
                    // Its last words may still be on their way through standard error,
                    // which a program that ended has closed or soon will.
                    if let Some(hearing) = self.hearing.take() {
                        let _ = tokio::time::timeout(Duration::from_secs(1), hearing).await;
                    }
                    return Err(self.stopped());
                }
            }
        }
    }

    /// Closes the program's standard input, which tells both agents to end, and stops
    /// it if it has not ended after [`WIND_DOWN`].
    pub(crate) fn finish(mut self) {
        self.stdin = None;
        let mut child = self.child;
        tokio::spawn(async move {
            if tokio::time::timeout(WIND_DOWN, child.wait()).await.is_err() {
                let _ = child.kill().await;
            }
        });
    }

    fn stopped(&self) -> LimitsError {
        LimitsError::Stopped {
            program: self.program,
            said: self
                .said
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
        }
    }
}

/// Ends `talk` and gives what it answered, or that it did not answer within `within`.
pub(crate) fn settle<T>(
    talk: Talk,
    within: Duration,
    answer: Result<Result<T, LimitsError>, tokio::time::error::Elapsed>,
) -> Result<T, LimitsError> {
    let program = talk.program;
    talk.finish();
    answer.unwrap_or(Err(LimitsError::NoAnswer {
        program,
        seconds: within.as_secs().max(1),
    }))
}
