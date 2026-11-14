//! Where agents reach the tools: a Unix socket in this app's data folder that only the
//! user running the app can open, and a bridge from an agent's standard input and
//! output to that socket.
//!
//! Agents start MCP servers as programs and talk to them over standard input and
//! output. The app is already running, so the program they start is this app's own
//! binary with the argument `mcp`, which only copies bytes between the agent and the
//! socket. Everything that decides what an agent may do stays in the running app.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rmcp::ServiceExt;
use tokio::net::{UnixListener, UnixStream};

use crate::desk::Desk;
use crate::tools::Tools;

/// The desktop app's identifier, which names its data folder.
const APP_ID: &str = "dev.disrupt.desktop";
/// The socket's file name in that folder.
const SOCKET: &str = "agent.sock";

/// Why agents cannot be served, or a bridge cannot reach the app.
#[derive(Debug, thiserror::Error)]
pub enum AgentError {
    /// The data folder could not be found: no home folder is set.
    #[error("cannot tell where this app keeps its data: HOME is not set")]
    NoHome,
    /// `mcp` was given arguments it does not take.
    #[error("usage: mcp [--socket <path>]")]
    Usage,
    /// Another copy of the app is already serving agents at this socket.
    #[error("another copy of Disrupt is already serving agents at {0}")]
    InUse(PathBuf),
    /// Nothing is serving agents at this socket: the app is not running.
    #[error("Disrupt is not running, or not serving agents at {path}: {reason}")]
    NotRunning {
        /// The socket tried.
        path: PathBuf,
        /// What connecting said.
        reason: std::io::Error,
    },
    /// The socket or its folder could not be made, or reading or writing failed.
    #[error("{what}: {reason}")]
    Io {
        /// What was being done.
        what: String,
        /// Why it failed.
        reason: std::io::Error,
    },
}

fn io(what: impl Into<String>) -> impl FnOnce(std::io::Error) -> AgentError {
    let what = what.into();
    move |reason| AgentError::Io { what, reason }
}

/// Where the desktop app serves agents: `agent.sock` in its data folder, the folder
/// Tauri gives it (`~/Library/Application Support/dev.disrupt.desktop` on macOS,
/// `$XDG_DATA_HOME/dev.disrupt.desktop` or `~/.local/share/dev.disrupt.desktop` on Linux).
pub fn default_socket() -> Result<PathBuf, AgentError> {
    let home = std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .ok_or(AgentError::NoHome)?;
    let data = if cfg!(target_os = "macos") {
        PathBuf::from(home).join("Library/Application Support")
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .filter(|d| !d.is_empty())
            .map_or_else(|| PathBuf::from(home).join(".local/share"), PathBuf::from)
    };
    Ok(data.join(APP_ID).join(SOCKET))
}

/// Opens the socket at `path` for agents. The socket itself is made private to this
/// user. Its folder is too when this made it or it is the app's own data folder; a
/// folder that was already there, such as the system's temporary folder, is left as it
/// was.
///
/// A socket file left by a copy of the app that has gone is replaced. One that still
/// answers belongs to a copy that is running, and is left alone.
pub async fn listen(path: &Path) -> Result<UnixListener, AgentError> {
    if let Some(folder) = path.parent() {
        let made = !tokio::fs::try_exists(folder).await.unwrap_or(false);
        if made {
            tokio::fs::create_dir_all(folder)
                .await
                .map_err(io(format!("could not make {}", folder.display())))?;
        }
        let own = default_socket().ok().as_deref().and_then(Path::parent) == Some(folder);
        if made || own {
            tokio::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))
                .await
                .map_err(io(format!("could not make {} private", folder.display())))?;
        }
    }
    if UnixStream::connect(path).await.is_ok() {
        return Err(AgentError::InUse(path.to_owned()));
    }
    match tokio::fs::remove_file(path).await {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(io(format!("could not replace {}", path.display()))(e)),
    }
    let listener =
        UnixListener::bind(path).map_err(io(format!("could not open {}", path.display())))?;
    tokio::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
        .await
        .map_err(io(format!("could not make {} private", path.display())))?;
    Ok(listener)
}

/// Serves `tools` to every agent that connects to `listener`, each on its own, until the
/// listener fails. Counts agents on `desk` while they are connected.
pub async fn serve(
    listener: UnixListener,
    tools: Tools,
    desk: Arc<Desk>,
) -> Result<(), AgentError> {
    loop {
        let (stream, _) = listener
            .accept()
            .await
            .map_err(io("could not accept an agent"))?;
        let tools = tools.clone();
        let desk = Arc::clone(&desk);
        tokio::spawn(async move {
            let _here = desk.arrive();
            match tools.serve(stream).await {
                Ok(running) => {
                    if let Err(error) = running.waiting().await {
                        tracing::debug!(%error, "agent connection ended");
                    }
                }
                Err(error) => tracing::debug!(%error, "agent could not start a session"),
            }
        });
    }
}

/// Copies this process's standard input to the app's socket at `path`, and what comes
/// back to standard output, until the app closes its side. This is all `mcp` does.
///
/// Reading standard input holds a thread that cannot be interrupted, so the caller
/// should end the process once this returns rather than wait for that thread.
pub async fn bridge(path: &Path) -> Result<(), AgentError> {
    let stream = UnixStream::connect(path)
        .await
        .map_err(|reason| AgentError::NotRunning {
            path: path.to_owned(),
            reason,
        })?;
    let (mut from_app, mut to_app) = stream.into_split();
    let up = async {
        tokio::io::copy(&mut tokio::io::stdin(), &mut to_app).await?;
        // The agent has closed its side: tell the app, and keep passing its replies on.
        tokio::io::AsyncWriteExt::shutdown(&mut to_app).await
    };
    let down = async {
        let mut stdout = tokio::io::stdout();
        tokio::io::copy(&mut from_app, &mut stdout).await?;
        tokio::io::AsyncWriteExt::flush(&mut stdout).await
    };
    tokio::pin!(up, down);
    let mut agent_closed = false;
    loop {
        tokio::select! {
            ended = &mut down => return ended.map_err(io("lost the app")),
            sent = &mut up, if !agent_closed => {
                sent.map_err(io("could not pass the agent's messages on"))?;
                agent_closed = true;
            }
        }
    }
}

/// `word` as a shell reads it back unchanged: as it is when it holds nothing a shell
/// treats specially, in single quotes otherwise.
fn quoted(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+=:@,%".contains(c));
    if plain {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

/// The command an agent runs to reach this app: `program mcp`, naming the socket only
/// when it is not the desktop app's usual one. Ready to paste into a shell.
pub fn launch_command(program: &Path, socket: &Path) -> String {
    let mut words = vec![quoted(&program.to_string_lossy()), "mcp".to_owned()];
    if default_socket().ok().as_deref() != Some(socket) {
        words.push("--socket".to_owned());
        words.push(quoted(&socket.to_string_lossy()));
    }
    words.join(" ")
}

/// The socket `mcp`'s arguments name: the path after `--socket`, or the desktop app's
/// usual one.
pub fn socket_from_args(args: &[String]) -> Result<PathBuf, AgentError> {
    match args {
        [] => default_socket(),
        [flag, path] if flag == "--socket" && !path.is_empty() => Ok(PathBuf::from(path)),
        _ => Err(AgentError::Usage),
    }
}

/// Runs `mcp` with `args`, the words after it: bridges this process's standard input
/// and output to the app's socket until the app closes it. Returns the exit code, and
/// says what went wrong on standard error, which agents show to their user.
pub fn run_bridge(args: &[String]) -> i32 {
    let outcome = socket_from_args(args).and_then(|socket| {
        tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .build()
            .map_err(io("could not start"))?
            .block_on(bridge(&socket))
    });
    match outcome {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("disrupt mcp: {error}");
            1
        }
    }
}

/// Serves `tools` to agents on `socket`, and returns the command an agent runs to reach
/// them from `program`, this app's own binary.
pub async fn open(
    tools: Tools,
    desk: Arc<Desk>,
    socket: &Path,
    program: &Path,
) -> Result<String, AgentError> {
    let listener = listen(socket).await?;
    tokio::spawn(async move {
        if let Err(error) = serve(listener, tools, desk).await {
            tracing::error!(%error, "stopped serving agents");
        }
    });
    Ok(launch_command(program, socket))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_should_leave_a_plain_path_alone() {
        assert_eq!(quoted("/usr/local/bin/disrupt"), "/usr/local/bin/disrupt");
    }

    #[test]
    fn quoted_should_quote_a_path_with_spaces() {
        assert_eq!(
            quoted("/Users/me/Library/Application Support/x.sock"),
            "'/Users/me/Library/Application Support/x.sock'"
        );
    }

    #[test]
    fn quoted_should_keep_a_single_quote() {
        assert_eq!(quoted("it's"), r"'it'\''s'");
    }

    #[test]
    fn launch_command_should_name_a_socket_that_is_not_the_usual_one() {
        assert_eq!(
            launch_command(Path::new("/opt/disrupt"), Path::new("/tmp/a b/agent.sock")),
            "/opt/disrupt mcp --socket '/tmp/a b/agent.sock'"
        );
    }

    #[test]
    fn launch_command_should_leave_out_the_usual_socket() {
        let usual = default_socket().unwrap();

        assert_eq!(
            launch_command(
                Path::new("/Applications/Disrupt.app/Contents/MacOS/disrupt"),
                &usual
            ),
            "/Applications/Disrupt.app/Contents/MacOS/disrupt mcp"
        );
    }

    #[test]
    fn socket_from_args_should_read_the_socket_flag() {
        assert_eq!(
            socket_from_args(&["--socket".into(), "/tmp/s".into()]).unwrap(),
            PathBuf::from("/tmp/s")
        );
    }

    #[test]
    fn socket_from_args_should_default_to_the_usual_socket() {
        assert_eq!(socket_from_args(&[]).unwrap(), default_socket().unwrap());
    }

    #[test]
    fn socket_from_args_should_refuse_anything_else() {
        assert!(matches!(
            socket_from_args(&["--sock".into()]),
            Err(AgentError::Usage)
        ));
    }

    #[test]
    fn default_socket_should_sit_in_the_apps_data_folder() {
        let socket = default_socket().unwrap();

        assert!(
            socket.ends_with("dev.disrupt.desktop/agent.sock"),
            "{}",
            socket.display()
        );
    }
}
