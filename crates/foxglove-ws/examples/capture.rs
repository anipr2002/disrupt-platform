//! Saves what a server sends on some topics, to use as test fixtures: for each topic, its
//! channel (`channel.json`), its schema as sent (`schema`), and its first messages
//! (`0.bin`, `1.bin`, …), exactly as they arrived.
//!
//! `cargo run -p disrupt-foxglove-ws --example capture -- ws://127.0.0.1:18765 crates/decode/fixtures/ros2 3 /rosout /fixture/pose`
//!
//! Each topic goes in a folder named after it, slashes as underscores.

use std::collections::HashMap;
use std::error::Error;
use std::path::PathBuf;
use std::time::Duration;

use disrupt_foxglove_ws::{Event, Options, connect};

#[tokio::main(flavor = "multi_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [url, folder, count, topics @ ..] = &args[..] else {
        return Err("usage: capture <url> <folder> <messages per topic> <topic>…".into());
    };
    let count: usize = count.parse()?;
    let (client, mut events) = connect(url, Options::default()).await?;

    let mut channels = Vec::new();
    for topic in topics {
        let channel = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let Some(c) = client.channels().into_iter().find(|c| &c.topic == topic) {
                    return c;
                }
                let _ = events.recv().await;
            }
        })
        .await
        .map_err(|_| format!("{topic} was not advertised"))?;
        channels.push(channel);
    }

    let ids: Vec<_> = channels.iter().map(|c| c.id).collect();
    let subscriptions = client.subscribe(&ids).await?;
    let mut saved: HashMap<u32, usize> = HashMap::new();
    let mut folders = HashMap::new();
    for (subscription, channel) in subscriptions.iter().zip(&channels) {
        let dir =
            PathBuf::from(folder).join(channel.topic.trim_start_matches('/').replace('/', "_"));
        std::fs::create_dir_all(&dir)?;
        let schema = channel.schema.as_ref();
        std::fs::write(
            dir.join("channel.json"),
            format!(
                "{{\n  \"topic\": {:?},\n  \"encoding\": {:?},\n  \"schema_name\": {:?},\n  \"schema_encoding\": {:?}\n}}\n",
                channel.topic,
                channel.encoding,
                schema.map(|s| s.name.as_str()).unwrap_or_default(),
                schema.map(|s| s.encoding.as_str()).unwrap_or_default(),
            ),
        )?;
        if let Some(schema) = schema {
            std::fs::write(dir.join("schema"), &schema.data)?;
        }
        folders.insert(*subscription, dir);
        saved.insert(*subscription, 0);
    }

    tokio::time::timeout(Duration::from_secs(20), async {
        while saved.values().any(|&n| n < count) {
            if let Some(Event::Message(message)) = events.recv().await {
                let n = saved.entry(message.subscription).or_default();
                if *n < count {
                    let dir = &folders[&message.subscription];
                    std::fs::write(dir.join(format!("{n}.bin")), &message.data)?;
                    *n += 1;
                }
            }
        }
        Ok::<_, std::io::Error>(())
    })
    .await
    .map_err(|_| "not every topic sent enough messages in 20 s")??;
    for channel in &channels {
        println!("saved {}", channel.topic);
    }
    Ok(())
}
