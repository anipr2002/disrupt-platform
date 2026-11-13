//! Connects to a machine for a few seconds and prints what the connector found.
//!
//! Usage: `cargo run -p disrupt-machine --example watch -- localhost:8080`

use std::sync::Arc;
use std::time::Duration;

use disrupt_engine::Engine;
use disrupt_machine::Connector;

#[tokio::main]
async fn main() {
    let address = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "localhost:8080".to_owned());
    let engine = Arc::new(Engine::new(1));
    let connector = Connector::new(Arc::clone(&engine), Duration::from_secs(60));
    connector.connect(&address, None);
    tokio::time::sleep(Duration::from_secs(3)).await;

    let status = connector.status();
    println!(
        "{:?}, session: {}, problem: {:?}",
        status.state, status.session, status.problem
    );
    for resource in &status.resources {
        println!(
            "  {} {}{}{}",
            resource.api,
            resource.name,
            if resource.plotted { " (plotted)" } else { "" },
            resource
                .problem
                .as_deref()
                .map(|p| format!(" — {p}"))
                .unwrap_or_default()
        );
    }
    let now = i64::MAX;
    for meta in engine.catalog() {
        let reading = engine
            .read(&[meta.id], 0, now)
            .ok()
            .and_then(|r| r.into_iter().next());
        let summary = reading.and_then(|r| r.summary);
        println!(
            "  {} [{}] {} samples, last {:?}",
            meta.name,
            meta.unit,
            summary.map_or(0, |s| s.count),
            engine
                .read(&[meta.id], 0, now)
                .ok()
                .and_then(|r| r[0].at_end)
                .map(|s| s.value)
        );
    }
    connector.disconnect();
}
