//! Runs the engine and data link with no window, fed by synthetic signals.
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
//! | `DISRUPT_SIGNALS` | `24` | number of synthetic signals |
//! | `DISRUPT_RATE_HZ` | `1000` | samples per second per signal |
//! | `DISRUPT_HISTORY_S` | `600` | seconds of history kept per signal |

use std::str::FromStr;
use std::sync::Arc;

use anyhow::{Context, Result};
use disrupt_engine::{Engine, synthetic};
use tokio::net::TcpListener;

fn env_or<T: FromStr>(name: &str, default: T) -> Result<T>
where
    T::Err: std::error::Error + Send + Sync + 'static,
{
    match std::env::var(name) {
        Ok(raw) => raw
            .parse()
            .with_context(|| format!("{name}={raw:?} is not valid")),
        Err(_) => Ok(default),
    }
}

#[tokio::main]
async fn main() -> Result<()> {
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

    let capacity = (rate_hz * history_s).ceil() as usize;
    let engine = Arc::new(Engine::new(capacity));
    let _generator = synthetic::spawn(Arc::clone(&engine), signals, rate_hz);

    let listener = TcpListener::bind(("127.0.0.1", port))
        .await
        .with_context(|| format!("could not listen on 127.0.0.1:{port}"))?;
    tracing::info!(port, signals, rate_hz, history_s, "data link listening");

    disrupt_datalink::serve(engine, listener, token.into()).await?;
    Ok(())
}
