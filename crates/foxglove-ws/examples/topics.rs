//! What a server that speaks the Foxglove WebSocket protocol offers, and what arrives from
//! it: its name, version and capabilities, every topic with its schema, every service,
//! then each topic's rate over a few seconds.
//!
//! `cargo run -p disrupt-foxglove-ws --example topics -- ws://localhost:8765 5`
//!
//! The address defaults to foxglove_bridge's usual `ws://localhost:8765`, and the time to
//! listen to 3 seconds. It is for checking a real bridge by hand; the tests use the
//! Foxglove SDK's server.

use std::collections::BTreeMap;
use std::error::Error;
use std::time::{Duration, Instant};

use disrupt_foxglove_ws::{Event, Options, connect};

#[tokio::main(flavor = "multi_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let url = args.next().unwrap_or_else(|| "ws://localhost:8765".into());
    let seconds: f64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(3.0);

    let (client, mut events) = connect(&url, Options::default()).await?;
    let info = client.server_info();
    println!("{} at {url}", info.name);
    println!("  version       {}", client.subprotocol().name());
    println!("  capabilities  {}", info.capabilities.join(", "));
    println!("  encodings in  {}", info.supported_encodings.join(", "));
    for (key, value) in &info.metadata {
        println!("  {key:<13} {value}");
    }

    // Advertisements come in batches with no end marker; wait until they stop.
    let mut quiet_since = Instant::now();
    let mut unreadable = Vec::new();
    while quiet_since.elapsed() < Duration::from_millis(500) {
        match tokio::time::timeout(Duration::from_millis(100), events.recv()).await {
            Ok(Some(Event::Advertised {
                unreadable: bad, ..
            })) => {
                unreadable.extend(bad);
                quiet_since = Instant::now();
            }
            Ok(Some(Event::ServicesAdvertised(_))) => quiet_since = Instant::now(),
            Ok(Some(Event::Closed(why))) => return Err(format!("closed: {why:?}").into()),
            _ => {}
        }
    }

    let channels = client.channels();
    println!("\n{} topics", channels.len());
    for channel in &channels {
        let schema = channel
            .schema
            .as_ref()
            .map(|s| format!("{} ({}, {} B)", s.name, s.encoding, s.data.len()))
            .unwrap_or_else(|| "no schema".into());
        println!("  {:<40} {:<6} {schema}", channel.topic, channel.encoding);
    }
    for channel in &unreadable {
        println!("  {:<40} unreadable: {}", channel.topic, channel.reason);
    }
    let services = client.services();
    println!("\n{} services", services.len());
    for service in &services {
        println!("  {:<40} {}", service.name, service.service_type);
    }

    let ids: Vec<_> = channels.iter().map(|c| c.id).collect();
    client.subscribe(&ids).await?;
    let mut counts: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    let start = Instant::now();
    while start.elapsed().as_secs_f64() < seconds {
        if let Ok(Some(Event::Message(message))) =
            tokio::time::timeout(Duration::from_millis(100), events.recv()).await
        {
            let entry = counts.entry(message.channel.topic.clone()).or_default();
            entry.0 += 1;
            entry.1 += message.data.len() as u64;
        }
    }
    let elapsed = start.elapsed().as_secs_f64();
    println!("\nover {elapsed:.1} s");
    for channel in &channels {
        let (count, bytes) = counts.get(&channel.topic).copied().unwrap_or_default();
        println!(
            "  {:<40} {:>8.1} Hz {:>10.1} kB/s",
            channel.topic,
            count as f64 / elapsed,
            bytes as f64 / elapsed / 1e3
        );
    }
    client.close().await;
    Ok(())
}
