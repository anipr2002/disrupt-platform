//! Runs the engine and data link with no window, fed by synthetic signals, and
//! connects to a machine when the UI asks it to.
//!
//! This is what the UI talks to when it runs in a plain browser (`pnpm dev:web`) and
//! what the end-to-end tests run against. It uses a fixed port and token so the
//! browser side needs no discovery step.
//!
//! Configuration is by environment variable:
//!
//! | Variable | Default | Meaning |
//! |---|---|---|
//! | `DISRUPT_PORT` | `4780` | TCP port on 127.0.0.1 |
//! | `DISRUPT_TOKEN` | `dev` | token clients must present |
//! | `DISRUPT_PROFILE` | `uniform` | `uniform`: identical sine waves named `synthetic/<n>`, which the end-to-end tests rely on. `robot`: a simulated robot's telemetry at mixed rates, with steps and dropouts (see `disrupt_engine::robot`) |
//! | `DISRUPT_SIGNALS` | `24` | number of signals, `uniform` only |
//! | `DISRUPT_RATE_HZ` | `1000` | samples per second per signal, `uniform` only |
//! | `DISRUPT_ROBOTS` | `1` | number of robots, `robot` only; each adds 43 signals |
//! | `DISRUPT_HISTORY_S` | `600` | seconds of history kept per signal, already filled at startup |
//! | `DISRUPT_AGENT_SOCKET` | none | where to serve AI agents; left unset, agents cannot reach this engine, so that several engines (as in the end-to-end tests) never take the desktop app's socket |
//! | `DISRUPT_RECORDINGS` | none | the folder to record connected machines into (see `disrupt_recorder`); left unset, nothing is recorded |
//! | `DISRUPT_RECORDINGS_GB` | `10` | room the recordings made on their own may take, in gigabytes |
//! | `DISRUPT_CONFIG_VERSIONS` | none | the folder to keep earlier versions of the configuration files it runs in (see `disrupt_machine::ConfigVersions`); left unset, none are kept |
//! | `DISRUPT_MACHINES` | none | the folder to keep the machines made from the home screen in (see `disrupt_machine::MadeMachines`); left unset, none can be made |
//! | `DISRUPT_AGENT_HOLD` | none | the file to keep the hold on agents' moves in, which the operator's Stop begins, so it outlasts the engine (see `disrupt_agent::Desk::keeping_hold`); left unset, a hold lasts while the engine runs |
//! | `DISRUPT_DASHBOARDS` | none | the folder to keep each machine's dashboards in (see `disrupt_dashboards`); left unset, none are kept |
//! | `DISRUPT_EVENTS` | none | the folder to keep the events made for recordings in, one file per recording (see `disrupt_live::events`); left unset, none can be made |
//! | `DISRUPT_BRIDGE_CHECKS` | none | the folder to remember in what each ROS 2 foxglove_bridge said about how many messages it keeps (see `disrupt_live::checks`), so each is asked once; left unset, a bridge is asked once while this engine runs |
//! | `DISRUPT_CODECS` | none | the folder to keep Cisco's H.264 library in, fetched on the first MP4 export (see `disrupt_video_export`); left unset, MP4 export is refused and GIF still works |
//! | `DISRUPT_ROS` | `/opt/ros` | the folders a ROS bridge started here looks for ROS installs in, separated as `PATH` is (see `disrupt_live::launch`) |
//! | `DISRUPT_DOCKER` | found | Docker's client, for a bridge started here when no ROS has it; empty for none |
//! | `DISRUPT_DRAW_PORT` | none | the port to take the draw calls of Viam's visualizer on, for the Scene (see `disrupt_draw`; the desktop app takes 3030); left unset, programs cannot draw here, so that several engines never contend for the visualizer's port |
//!
//! Interrupted or terminated, it finishes the recordings it is writing before it ends.
//!
//! `disrupt-headless mcp [--socket <path>]` does not start an engine: it is what an
//! agent runs to reach one, and bridges its standard input and output to the socket
//! (see `disrupt_agent::socket`).

use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use disrupt_agent::{Desk, EpisodeBook, Tools};
use disrupt_datalink::{Agents, Link};
use disrupt_engine::{Engine, robot, synthetic};
use disrupt_machine::{ConfigVersions, Connector, MadeMachines};
use disrupt_recorder::{Machine, Recordings};
use std::path::Path;
use tokio::net::TcpListener;

/// The value of the environment variable `name`, or `default` when it is not set.
fn env_or<T: FromStr>(name: &str, default: T) -> Result<T>
where
    T::Err: std::error::Error + Send + Sync + 'static,
{
    parse_or(name, std::env::var(name).ok(), default)
}

/// Parses `raw`, the text of the setting called `name`, or returns `default` when
/// there is none. Kept apart from the environment so it can be tested without
/// changing the process's variables, which other tests running alongside would see.
fn parse_or<T: FromStr>(name: &str, raw: Option<String>, default: T) -> Result<T>
where
    T::Err: std::error::Error + Send + Sync + 'static,
{
    match raw {
        Some(raw) => raw
            .parse()
            .with_context(|| format!("{name}={raw:?} is not valid")),
        None => Ok(default),
    }
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("mcp") {
        // Ends the process at once: the bridge leaves a thread reading standard input.
        std::process::exit(disrupt_agent::run_bridge(&args[2..]));
    }
    engine()
}

#[tokio::main]
async fn engine() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let port: u16 = env_or("DISRUPT_PORT", 4780)?;
    let token: String = env_or("DISRUPT_TOKEN", "dev".to_owned())?;
    let signals: usize = env_or("DISRUPT_SIGNALS", 24)?;
    let rate_hz: f64 = env_or("DISRUPT_RATE_HZ", 1_000.0)?;
    let history_s: f64 = env_or("DISRUPT_HISTORY_S", 600.0)?;

    let profile: String = env_or("DISRUPT_PROFILE", "uniform".to_owned())?;
    let robots: usize = env_or("DISRUPT_ROBOTS", 1)?;

    // Start with the history already full, so wide windows have data from the first frame.
    let backfill = Duration::try_from_secs_f64(history_s).unwrap_or_default();
    let (engine, _generator) = match profile.as_str() {
        "uniform" => {
            let capacity = (rate_hz * history_s).ceil() as usize;
            let engine = Arc::new(Engine::new(capacity));
            let generator = synthetic::spawn(Arc::clone(&engine), signals, rate_hz, backfill);
            (engine, generator)
        }
        "robot" => {
            // Each signal sizes its own history from its rate.
            let engine = Arc::new(Engine::new(1));
            let generator = robot::spawn(Arc::clone(&engine), robots, backfill);
            (engine, generator)
        }
        other => anyhow::bail!("DISRUPT_PROFILE={other:?} is not one of uniform, robot"),
    };
    let signals = engine.catalog().len();

    let listener = TcpListener::bind(("127.0.0.1", port))
        .await
        .with_context(|| format!("could not listen on 127.0.0.1:{port}"))?;
    tracing::info!(port, profile, signals, history_s, "data link listening");

    // Machines are connected to on request, from the UI.
    let versions = match std::env::var_os("DISRUPT_CONFIG_VERSIONS") {
        Some(folder) => ConfigVersions::at(Path::new(&folder)),
        None => ConfigVersions::off(),
    };
    let connector = Arc::new(
        Connector::new(
            Arc::clone(&engine),
            Duration::try_from_secs_f64(history_s).unwrap_or_default(),
        )
        .with_versions(versions),
    );
    let desk = Arc::new(match std::env::var_os("DISRUPT_AGENT_HOLD") {
        // Reads the file.
        Some(file) => {
            tokio::task::spawn_blocking(move || Desk::default().keeping_hold(Path::new(&file)))
                .await
                .context("reading the hold on agents failed")?
        }
        None => Desk::default(),
    });
    // Made before the agents' tools, which mark episodes beside the recordings.
    let recordings = match std::env::var_os("DISRUPT_RECORDINGS") {
        Some(folder) => {
            let gigabytes: f64 = env_or("DISRUPT_RECORDINGS_GB", 10.0)?;
            let engine = Arc::clone(&engine);
            let desk = Arc::clone(&desk);
            let machine = Arc::clone(&connector) as Arc<dyn Machine>;
            // Mending a recording an earlier run left unfinished reads files.
            tokio::task::spawn_blocking(move || {
                Recordings::start(
                    Path::new(&folder),
                    (gigabytes * 1e9) as u64,
                    engine,
                    desk,
                    machine,
                )
            })
            .await
            .context("starting the recorder failed")?
            .context("could not start recording")?
        }
        None => Recordings::off(),
    };
    let recordings = Arc::new(recordings);
    let dashboards = Arc::new(match std::env::var_os("DISRUPT_DASHBOARDS") {
        Some(folder) => disrupt_dashboards::Dashboards::at(Path::new(&folder)),
        None => disrupt_dashboards::Dashboards::off(),
    });
    let (command, problem) = match std::env::var_os("DISRUPT_AGENT_SOCKET") {
        Some(socket) => {
            let tools = Tools::new(
                Arc::clone(&engine),
                Arc::clone(&connector),
                Arc::clone(&desk),
            )
            .with_episodes(Arc::clone(&recordings) as Arc<dyn EpisodeBook>)
            .with_dashboards(Arc::clone(&dashboards));
            let program =
                std::env::current_exe().context("could not tell where this program is")?;
            match disrupt_agent::open(tools, Arc::clone(&desk), Path::new(&socket), &program).await
            {
                Ok(command) => (Some(command), None),
                Err(error) => (None, Some(error.to_string())),
            }
        }
        None => (
            None,
            Some("this engine was started without DISRUPT_AGENT_SOCKET".to_owned()),
        ),
    };
    let machines = match std::env::var_os("DISRUPT_MACHINES") {
        Some(folder) => MadeMachines::at(Path::new(&folder)),
        None => MadeMachines::off(),
    };
    let drawings = Arc::new(disrupt_draw::Drawings::default());
    recordings.watch_drawings(&drawings);
    if let Some(port) = std::env::var_os("DISRUPT_DRAW_PORT") {
        let port: u16 = parse_or("DISRUPT_DRAW_PORT", port.into_string().ok(), 0)?;
        tokio::spawn(disrupt_draw::run(Arc::clone(&drawings), port));
    }
    let link = Arc::new(Link {
        engine,
        connector,
        agents: Agents {
            desk,
            command,
            problem,
        },
        recordings: Arc::clone(&recordings),
        machines: Arc::new(machines),
        drawings,
        dashboards,
    });
    let checks = Arc::new(match std::env::var_os("DISRUPT_BRIDGE_CHECKS") {
        Some(folder) => disrupt_live::BridgeChecks::at(Path::new(&folder)),
        None => disrupt_live::BridgeChecks::off(),
    });
    let events = Arc::new(match std::env::var_os("DISRUPT_EVENTS") {
        Some(folder) => disrupt_datalink::EventBook::at(Path::new(&folder)),
        None => disrupt_datalink::EventBook::off(),
    });
    let codecs = Arc::new(match std::env::var_os("DISRUPT_CODECS") {
        Some(folder) => disrupt_datalink::Codecs::at(Path::new(&folder)),
        None => disrupt_datalink::Codecs::off(),
    });
    tokio::select! {
        served = disrupt_datalink::serve_exporting(link, listener, token.into(), checks, events, codecs) => served?,
        () = ended() => tracing::info!("asked to stop"),
    }
    tokio::task::spawn_blocking(move || recordings.finish())
        .await
        .context("finishing the recordings failed")?;
    Ok(())
}

/// Resolves when the process is interrupted (Ctrl+C) or asked to terminate, as a test
/// runner does when it is done with this engine.
async fn ended() {
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        () = terminate => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_or_should_return_the_default_when_nothing_is_set() {
        let port: u16 = parse_or("DISRUPT_PORT", None, 4780).expect("a default always parses");

        assert_eq!(port, 4780);
    }

    #[test]
    fn parse_or_should_parse_the_value_when_one_is_set() {
        let rate: f64 = parse_or("DISRUPT_RATE_HZ", Some("250.5".to_owned()), 1_000.0)
            .expect("250.5 is a number");

        assert_eq!(rate, 250.5);
    }

    #[test]
    fn parse_or_should_name_the_setting_and_the_value_when_it_does_not_parse() {
        let result: Result<u16> = parse_or("DISRUPT_PORT", Some("eighty".to_owned()), 4780);

        let message = result.expect_err("eighty is not a port").to_string();
        assert_eq!(message, r#"DISRUPT_PORT="eighty" is not valid"#);
    }

    #[test]
    fn parse_or_should_reject_a_value_out_of_range_for_its_type() {
        let result: Result<u16> = parse_or("DISRUPT_PORT", Some("70000".to_owned()), 4780);

        assert!(result.is_err());
    }
}
