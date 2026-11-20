//! How long finding a board's corners takes per picture, and solving for a camera.
//!
//! `cargo run --release -p disrupt-calibration --example calibration_bench`
//!
//! Renders a 9 × 6 board through a known lens at twelve angles, at 640 × 480 and
//! 1280 × 720, then finds the corners in each picture and calibrates from them, and
//! places the camera from three pictures. Each step is run several times and the
//! median and slowest given, with how far the answer is from the truth.

use std::time::Instant;

use disrupt_calibration::synthetic::{Lens, board_pose};
use disrupt_calibration::{
    Board, Distortion, Gray, Intrinsics, Sighting, calibrate, find_corners, place,
};
use nalgebra::Isometry3;

const ROUNDS: usize = 7;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let board = Board::new(9, 6, 25.0)?;
    for (width, height, fx) in [(640u32, 480u32, 612.5), (1280, 720, 1020.0)] {
        let truth = Intrinsics {
            width_px: width,
            height_px: height,
            fx,
            fy: fx * 0.993,
            ppx: f64::from(width) / 2.0 - 1.6,
            ppy: f64::from(height) / 2.0 + 3.7,
        };
        let lens_truth = Distortion {
            rk1: -0.21,
            rk2: 0.07,
            rk3: -0.012,
            tp1: 0.0011,
            tp2: -0.0007,
        };
        let lens = Lens::new(truth, lens_truth, 3);
        let poses = poses(&board, fx / 612.5);
        let pictures: Vec<Vec<u8>> = poses.iter().map(|p| lens.picture(&board, p)).collect();

        let mut finding = Vec::new();
        let mut corners = Vec::new();
        for _ in 0..ROUNDS {
            corners.clear();
            for grey in &pictures {
                let view = Gray {
                    width: width as usize,
                    height: height as usize,
                    pixels: grey,
                };
                let started = Instant::now();
                let found = find_corners(&view, &board);
                finding.push(started.elapsed().as_secs_f64() * 1e3);
                corners.push(found.ok_or("the board was not found")?);
            }
        }

        let mut solving = Vec::new();
        let mut solved = None;
        for _ in 0..ROUNDS {
            let started = Instant::now();
            solved = Some(calibrate(&board, &corners, width, height)?);
            solving.push(started.elapsed().as_secs_f64() * 1e3);
        }
        let solved = solved.ok_or("nothing solved")?;

        let sightings: Vec<Sighting> = poses
            .iter()
            .zip(&corners)
            .take(3)
            .map(|(pose, c)| Sighting {
                corners: c.clone(),
                // A camera at the world's origin, so the board is where the camera saw it.
                board_in_parent: *pose,
            })
            .collect();
        let mut placing = Vec::new();
        let mut placed = None;
        for _ in 0..ROUNDS {
            let started = Instant::now();
            placed = Some(place(
                &board,
                &solved.intrinsics,
                &solved.distortion,
                &sightings,
            )?);
            placing.push(started.elapsed().as_secs_f64() * 1e3);
        }
        let placed = placed.ok_or("nothing placed")?;

        let s = solved.intrinsics;
        println!(
            "{width} × {height}, {} pictures of {} corners",
            pictures.len(),
            board.count()
        );
        println!("  find corners, per picture: {}", spread(&mut finding));
        println!("  calibrate from all:        {}", spread(&mut solving));
        println!("  place from three:          {}", spread(&mut placing));
        println!(
            "  fx {:.3} ({:.3}), fy {:.3} ({:.3}), ppx {:.3} ({:.3}), ppy {:.3} ({:.3})",
            s.fx, truth.fx, s.fy, truth.fy, s.ppx, truth.ppx, s.ppy, truth.ppy
        );
        let d = solved.distortion;
        println!(
            "  rk1 {:.5} ({}), rk2 {:.5} ({}), rk3 {:.5} ({}), tp1 {:.6} ({}), tp2 {:.6} ({})",
            d.rk1,
            lens_truth.rk1,
            d.rk2,
            lens_truth.rk2,
            d.rk3,
            lens_truth.rk3,
            d.tp1,
            lens_truth.tp1,
            d.tp2,
            lens_truth.tp2
        );
        println!(
            "  error {:.4} px; placed {:.3} mm and {:.4}° from the truth, error {:.4} px",
            solved.error_px,
            placed.camera_in_parent.translation.vector.norm(),
            placed.camera_in_parent.rotation.angle().to_degrees(),
            placed.error_px,
        );
    }
    Ok(())
}

fn spread(ms: &mut [f64]) -> String {
    ms.sort_by(f64::total_cmp);
    format!(
        "median {:.2} ms, slowest {:.2} ms",
        ms[ms.len() / 2],
        ms[ms.len() - 1]
    )
}

/// The twelve poses the crate's tests use, brought closer for a longer lens.
fn poses(board: &Board, zoom: f64) -> Vec<Isometry3<f64>> {
    [
        (0.0, 0.0, 0.0, [0.0, 0.0], 520.0),
        (0.35, 0.0, 0.1, [-60.0, -40.0], 480.0),
        (-0.35, 0.1, -0.1, [60.0, 40.0], 500.0),
        (0.0, 0.4, 0.2, [70.0, -50.0], 470.0),
        (0.1, -0.4, -0.2, [-70.0, 50.0], 490.0),
        (0.3, 0.3, 0.05, [0.0, 60.0], 560.0),
        (-0.3, -0.3, -0.05, [0.0, -60.0], 540.0),
        (0.2, -0.25, 0.6, [-30.0, 10.0], 430.0),
        (-0.25, 0.2, -0.6, [30.0, -10.0], 450.0),
        (0.45, 0.15, 0.0, [-80.0, 0.0], 520.0),
        (-0.15, -0.45, 0.0, [80.0, 0.0], 520.0),
        (0.05, 0.05, 1.2, [0.0, 0.0], 420.0),
    ]
    .iter()
    .map(|&(roll, pitch, yaw, shift, distance)| {
        board_pose(board, distance * zoom, roll, pitch, yaw, shift)
    })
    .collect()
}
