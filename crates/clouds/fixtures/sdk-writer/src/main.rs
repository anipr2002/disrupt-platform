//! Writes Draco point clouds exactly as the Foxglove SDK compresses them, into the folder
//! given (`../draco`), and the points that went into the lossless one:
//!
//! ```sh
//! cargo run --manifest-path crates/clouds/fixtures/sdk-writer/Cargo.toml -- crates/clouds/fixtures/draco
//! ```

mod draco;

use std::path::PathBuf;

use draco::{DracoEncodeOptions, DracoMethod, encode_draco};

/// `foxglove.PackedElementField`, as the SDK's code reads it.
pub struct PackedElementField {
    pub name: String,
    pub offset: u32,
    pub r#type: i32,
}

/// The parts of `foxglove.PointCloud` the SDK's encoder reads.
pub struct PointCloud {
    pub point_stride: u32,
    pub fields: Vec<PackedElementField>,
    pub data: Vec<u8>,
}

const UINT16: i32 = 3;
const FLOAT32: i32 = 7;
const FLOAT64: i32 = 8;

fn field(name: &str, offset: u32, r#type: i32) -> PackedElementField {
    PackedElementField {
        name: name.into(),
        offset,
        r#type,
    }
}

/// A small spinning lidar: 16 rings of 16 returns, with intensity, ring and, if asked,
/// range as float64. `x y z intensity ring [range]`, packed.
fn lidar(points: usize, with_range: bool) -> PointCloud {
    let mut fields = vec![
        field("x", 0, FLOAT32),
        field("y", 4, FLOAT32),
        field("z", 8, FLOAT32),
        field("intensity", 12, FLOAT32),
        field("ring", 16, UINT16),
    ];
    let mut stride = 18;
    if with_range {
        fields.push(field("range", 18, FLOAT64));
        stride += 8;
    }
    let mut data = Vec::with_capacity(points * stride);
    for i in 0..points {
        let ring = (i / 16) as u16;
        let azimuth = (i % 16) as f64 / 16.0 * std::f64::consts::TAU;
        let range = 2.0 + (i as f64 * 0.37).sin().abs() * 18.0;
        let elevation = (f64::from(ring) - 7.5) * 0.035;
        let x = (range * azimuth.cos()) as f32;
        let y = (range * azimuth.sin()) as f32;
        let z = (range * elevation) as f32;
        let intensity = ((i * 37) % 256) as f32 + 0.25;
        for v in [x, y, z, intensity] {
            data.extend_from_slice(&v.to_le_bytes());
        }
        data.extend_from_slice(&ring.to_le_bytes());
        if with_range {
            data.extend_from_slice(&range.to_le_bytes());
        }
    }
    PointCloud {
        point_stride: stride as u32,
        fields,
        data,
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let folder = PathBuf::from(std::env::args().nth(1).ok_or("give the folder to write")?);
    let sequential = DracoEncodeOptions::builder()
        .method(DracoMethod::Sequential)
        .build()?;
    let clouds = [
        ("sdk-kdtree-12", lidar(256, false), DracoEncodeOptions::default()),
        ("sdk-sequential-12", lidar(256, false), sequential),
        ("sdk-lossless", lidar(64, true), DracoEncodeOptions::lossless()),
        ("sdk-empty", lidar(0, false), DracoEncodeOptions::default()),
    ];
    for (name, cloud, options) in clouds {
        let payload = encode_draco(&cloud, &options)?;
        std::fs::write(folder.join(format!("{name}.drc")), &payload)?;
        println!("{name}: {} bytes", payload.len());
        // A lossless cloud decodes to exactly what went in, which checks a decoder where
        // Google's cannot be used: on a float64 field.
        if options.is_lossless() {
            std::fs::write(folder.join(format!("{name}.input.bin")), &cloud.data)?;
        }
    }
    Ok(())
}
