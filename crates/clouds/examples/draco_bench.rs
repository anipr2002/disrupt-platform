//! Measures how long a million-point Draco cloud takes to decode.
//!
//! ```sh
//! scripts/agents/slot.sh heavy -- cargo run --release -p disrupt-clouds --example draco_bench [-- <folder>]
//! ```
//!
//! The cloud is one sweep of a 64-ring lidar, 15,625 returns a ring: `x y z intensity`, all
//! float32, as a driver publishes `foxglove.PointCloud`. It is compressed as the Foxglove
//! SDK compresses it (`x y z` one POSITION, `intensity` a GENERIC attribute named in its
//! metadata, one quantization for both) at 12 and 14 bits, with the kd-tree and
//! sequentially, by draco-core's encoder. Each payload is then decoded by draco-core alone,
//! and by this crate whole (draco-core, then packed as Foxglove's app packs it), on one
//! thread and on as many as draco-core takes.
//!
//! Given a folder, the payloads are written there too, so Google's decoders can be timed
//! on the same bytes. The clouds are made here each time and never kept as fixtures.

use std::borrow::Cow;
use std::error::Error;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use disrupt_clouds::{CompressedPointCloud, Pose, Time};
use draco_core::{
    DataType, DecoderBuffer, EncoderBuffer, EncoderOptions, GeometryAttributeType, Metadata,
    PointAttribute, PointCloud, PointCloudDecoder, PointCloudEncoder,
};

const RINGS: usize = 64;
const PER_RING: usize = 15_625;
const RUNS: usize = 15;

/// A sweep of a spinning lidar in a street: ranges of 2 to 80 m that change smoothly
/// along a ring with some noise, and an intensity with a fraction.
fn sweep() -> (Vec<[f32; 3]>, Vec<f32>) {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut noise = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 40) as f64 / (1u64 << 24) as f64 - 0.5
    };
    let mut positions = Vec::with_capacity(RINGS * PER_RING);
    let mut intensities = Vec::with_capacity(RINGS * PER_RING);
    for ring in 0..RINGS {
        let elevation = (ring as f64 - 48.0) * 0.4_f64.to_radians();
        for step in 0..PER_RING {
            let azimuth = step as f64 / PER_RING as f64 * std::f64::consts::TAU;
            let range = 2.0
                + 39.0 * (1.0 + (azimuth * 3.0).sin() * (ring as f64 * 0.21).cos())
                + noise() * 0.05;
            positions.push([
                (range * elevation.cos() * azimuth.cos()) as f32,
                (range * elevation.cos() * azimuth.sin()) as f32,
                (range * elevation.sin()) as f32,
            ]);
            intensities.push((128.0 + 100.0 * (azimuth * 7.0).cos() + noise() * 20.0) as f32);
        }
    }
    (positions, intensities)
}

/// Compresses as the Foxglove SDK's `encode_draco` does.
fn compress(
    positions: &[[f32; 3]],
    intensities: &[f32],
    kd_tree: bool,
    bits: i32,
) -> Result<Vec<u8>, Box<dyn Error>> {
    let points = positions.len();
    let mut cloud = PointCloud::new();
    cloud.set_num_points(points);
    let mut position = PointAttribute::new();
    position.init(
        GeometryAttributeType::Position,
        3,
        DataType::Float32,
        false,
        points,
    );
    let bytes: Vec<u8> = positions
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    position.buffer_mut().data_mut().copy_from_slice(&bytes);
    cloud.add_attribute(position);
    let mut intensity = PointAttribute::new();
    intensity.init(
        GeometryAttributeType::Generic,
        1,
        DataType::Float32,
        false,
        points,
    );
    let bytes: Vec<u8> = intensities.iter().flat_map(|v| v.to_le_bytes()).collect();
    intensity.buffer_mut().data_mut().copy_from_slice(&bytes);
    let id = cloud.add_attribute(intensity);
    let mut metadata = Metadata::new();
    metadata.set_string("name", "intensity")?;
    cloud.set_attribute_metadata(id, metadata)?;

    let mut options = EncoderOptions::new();
    options.set_encoding_method(i32::from(kd_tree));
    options.set_global_int("quantization_bits", bits);
    let mut encoder = PointCloudEncoder::new();
    encoder.set_point_cloud(cloud);
    let mut buffer = EncoderBuffer::new();
    encoder.encode(&options, &mut buffer)?;
    Ok(buffer.data().to_vec())
}

/// The median and the fastest of `RUNS` runs, after two to warm up.
fn time(
    mut run: impl FnMut() -> Result<usize, Box<dyn Error>>,
) -> Result<(Duration, Duration), Box<dyn Error>> {
    run()?;
    run()?;
    let mut times = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let started = Instant::now();
        let points = run()?;
        times.push(started.elapsed());
        if points != RINGS * PER_RING {
            return Err(format!("decoded {points} points").into());
        }
    }
    times.sort();
    Ok((times[RUNS / 2], times[0]))
}

fn ms(d: Duration) -> String {
    format!("{:.1}", d.as_secs_f64() * 1000.0)
}

fn main() -> Result<(), Box<dyn Error>> {
    let folder = std::env::args().nth(1).map(PathBuf::from);
    let (positions, intensities) = sweep();
    println!(
        "{} points, x y z intensity (float32); median and fastest of {RUNS} runs, ms",
        positions.len()
    );
    println!(
        "{:<16} {:>9}  {:>15}  {:>15}  {:>15}  {:>15}",
        "payload", "bytes", "draco-core, 1", "draco-core, all", "ours, 1", "ours, all"
    );
    for (kd_tree, bits) in [(true, 12), (true, 14), (false, 12), (false, 14)] {
        let name = format!("{}-{bits}", if kd_tree { "kdtree" } else { "sequential" });
        let payload = compress(&positions, &intensities, kd_tree, bits)?;
        if let Some(folder) = &folder {
            std::fs::write(folder.join(format!("bench-{name}.drc")), &payload)?;
        }
        let raw = |threads: i32| {
            time(|| {
                let mut decoder = PointCloudDecoder::new();
                decoder.set_threads(threads);
                let mut cloud = PointCloud::new();
                decoder.decode(&mut DecoderBuffer::new(&payload), &mut cloud)?;
                Ok(cloud.num_points())
            })
        };
        let message = CompressedPointCloud {
            timestamp: Time::default(),
            frame_id: "lidar",
            pose: Pose::default(),
            data: Cow::Borrowed(&payload),
            format: "draco",
        };
        let ours = |threads: i32| time(|| Ok(message.decode_on(threads)?.cloud.len()));
        let mut cells = Vec::new();
        for (median, fastest) in [raw(1)?, raw(0)?, ours(1)?, ours(0)?] {
            cells.push(format!("{} ({})", ms(median), ms(fastest)));
        }
        println!(
            "{:<16} {:>9}  {:>15}  {:>15}  {:>15}  {:>15}",
            name,
            payload.len(),
            cells[0],
            cells[1],
            cells[2],
            cells[3]
        );
    }
    Ok(())
}
