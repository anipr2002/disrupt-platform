//! The desktop shell.
//!
//! This crate is intentionally thin. It starts the engine, starts the data link on a
//! private loopback port, and tells the UI where to find it. Sample data never passes
//! through Tauri's IPC (see `docs/learnings.md` for the measurements behind that), so
//! Tauri commands here are for control only.

use std::sync::Arc;

use disrupt_engine::{Engine, synthetic};
use tauri::Manager;

/// Synthetic signals shown until a real machine connection exists.
const DEMO_SIGNALS: usize = 24;
const DEMO_RATE_HZ: f64 = 1_000.0;
/// Seconds of history kept per signal.
const HISTORY_S: f64 = 600.0;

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

/// Builds and runs the app. Returns when the last window closes.
pub fn run() -> tauri::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    tauri::Builder::default()
        .setup(|app| {
            let capacity = (DEMO_RATE_HZ * HISTORY_S) as usize;
            let engine = Arc::new(Engine::new(capacity));
            let generator = synthetic::spawn(Arc::clone(&engine), DEMO_SIGNALS, DEMO_RATE_HZ);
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

            tauri::async_runtime::spawn(async move {
                let result = match tokio::net::TcpListener::from_std(listener) {
                    Ok(listener) => disrupt_datalink::serve(engine, listener, token.into()).await,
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
        .run(tauri::generate_context!())
}
