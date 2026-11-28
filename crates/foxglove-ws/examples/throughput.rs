//! How fast messages get from a Foxglove SDK server to this client over loopback, and how
//! old they are when they arrive.
//!
//! `cargo run --release -p disrupt-foxglove-ws --example throughput`
//!
//! For each message size, a server logs on one channel as fast as it can for a few seconds
//! and the client counts what arrives. The server is Foxglove's own SDK, the code
//! foxglove_bridge runs on, so this measures the two together over a real socket; nothing
//! is decoded. Then, at 1 kHz, it measures how long each message took from being logged to
//! being handed to whoever reads the client's events.

use std::error::Error;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use disrupt_foxglove_ws::{Event, Options, connect};
use foxglove::{Context, RawChannel, WebSocketServer};
use tokio::sync::mpsc;

const RUN: Duration = Duration::from_secs(3);

#[tokio::main(flavor = "multi_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    println!("size        messages/s      MB/s   received of logged");
    for size in [64, 1_024, 65_536, 1_048_576, 6_220_800] {
        let (rate, megabytes, share) = throughput(size).await?;
        println!(
            "{:>9} B {:>12.0} {:>9.1} {:>12.1} %",
            size,
            rate,
            megabytes,
            share * 100.0
        );
    }
    let (p50, p99, max) = latency().await?;
    println!(
        "1 kHz, 1 KiB: logged to handed over p50 {p50:.3} ms, p99 {p99:.3} ms, max {max:.3} ms"
    );
    Ok(())
}

struct Bench {
    channel: Arc<RawChannel>,
    events: mpsc::Receiver<Event>,
    _server: foxglove::WebSocketServerHandle,
    // Channels log to the servers of the context they were made in, while it lives.
    _context: Arc<Context>,
}

async fn bench() -> Result<Bench, Box<dyn Error>> {
    let context = Context::new();
    let server = WebSocketServer::new()
        .context(&context)
        .bind("127.0.0.1", 0)
        .message_backlog_size(1 << 14)
        .start()
        .await?;
    let channel = foxglove::ChannelBuilder::new("/bench")
        .context(&context)
        .message_encoding("json")
        .build_raw()?;
    let (client, mut events) = connect(
        &format!("ws://127.0.0.1:{}", server.port()),
        Options::default(),
    )
    .await?;
    let id = loop {
        match events.recv().await {
            Some(Event::Advertised { channels, .. }) if !channels.is_empty() => {
                break channels[0].id;
            }
            Some(_) => continue,
            None => return Err("closed before advertising".into()),
        }
    };
    client.subscribe(&[id]).await?;
    // The subscription takes effect when the server reads it; give it a moment.
    tokio::time::sleep(Duration::from_millis(100)).await;
    Ok(Bench {
        channel,
        events,
        _server: server,
        _context: context,
    })
}

/// Messages a second, megabytes a second, and the share of logged messages that arrived.
async fn throughput(size: usize) -> Result<(f64, f64, f64), Box<dyn Error>> {
    let Bench {
        channel,
        mut events,
        _server,
        _context,
    } = bench().await?;
    let stop = Arc::new(AtomicBool::new(false));
    let logged = Arc::new(AtomicU64::new(0));
    let logger = std::thread::spawn({
        let (stop, logged) = (Arc::clone(&stop), Arc::clone(&logged));
        move || {
            let message = vec![7u8; size];
            while !stop.load(Ordering::Relaxed) {
                channel.log(&message);
                logged.fetch_add(1, Ordering::Relaxed);
            }
        }
    });
    let mut received = 0u64;
    let mut bytes = 0u64;
    let start = Instant::now();
    while start.elapsed() < RUN {
        match tokio::time::timeout(Duration::from_millis(100), events.recv()).await {
            Ok(Some(Event::Message(message))) => {
                received += 1;
                bytes += message.data.len() as u64;
            }
            Ok(Some(_)) | Err(_) => {}
            Ok(None) => break,
        }
    }
    let elapsed = start.elapsed().as_secs_f64();
    stop.store(true, Ordering::Relaxed);
    let _ = logger.join();
    let logged = logged.load(Ordering::Relaxed).max(1);
    Ok((
        received as f64 / elapsed,
        bytes as f64 / elapsed / 1e6,
        received as f64 / logged as f64,
    ))
}

/// The median, 99th percentile and worst time from logging a message to handing it over,
/// in milliseconds, at 1 kHz.
async fn latency() -> Result<(f64, f64, f64), Box<dyn Error>> {
    let Bench {
        channel,
        mut events,
        _server,
        _context,
    } = bench().await?;
    let stop = Arc::new(AtomicBool::new(false));
    let logger = std::thread::spawn({
        let stop = Arc::clone(&stop);
        move || {
            let message = vec![7u8; 1_024];
            while !stop.load(Ordering::Relaxed) {
                // The SDK stamps each message with the wall clock when it is logged.
                channel.log(&message);
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    });
    let mut ages = Vec::new();
    let start = Instant::now();
    while start.elapsed() < RUN {
        if let Ok(Some(Event::Message(message))) =
            tokio::time::timeout(Duration::from_millis(100), events.recv()).await
        {
            let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos() as u64;
            ages.push(now.saturating_sub(message.log_time) as f64 / 1e6);
        }
    }
    stop.store(true, Ordering::Relaxed);
    let _ = logger.join();
    if ages.is_empty() {
        return Err("no message arrived".into());
    }
    ages.sort_by(f64::total_cmp);
    let at = |q: f64| ages[((ages.len() - 1) as f64 * q) as usize];
    Ok((at(0.5), at(0.99), at(1.0)))
}
