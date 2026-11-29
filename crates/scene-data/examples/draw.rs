//! Draws a captured topic and writes the encoded drawing, to look at what the renderer
//! gets.
//!
//!     cargo run -p disrupt-scene-data --example draw -- crates/scene-data/fixtures/ros2/scan out.bin
//!
//! The folder holds `channel.json`, `schema` and `0.bin`, `1.bin`… as
//! `crates/foxglove-ws/examples/capture.rs` saves them. Every message is applied in order,
//! then what the topic draws is written.

use std::path::PathBuf;

use anyhow::{Context, anyhow};
use disrupt_decode::Decoder;
use disrupt_scene_data::{PointOptions, Topic, encode};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let folder = PathBuf::from(args.next().context("a captured topic's folder")?);
    let out = PathBuf::from(args.next().context("where to write the drawing")?);
    let channel: serde_json::Value =
        serde_json::from_slice(&std::fs::read(folder.join("channel.json"))?)?;
    let field = |name: &str| {
        channel[name]
            .as_str()
            .ok_or_else(|| anyhow!("channel.json has no {name}"))
    };
    let schema_name = field("schema_name")?;
    let decoder = Decoder::new(
        field("encoding")?,
        schema_name,
        field("schema_encoding")?,
        &std::fs::read(folder.join("schema"))?,
    )?;
    let mut topic = Topic::for_schema(schema_name)?;
    for i in 0.. {
        let Ok(bytes) = std::fs::read(folder.join(format!("{i}.bin"))) else {
            break;
        };
        let problems = topic.add(&decoder.decode(&bytes)?, 0, &PointOptions::default())?;
        for problem in problems {
            println!("problem: {problem}");
        }
    }
    let drawing = topic.drawing(0, PointOptions::default().budget);
    let encoded = encode(&drawing);
    std::fs::write(&out, &encoded)?;
    for group in &drawing.groups {
        println!(
            "{} at {}.{:09}: {} cubes, {} spheres, {} cylinders, {} lines, {} triangles, {} texts, {} models, {} point sets ({} points)",
            group.frame_id,
            group.stamp.sec,
            group.stamp.nsec,
            group.cubes.len(),
            group.spheres.len(),
            group.cylinders.len(),
            group.lines.len(),
            group.triangles.len(),
            group.texts.len(),
            group.models.len(),
            group.points.len(),
            group.points.iter().map(|p| p.len()).sum::<usize>(),
        );
    }
    println!("{} bytes written to {}", encoded.len(), out.display());
    Ok(())
}
