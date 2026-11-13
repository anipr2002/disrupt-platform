//! Spike: how fast can Rust push binary frames into the webview?
//!
//! Two transports send identical frames so the numbers are comparable:
//!   1. a Tauri `Channel` carrying raw bytes
//!   2. a WebSocket on 127.0.0.1
//!
//! Frame layout: bytes 0..8 = send time (µs since the Unix epoch, little endian),
//! bytes 8..12 = sequence number, the rest is padding up to the requested size.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::{SinkExt, StreamExt};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::Manager;
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::Message;

struct WsPort(u16);

#[derive(serde::Deserialize)]
struct StreamRequest {
    size: usize,
    count: u32,
    /// Frames per second; 0 means send as fast as possible.
    hz: f64,
}

fn frame(seq: u32, size: usize) -> Vec<u8> {
    let now_us = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock is after 1970")
        .as_micros() as u64;
    let mut buf = vec![0u8; size.max(16)];
    buf[0..8].copy_from_slice(&now_us.to_le_bytes());
    buf[8..12].copy_from_slice(&seq.to_le_bytes());
    buf
}

/// Waits until frame `seq` is due. A no-op when flooding.
async fn pace(start: Instant, seq: u32, hz: f64) {
    if hz > 0.0 {
        tokio::time::sleep_until(start + Duration::from_secs_f64(seq as f64 / hz)).await;
    }
}

#[tauri::command]
async fn chan_stream(
    size: usize,
    count: u32,
    hz: f64,
    on_frame: Channel<InvokeResponseBody>,
) -> Result<(), String> {
    let start = Instant::now();
    for seq in 0..count {
        pace(start, seq, hz).await;
        on_frame
            .send(InvokeResponseBody::Raw(frame(seq, size)))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn ws_port(port: tauri::State<'_, WsPort>) -> u16 {
    port.0
}

/// `SPIKE_MODE=render` skips the transport runs.
#[tauri::command]
fn mode() -> String {
    std::env::var("SPIKE_MODE").unwrap_or_else(|_| "all".into())
}

#[tauri::command]
fn log(msg: String) {
    eprintln!("[ui] {msg}");
}

#[tauri::command]
fn report(app: tauri::AppHandle, json: String) {
    println!("{json}");
    if let Ok(path) = std::env::var("SPIKE_OUT") {
        if let Err(e) = std::fs::write(&path, &json) {
            eprintln!("could not write {path}: {e}");
        }
    }
    app.exit(0);
}

async fn serve_ws(listener: tokio::net::TcpListener) {
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            continue;
        };
        let _ = stream.set_nodelay(true);
        tokio::spawn(async move {
            let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else {
                return;
            };
            while let Some(Ok(msg)) = ws.next().await {
                let Message::Text(text) = msg else { continue };
                let Ok(req) = serde_json::from_str::<StreamRequest>(text.as_str()) else {
                    continue;
                };
                let start = Instant::now();
                for seq in 0..req.count {
                    pace(start, seq, req.hz).await;
                    if ws
                        .send(Message::Binary(frame(seq, req.size).into()))
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
            }
        });
    }
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let std_listener = std::net::TcpListener::bind("127.0.0.1:0")?;
            std_listener.set_nonblocking(true)?;
            app.manage(WsPort(std_listener.local_addr()?.port()));
            tauri::async_runtime::spawn(async move {
                let listener = tokio::net::TcpListener::from_std(std_listener)
                    .expect("listener converts to tokio");
                serve_ws(listener).await;
            });

            // Never leave a window open on the user's screen if the page hangs.
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(300));
                eprintln!("watchdog: no report after 300 s, exiting");
                handle.exit(2);
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![chan_stream, ws_port, mode, log, report])
        .run(tauri::generate_context!())
        .expect("tauri app runs");
}
