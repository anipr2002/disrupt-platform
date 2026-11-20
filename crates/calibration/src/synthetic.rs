//! Pictures of a checkerboard through a known lens, for tests and benchmarks.
//!
//! Every pixel is the average of 13 rays through it, each traced back through the
//! lens to the board's plane, so edges are blurred by area as a real sensor blurs them
//! and corners can be found to a fraction of a pixel. The rays lie on a Fibonacci
//! lattice, each in a column and a row of its own and spread evenly in every direction:
//! a regular grid of rays places an edge square to the picture's axes only to a third
//! of a pixel, which showed as corners 0.35 px out on a board facing the camera, and a
//! lattice of nine lines up with some slanted edges. The board is
//! printed on a sheet one square wider all round, on a grey background. Disrupt's
//! simulated camera (`disrupt:sim:boardcamera` in `modules/robot`) draws the same
//! pictures in Go.

use nalgebra::{Isometry3, Matrix3, Point3, Vector2, Vector3};

use crate::board::Board;
use crate::model::{Distortion, Intrinsics};

/// Grey levels: ink, paper and what is behind the board.
const DARK: f64 = 30.0;
const PAPER: f64 = 225.0;
const BACKGROUND: f64 = 90.0;

/// A camera that can take pictures of boards: its lens, with the ray through every
/// sample of every pixel worked out once.
pub struct Lens {
    intrinsics: Intrinsics,
    distortion: Distortion,
    rays: Vec<Vector2<f64>>,
}

impl Lens {
    /// A camera with this lens.
    #[must_use]
    pub fn new(intrinsics: Intrinsics, distortion: Distortion) -> Self {
        let (w, h) = (intrinsics.width_px, intrinsics.height_px);
        let mut rays = Vec::with_capacity((w * h * RAYS) as usize);
        let offsets = lattice();
        for v in 0..h {
            for u in 0..w {
                for &(du, dv) in &offsets {
                    let pixel = Vector2::new(f64::from(u) - 0.5 + du, f64::from(v) - 0.5 + dv);
                    rays.push(intrinsics.ray(&distortion, pixel));
                }
            }
        }
        Self {
            intrinsics,
            distortion,
            rays,
        }
    }

    /// A grey picture, row by row, of `board` placed at `board_in_camera`.
    #[must_use]
    pub fn picture(&self, board: &Board, board_in_camera: &Isometry3<f64>) -> Vec<u8> {
        let r = board_in_camera.rotation.to_rotation_matrix();
        let r = r.matrix();
        let t = board_in_camera.translation.vector;
        let per_pixel = RAYS as usize;
        let (w, h) = (self.intrinsics.width_px, self.intrinsics.height_px);
        let mut pixels = Vec::with_capacity((w * h) as usize);
        for samples in self.rays.chunks(per_pixel) {
            let mut sum = 0.0;
            for ray in samples {
                sum += shade(board, r, &t, ray);
            }
            pixels.push((sum / per_pixel as f64).round().clamp(0.0, 255.0) as u8);
        }
        pixels
    }

    /// Where the board's inner corners land in the picture, exactly.
    #[must_use]
    pub fn corners(&self, board: &Board, board_in_camera: &Isometry3<f64>) -> Vec<[f64; 2]> {
        board
            .points()
            .iter()
            .filter_map(|p| {
                self.intrinsics
                    .project(&self.distortion, &(board_in_camera * p))
                    .map(|q| [q.x, q.y])
            })
            .collect()
    }
}

/// How many rays a pixel averages, and how far each steps the row: two Fibonacci
/// numbers, which spread the rays evenly. Disrupt's board camera uses the same.
const RAYS: u32 = 13;
const STEP: u32 = 8;

/// Where in a pixel its rays go, from its top left corner.
fn lattice() -> Vec<(f64, f64)> {
    (0..RAYS)
        .map(|k| {
            let row = (k * STEP) % RAYS;
            (
                (f64::from(k) + 0.5) / f64::from(RAYS),
                (f64::from(row) + 0.5) / f64::from(RAYS),
            )
        })
        .collect()
}

/// The grey a ray sees: where it meets the board's plane, which square or the paper
/// round it, or the background.
fn shade(board: &Board, r: &Matrix3<f64>, t: &Vector3<f64>, ray: &Vector2<f64>) -> f64 {
    // Solve bx·r₀ + by·r₁ − λ·ray = −t for where the ray meets the plane z = 0.
    let direction = Vector3::new(ray.x, ray.y, 1.0);
    let system = Matrix3::from_columns(&[
        r.column(0).into_owned(),
        r.column(1).into_owned(),
        -direction,
    ]);
    let Some(inverse) = system.try_inverse() else {
        return BACKGROUND;
    };
    let solved = inverse * (-t);
    if solved.z <= 0.0 {
        return BACKGROUND;
    }
    let (bx, by) = (solved.x / board.square_mm, solved.y / board.square_mm);
    let (cols, rows) = (f64::from(board.columns), f64::from(board.rows));
    // Squares run from −1 to the count; the sheet is a square wider all round.
    if bx < -2.0 || by < -2.0 || bx > cols + 1.0 || by > rows + 1.0 {
        return BACKGROUND;
    }
    if bx < -1.0 || by < -1.0 || bx > cols || by > rows {
        return PAPER;
    }
    if Board::is_dark(bx.floor() as i64, by.floor() as i64) {
        DARK
    } else {
        PAPER
    }
}

/// A board seen from the front at `distance_mm`, turned by `roll`, `pitch` and `yaw`
/// radians about its own centre, and shifted by `shift_mm` across the view: the poses
/// tests take pictures at.
#[must_use]
pub fn board_pose(
    board: &Board,
    distance_mm: f64,
    roll: f64,
    pitch: f64,
    yaw: f64,
    shift_mm: [f64; 2],
) -> Isometry3<f64> {
    let centre = Vector3::new(
        f64::from(board.columns - 1) * board.square_mm / 2.0,
        f64::from(board.rows - 1) * board.square_mm / 2.0,
        0.0,
    );
    // Facing the camera: the board's z comes out of its face toward the lens, so it
    // is the camera's −z; x stays x, so y is the camera's −y.
    let facing =
        nalgebra::UnitQuaternion::from_axis_angle(&Vector3::x_axis(), std::f64::consts::PI);
    let turned = nalgebra::UnitQuaternion::from_euler_angles(roll, pitch, yaw);
    let rotation = turned * facing;
    let at = Point3::new(shift_mm[0], shift_mm[1], distance_mm);
    Isometry3::from_parts((at.coords - rotation * centre).into(), rotation)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lens() -> Lens {
        Lens::new(
            Intrinsics {
                width_px: 160,
                height_px: 120,
                fx: 150.0,
                fy: 150.0,
                ppx: 80.0,
                ppy: 60.0,
            },
            Distortion::default(),
        )
    }

    #[test]
    fn picture_should_show_the_dark_square_at_the_origin_and_paper_beside_it() {
        let board = Board::new(5, 4, 30.0).unwrap();
        let pose = board_pose(&board, 400.0, 0.0, 0.0, 0.0, [0.0, 0.0]);
        let lens = lens();
        let picture = lens.picture(&board, &pose);
        let corners = lens.corners(&board, &pose);
        let at = |p: [f64; 2]| picture[p[1].round() as usize * 160 + p[0].round() as usize];
        let (o, x, y) = (corners[0], corners[1], corners[5]);
        // The middle of square (0, 0) is dark, of square (1, 0) paper.
        let dark = [
            o[0] + 0.5 * (x[0] - o[0]) + 0.5 * (y[0] - o[0]),
            o[1] + 0.5 * (x[1] - o[1]) + 0.5 * (y[1] - o[1]),
        ];
        let light = [dark[0] + (x[0] - o[0]), dark[1] + (x[1] - o[1])];
        assert!(at(dark) < 60, "square (0, 0) is {}", at(dark));
        assert!(at(light) > 200, "square (1, 0) is {}", at(light));
    }

    #[test]
    fn board_pose_should_face_the_camera_with_z_toward_it() {
        let board = Board::new(5, 4, 30.0).unwrap();
        let pose = board_pose(&board, 400.0, 0.0, 0.0, 0.0, [0.0, 0.0]);
        let z = pose.rotation * Vector3::z();
        assert!((z.z + 1.0).abs() < 1e-12, "board z in camera {z}");
        let centre = pose * Point3::new(60.0, 45.0, 0.0);
        assert!((centre - Point3::new(0.0, 0.0, 400.0)).norm() < 1e-9);
    }
}
