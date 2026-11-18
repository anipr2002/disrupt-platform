//! Measures how long a point cloud takes to make ready and to thin for a view.
//!
//! Run with `cargo run --release -p disrupt-engine --example cloud_bench`.
//!
//! Two clouds stand for what cameras send. The first is viam-server's fake camera at
//! its default size: one point per pixel of 1280 × 720, a smooth surface. The second is
//! a depth camera at 640 × 480 looking at a room: a floor, a wall and a box, with
//! noise in every depth and some pixels with no depth at all.
//!
//! `Cloud::new` puts the points in Z order once, when a cloud arrives; each view then
//! thins it with one pass. A view at 60 frames a second has 16.7 ms a frame, but a
//! cloud is thinned when it arrives or the view's size changes, not every frame.

use std::time::Instant;

use disrupt_engine::cloud::{Cloud, CloudError, KEPT_POINTS, MOST_POINTS, Points};

const RUNS: usize = 9;

/// The fake camera's cloud: `x` and `y` are the pixel, depth grows with the distance
/// from one corner, colour runs from yellow to blue. In metres, as viam-server sends it.
fn fake_camera(width: u32, height: u32) -> Points {
    let corner = f64::from(width).hypot(f64::from(height));
    let mut positions = Vec::new();
    let mut colours = Vec::new();
    for x in 0..width {
        for y in 0..height {
            let far = f64::from(x).hypot(f64::from(y)) / corner;
            positions.push([
                x as f32 / 1000.0,
                y as f32 / 1000.0,
                (255.0 * far) as f32 / 1000.0,
            ]);
            let shade = (255.0 * far) as u8;
            colours.push([255 - shade, 255 - shade, shade]);
        }
    }
    Points {
        positions,
        colours: Some(colours),
    }
}

/// A depth camera in a room: each pixel's ray meets the floor, a wall 4 m away or a box
/// in front of it, with 1 % noise in depth; one pixel in twenty has no depth.
fn depth_camera(width: u32, height: u32) -> Points {
    let mut state: u64 = 0x2545_f491_4f6c_dd1d;
    let mut noise = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    let focal = f64::from(width) * 0.6;
    let mut positions = Vec::new();
    let mut colours = Vec::new();
    for v in 0..height {
        for u in 0..width {
            let rx = (f64::from(u) - f64::from(width) / 2.0) / focal;
            let ry = (f64::from(v) - f64::from(height) / 2.0) / focal;
            // The floor is 1 m below the camera; the wall 4 m ahead; the box 2 m ahead,
            // half a metre across, sitting on the floor.
            let mut depth = 4.0;
            if ry > 0.0 {
                depth = f64::min(depth, 1.0 / ry);
            }
            if (rx * 2.0).abs() < 0.25 && ry * 2.0 > 0.5 && ry * 2.0 < 1.0 {
                depth = 2.0;
            }
            if noise() < 0.05 {
                positions.push([f32::NAN; 3]);
                colours.push([0; 3]);
                continue;
            }
            let depth = depth * (1.0 + (noise() - 0.5) * 0.02);
            positions.push([(rx * depth) as f32, (ry * depth) as f32, depth as f32]);
            let shade = (depth * 60.0) as u8;
            colours.push([shade, 200 - shade / 2, 90]);
        }
    }
    Points {
        positions,
        colours: Some(colours),
    }
}

fn median(mut millis: Vec<f64>) -> f64 {
    millis.sort_by(f64::total_cmp);
    millis[millis.len() / 2]
}

fn bench(name: &str, points: &Points) -> Result<(), CloudError> {
    let mut made = Vec::with_capacity(RUNS);
    let mut cloud = None;
    for _ in 0..RUNS {
        let given = points.clone();
        let started = Instant::now();
        let ready = Cloud::new(given)?;
        made.push(started.elapsed().as_secs_f64() * 1e3);
        cloud = Some(ready);
    }
    let Some(cloud) = cloud else { return Ok(()) };
    println!(
        "| {name} | {} points | made ready | {:.1} ms | |",
        cloud.len(),
        median(made)
    );
    for budget in [KEPT_POINTS, 250_000, 500_000, MOST_POINTS] {
        let mut millis = Vec::with_capacity(RUNS);
        let mut thinned = None;
        for _ in 0..RUNS {
            let started = Instant::now();
            let view = cloud.thin(budget);
            millis.push(started.elapsed().as_secs_f64() * 1e3);
            thinned = Some(view);
        }
        let Some(thinned) = thinned else { continue };
        println!(
            "| {name} | {} points | thinned to {budget} | {:.2} ms | {} kept, voxel {:.1} mm |",
            cloud.len(),
            median(millis),
            thinned.points.positions.len(),
            thinned.voxel_m * 1000.0,
        );
    }
    Ok(())
}

fn main() -> Result<(), CloudError> {
    println!("| cloud | size | step | median | result |");
    println!("|---|---|---|---|---|");
    bench("fake camera 1280 × 720", &fake_camera(1280, 720))?;
    bench("depth camera 640 × 480", &depth_camera(640, 480))?;
    Ok(())
}
