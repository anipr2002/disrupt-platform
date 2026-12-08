//! The desktop shell.
//!
//! This crate is intentionally thin. It starts the engine and the machine connection,
//! starts the data link on a private loopback port, and tells the UI where to find it. Sample data never passes
//! through Tauri's IPC (see `docs/learnings.md` for the measurements behind that), so
//! Tauri commands here are for control only.
//!
//! It also serves AI agents on this computer, on a socket in the app's data folder
//! (see `disrupt_agent`). Run as `disrupt-desktop mcp`, it opens no window and only
//! bridges an agent to the running app.
//!
//! Programs written for Viam's visualizer draw in the Scene: the app takes their draw
//! calls on `localhost:3030`, or the port `DISRUPT_DRAW_PORT` names (see `disrupt_draw`).
//!
//! Connected machines are recorded into `recordings` in the app's data folder (see
//! `disrupt_recorder`), and the files being written are finished when the app ends.
//! Machines made from the home screen are kept in `machines` there (see
//! `disrupt_machine::MadeMachines`), and earlier versions of the configurations it
//! runs in `config-versions` (see `disrupt_machine::ConfigVersions`), each
//! machine's dashboards in `dashboards` (see `disrupt_dashboards`), and what each ROS 2
//! foxglove_bridge said about how many messages it keeps in `bridge-checks` (see
//! `disrupt_live::checks`), so each is asked once.

use std::sync::Arc;
use std::time::Duration;

use disrupt_agent::{Desk, EpisodeBook, Tools};
use disrupt_dashboards::Dashboards;
use disrupt_datalink::{Agents, Link};
use disrupt_engine::{Engine, robot};
use disrupt_machine::{ConfigVersions, Connector, MadeMachines};
use disrupt_recorder::{Machine, Recordings};
use tauri::Manager;

/// Seconds of history kept per signal: of the simulated robot, which is shown until a
/// machine is connected, and of every machine connected to.
const HISTORY_S: f64 = 600.0;

/// Room the recordings made on their own may take, in bytes. The oldest are deleted to
/// stay under it; recordings the operator kept never are.
const RECORDINGS_LIMIT: u64 = 10_000_000_000;

/// Where the UI should open its WebSocket, and the secret it must present.
#[derive(Clone, serde::Serialize)]
struct DataEndpoint {
    url: String,
    token: String,
}

/// Tells the UI how to reach the data link.
#[tauri::command]
fn data_endpoint(endpoint: tauri::State<'_, DataEndpoint>) -> DataEndpoint {
    endpoint.inner().clone()
}

/// A fresh 128-bit token, hex encoded.
///
/// Any local process can connect to a loopback port, so the data link only serves
/// clients that know this value, and only this app's window is ever told it.
fn random_token() -> Result<String, getrandom::Error> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// The port to take draw calls on: `DISRUPT_DRAW_PORT` when it is a port, else Viam's.
fn draw_port(asked: Option<&str>) -> u16 {
    asked
        .and_then(|port| port.parse().ok())
        .unwrap_or(disrupt_draw::DEFAULT_PORT)
}

/// Builds and runs the app. Returns when the last window closes.
///
/// With the argument `mcp`, opens no window: bridges an agent to the running app and
/// ends the process when the app closes the connection.
pub fn run() -> tauri::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("mcp") {
        // Ends the process at once: the bridge leaves a thread reading standard input.
        std::process::exit(disrupt_agent::run_bridge(&args[2..]));
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    tauri::Builder::default()
        // Recordings are chosen with the system's own file dialog; their paths go to the
        // engine over the data link.
        .plugin(tauri_plugin_dialog::init())
        // Exported layouts are written to the place the save dialog was given, the only
        // place the window's capabilities let it write; the window cannot download.
        .plugin(tauri_plugin_fs::init())
        // A new release is found, downloaded and checked against the updater key in
        // `tauri.conf.json`; the window installs it and restarts only when the person
        // asks and nothing that can move is connected (`lib/workbench/updates.ts`).
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .setup(|app| {
            // Each signal sizes its own history from its rate.
            let engine = Arc::new(Engine::new(1));
            let generator =
                robot::spawn(Arc::clone(&engine), 1, Duration::from_secs_f64(HISTORY_S));
            // Held in app state so the generator thread lives exactly as long as the app.
            app.manage(generator);

            // Bind synchronously so the port is known before the window asks for it.
            let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
            listener.set_nonblocking(true)?;
            let port = listener.local_addr()?.port();
            let token = random_token()?;
            app.manage(DataEndpoint {
                url: format!("ws://127.0.0.1:{port}"),
                token: token.clone(),
            });

            // Without a data folder, configurations are edited with no versions kept.
            let versions = match app.path().app_data_dir() {
                Ok(data) => ConfigVersions::at(&data.join("config-versions")),
                Err(_) => ConfigVersions::off(),
            };
            let connector = Arc::new(
                Connector::new(Arc::clone(&engine), Duration::from_secs_f64(HISTORY_S))
                    .with_versions(versions),
            );
            // A hold on agents' moves, which the operator's Stop begins, outlasts the
            // app, so restarting it never lets agents move again. Without a data
            // folder it lasts while the app runs.
            let desk = Arc::new(match app.path().app_data_dir() {
                Ok(data) => Desk::default().keeping_hold(&data.join("agent-hold.json")),
                Err(_) => Desk::default(),
            });
            // Without a place to keep them, the app still runs; it records nothing.
            let recordings = match app.path().app_data_dir() {
                Ok(data) => Recordings::start(
                    &data.join("recordings"),
                    RECORDINGS_LIMIT,
                    Arc::clone(&engine),
                    Arc::clone(&desk),
                    Arc::clone(&connector) as Arc<dyn Machine>,
                )
                .unwrap_or_else(|error| {
                    tracing::warn!(%error, "recording is off");
                    Recordings::off()
                }),
                Err(error) => {
                    tracing::warn!(%error, "recording is off: no data folder");
                    Recordings::off()
                }
            };
            let recordings = Arc::new(recordings);
            // Without a data folder, machines can still be reached; none can be made.
            let machines = Arc::new(match app.path().app_data_dir() {
                Ok(data) => MadeMachines::at(&data.join("machines")),
                Err(_) => MadeMachines::off(),
            });
            // Without a data folder, dashboards are not kept between runs.
            let dashboards = Arc::new(match app.path().app_data_dir() {
                Ok(data) => Dashboards::at(&data.join("dashboards")),
                Err(_) => Dashboards::off(),
            });
            // Without a data folder, no events can be made for recordings.
            let events = Arc::new(match app.path().app_data_dir() {
                Ok(data) => disrupt_datalink::EventBook::at(&data.join("events")),
                Err(_) => disrupt_datalink::EventBook::off(),
            });
            // Without a data folder, a bridge is asked once while the app runs.
            let checks = Arc::new(match app.path().app_data_dir() {
                Ok(data) => disrupt_datalink::BridgeChecks::at(&data.join("bridge-checks")),
                Err(_) => disrupt_datalink::BridgeChecks::off(),
            });
            // Cisco's H.264 library, fetched on the first MP4 export. Without a data
            // folder, MP4 is refused and GIF still works.
            let codecs = Arc::new(match app.path().app_data_dir() {
                Ok(data) => disrupt_datalink::Codecs::at(&data.join("codecs")),
                Err(_) => disrupt_datalink::Codecs::off(),
            });
            // Held in app state so the files can be finished when the app ends.
            app.manage(Arc::clone(&recordings));
            // Programs written for Viam's visualizer draw in the Scene; the port moves
            // with the same variable as the headless engine's, for a second copy.
            let drawings = Arc::new(disrupt_draw::Drawings::default());
            recordings.watch_drawings(&drawings);
            tauri::async_runtime::spawn(disrupt_draw::run(
                Arc::clone(&drawings),
                draw_port(std::env::var("DISRUPT_DRAW_PORT").ok().as_deref()),
            ));
            let program = std::env::current_exe()?;
            tauri::async_runtime::spawn(async move {
                let tools = Tools::new(
                    Arc::clone(&engine),
                    Arc::clone(&connector),
                    Arc::clone(&desk),
                )
                .with_episodes(Arc::clone(&recordings) as Arc<dyn EpisodeBook>)
                .with_dashboards(Arc::clone(&dashboards));
                let opened = match disrupt_agent::default_socket() {
                    Ok(socket) => {
                        disrupt_agent::open(tools, Arc::clone(&desk), &socket, &program).await
                    }
                    Err(error) => Err(error),
                };
                let (command, problem) = match opened {
                    Ok(command) => (Some(command), None),
                    Err(error) => {
                        tracing::warn!(%error, "agents cannot reach this app");
                        (None, Some(error.to_string()))
                    }
                };
                let link = Arc::new(Link {
                    engine,
                    connector,
                    agents: Agents {
                        desk,
                        command,
                        problem,
                    },
                    recordings,
                    machines,
                    drawings,
                    dashboards,
                });
                let result = match tokio::net::TcpListener::from_std(listener) {
                    Ok(listener) => {
                        disrupt_datalink::serve_exporting(
                            link,
                            listener,
                            token.into(),
                            checks,
                            events,
                            codecs,
                        )
                        .await
                    }
                    Err(error) => Err(error),
                };
                if let Err(error) = result {
                    tracing::error!(%error, "data link stopped");
                }
            });
            tracing::info!(port, "data link listening");
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![data_endpoint])
        .build(tauri::generate_context!())?
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event
                && let Some(recordings) = app.try_state::<Arc<Recordings>>()
            {
                recordings.finish();
            }
        });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_token_should_be_32_lowercase_hex_digits() {
        let token = random_token().expect("the system has a random source");

        assert!(
            token.len() == 32 && token.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')),
            "unexpected token {token:?}"
        );
    }

    #[test]
    fn random_token_should_differ_every_time() {
        let tokens: std::collections::HashSet<String> = (0..100)
            .map(|_| random_token().expect("the system has a random source"))
            .collect();

        assert_eq!(tokens.len(), 100);
    }

    #[test]
    fn draw_port_should_be_viams_unless_another_is_asked_for() {
        assert_eq!(
            (
                draw_port(None),
                draw_port(Some("13030")),
                draw_port(Some("nope"))
            ),
            (3030, 13030, 3030)
        );
    }

    #[test]
    fn data_endpoint_should_serialise_with_the_field_names_the_ui_reads() {
        let endpoint = DataEndpoint {
            url: "ws://127.0.0.1:1234".to_owned(),
            token: "abc".to_owned(),
        };

        let json = serde_json::to_string(&endpoint).expect("plain strings serialise");

        assert_eq!(json, r#"{"url":"ws://127.0.0.1:1234","token":"abc"}"#);
    }
}
