//! What a rosbridge offers, and what arrives from it: which ROS it runs on, every topic
//! with its type, then each topic's rate over a few seconds, with anything rosbridge
//! refused or warned of.
//!
//! `cargo run -p disrupt-rosbridge --example topics -- ws://localhost:9090 5`
//!
//! The address defaults to rosbridge's usual `ws://localhost:9090`, and the time to listen
//! to 3 seconds. It is for checking a real rosbridge by hand; `scripts/ros/` runs one on
//! ROS 2 at `ws://127.0.0.1:19090` and one on ROS 1 at `ws://127.0.0.1:19091`.

use std::collections::BTreeMap;
use std::error::Error;
use std::time::{Duration, Instant};

use disrupt_rosbridge::{Event, Options, connect};

#[tokio::main(flavor = "multi_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let url = args.next().unwrap_or_else(|| "ws://localhost:9090".into());
    let seconds: f64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(3.0);

    let (client, mut events) = connect(&url, Options::default()).await?;
    println!("rosbridge at {url}, on {:?}", client.ros_version());
    println!(
        "  its log on /rosout is {}",
        if client.watching_log() {
            "read, so what it refuses is reported"
        } else {
            "not read, so what it refuses goes unseen"
        }
    );

    let channels = client.channels();
    println!("\n{} topics", channels.len());
    for channel in &channels {
        let schema = channel
            .schema
            .as_ref()
            .map(|s| format!("{} ({}, {} B)", s.name, s.encoding, s.data.len()))
            .unwrap_or_default();
        println!("  {:<40} {:<5} {schema}", channel.topic, channel.encoding);
    }

    let ids: Vec<_> = channels.iter().map(|c| c.id).collect();
    client.subscribe(&ids).await?;
    let mut counts: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    let until = Instant::now() + Duration::from_secs_f64(seconds);
    while let Ok(Some(event)) = tokio::time::timeout_at(until.into(), events.recv()).await {
        match event {
            Event::Message(message) => {
                let entry = counts.entry(message.channel.topic.clone()).or_default();
                entry.0 += 1;
                entry.1 += message.data.len() as u64;
            }
            Event::Refused { request, reason } => println!("refused {request:?}: {reason}"),
            Event::BridgeLog { level, text } => println!("rosbridge {level:?}: {text}"),
            Event::Problem(problem) => println!("problem: {problem}"),
            Event::Closed(why) => return Err(format!("closed: {why:?}").into()),
            _ => {}
        }
    }

    println!("\nover {seconds} s");
    for (topic, (messages, bytes)) in &counts {
        println!(
            "  {topic:<40} {:>8.1} Hz {:>10} B",
            *messages as f64 / seconds,
            bytes
        );
    }
    client.close().await;
    Ok(())
}
