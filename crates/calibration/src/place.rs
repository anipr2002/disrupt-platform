//! Where a camera is, from pictures of a board at a known place.
//!
//! Each picture gives where the board was in the camera's frame, from its corners and
//! the camera's intrinsics; the person says where the board was in the camera's parent
//! frame. One picture then fixes the camera, and several are fitted together: the
//! camera's six numbers are refined by Levenberg–Marquardt until the board's corners,
//! carried from where the board was through where the camera is, land as close as
//! they can to where they were found. Either the camera or the board may move between
//! pictures, as long as where the board was in the camera's parent is known for each:
//! a camera fixed to the world looking at a board on a table, or at a board held by
//! an arm's gripper, or a camera on an arm looking at a board on the table.
//!
//! A board that looks the same turned half round is refused, since its corners cannot
//! say which way round it lies.

use nalgebra::{DMatrix, DVector, Isometry3, UnitQuaternion, Vector2, Vector3, Vector4};

use crate::CalibrationError;
use crate::board::Board;
use crate::intrinsics::{
    errors, fill_residuals, homography, pose_from_homography, pose_from_params, pose_params,
};
use crate::lm::{self, minimise};
use crate::model::{Distortion, Intrinsics};

/// One picture of the board, and where the board was in the camera's parent frame
/// when it was taken.
#[derive(Debug, Clone, PartialEq)]
pub struct Sighting {
    /// The board's corners in the picture, in the order of [`Board::points`].
    pub corners: Vec<[f64; 2]>,
    /// Where the board was, in the camera's parent frame.
    pub board_in_parent: Isometry3<f64>,
}

/// Where a camera is, found from pictures of a board.
#[derive(Debug, Clone, PartialEq)]
pub struct Placement {
    /// Where the camera is in its parent frame: its `frame` in Viam's configuration.
    pub camera_in_parent: Isometry3<f64>,
    /// The root mean square distance, in pixels, from each corner found to where the
    /// camera, so placed, puts it.
    pub error_px: f64,
    /// How each picture fits, in the order given.
    pub pictures: Vec<PlacedPicture>,
}

/// How one picture agrees with the camera's place.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacedPicture {
    /// Root mean square distance from each corner found to where it is put, in pixels.
    pub error_px: f64,
    /// The furthest of them.
    pub worst_px: f64,
    /// How far from the place found this picture alone puts the camera, in millimetres.
    pub apart_mm: f64,
    /// How far it turns it, in degrees.
    pub apart_deg: f64,
}

/// Where the board was in the camera's frame, from its corners in one picture taken
/// through a camera with these intrinsics and distortion.
///
/// # Errors
///
/// [`CalibrationError::Pictures`] when the picture does not have every corner, or
/// they do not lie on a plane's view.
pub fn board_in_camera(
    board: &Board,
    intrinsics: &Intrinsics,
    distortion: &Distortion,
    corners: &[[f64; 2]],
) -> Result<Isometry3<f64>, CalibrationError> {
    if corners.len() != board.count() {
        return Err(CalibrationError::Pictures {
            what: format!(
                "a picture needs all {} of the board's corners",
                board.count()
            ),
        });
    }
    let points = board.points();
    // On the plane a millimetre in front of the camera, the board's view is a
    // homography with the camera matrix the identity.
    let rays: Vec<[f64; 2]> = corners
        .iter()
        .map(|c| {
            let r = intrinsics.ray(distortion, Vector2::new(c[0], c[1]));
            [r.x, r.y]
        })
        .collect();
    let h = homography(&points, &rays).ok_or_else(|| CalibrationError::Pictures {
        what: "a picture's corners do not lie on a plane's view".to_owned(),
    })?;
    let start = pose_from_homography(&nalgebra::Matrix3::identity(), &h);
    let camera = camera_params(intrinsics, distortion);
    let seen: Vec<Vector2<f64>> = corners.iter().map(|c| Vector2::new(c[0], c[1])).collect();
    let residuals = |p: &DVector<f64>| {
        let mut r = DVector::zeros(2 * points.len());
        fill_residuals(&camera, p.as_slice(), &points, &seen, r.as_mut_slice());
        r
    };
    let fit = minimise(pose_params(&start), &residuals, &|p, _| {
        numeric(&residuals, p)
    });
    Ok(pose_from_params(fit.params.as_slice()))
}

/// Where the camera is in its parent frame, from `sightings` of `board` taken through
/// a camera with these intrinsics and distortion.
///
/// # Errors
///
/// [`CalibrationError::Board`] for a board that looks the same turned half round;
/// [`CalibrationError::Pictures`] with no pictures, or one without every corner.
pub fn place(
    board: &Board,
    intrinsics: &Intrinsics,
    distortion: &Distortion,
    sightings: &[Sighting],
) -> Result<Placement, CalibrationError> {
    if board.looks_the_same_turned() {
        return Err(CalibrationError::Board {
            what: format!(
                "a board of {} × {} corners looks the same turned half round, so where it lies cannot be told; place a camera with one whose counts are one odd and one even, such as 9 × 6",
                board.columns, board.rows
            ),
        });
    }
    if sightings.is_empty() {
        return Err(CalibrationError::Pictures {
            what: "placing a camera needs at least one picture of the board at its known place"
                .to_owned(),
        });
    }
    // Where each picture alone puts the camera.
    let alone: Vec<Isometry3<f64>> = sightings
        .iter()
        .map(|s| {
            board_in_camera(board, intrinsics, distortion, &s.corners)
                .map(|seen| s.board_in_parent * seen.inverse())
        })
        .collect::<Result<_, _>>()?;
    let start = mean_pose(&alone);

    let points = board.points();
    let camera = camera_params(intrinsics, distortion);
    let seen: Vec<Vec<Vector2<f64>>> = sightings
        .iter()
        .map(|s| s.corners.iter().map(|c| Vector2::new(c[0], c[1])).collect())
        .collect();
    let block = 2 * points.len();
    let residuals = |p: &DVector<f64>| {
        let camera_in_parent = pose_from_params(p.as_slice());
        let mut r = DVector::zeros(block * sightings.len());
        for (n, (sighting, seen)) in sightings.iter().zip(&seen).enumerate() {
            let board = camera_in_parent.inverse() * sighting.board_in_parent;
            fill_residuals(
                &camera,
                pose_params(&board).as_slice(),
                &points,
                seen,
                r.rows_mut(block * n, block).as_mut_slice(),
            );
        }
        r
    };
    let fit = minimise(pose_params(&start), &residuals, &|p, _| {
        numeric(&residuals, p)
    });
    let camera_in_parent = pose_from_params(fit.params.as_slice());
    let (error_px, _) = errors(fit.residuals.as_slice());
    let pictures = alone
        .iter()
        .enumerate()
        .map(|(n, one)| {
            let (error_px, worst_px) = errors(fit.residuals.rows(block * n, block).as_slice());
            PlacedPicture {
                error_px,
                worst_px,
                apart_mm: (one.translation.vector - camera_in_parent.translation.vector).norm(),
                apart_deg: one
                    .rotation
                    .angle_to(&camera_in_parent.rotation)
                    .to_degrees(),
            }
        })
        .collect();
    Ok(Placement {
        camera_in_parent,
        error_px,
        pictures,
    })
}

fn camera_params(intrinsics: &Intrinsics, distortion: &Distortion) -> [f64; 9] {
    [
        intrinsics.fx,
        intrinsics.fy,
        intrinsics.ppx,
        intrinsics.ppy,
        distortion.rk1,
        distortion.rk2,
        distortion.tp1,
        distortion.tp2,
        distortion.rk3,
    ]
}

fn numeric(f: &dyn Fn(&DVector<f64>) -> DVector<f64>, p: &DVector<f64>) -> DMatrix<f64> {
    let columns: Vec<DVector<f64>> = (0..p.len()).map(|k| lm::column(f, p, k)).collect();
    DMatrix::from_columns(&columns)
}

/// The mean of poses that are close together: their translations' mean, and their
/// rotations' as quaternions turned to one side and summed.
fn mean_pose(poses: &[Isometry3<f64>]) -> Isometry3<f64> {
    let n = poses.len().max(1) as f64;
    let translation = poses
        .iter()
        .map(|p| p.translation.vector)
        .sum::<Vector3<f64>>()
        / n;
    let first = poses
        .first()
        .map_or_else(UnitQuaternion::identity, |p| p.rotation);
    let mut sum = Vector4::zeros();
    for p in poses {
        let q = p.rotation.coords;
        sum += if q.dot(&first.coords) < 0.0 { -q } else { q };
    }
    let rotation = UnitQuaternion::from_quaternion(nalgebra::Quaternion::from(sum));
    Isometry3::from_parts(translation.into(), rotation)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intrinsics::tests::{TRUE_CAMERA, TRUE_LENS, gaussian, poses, seen};
    use nalgebra::Translation3;

    /// A camera a metre and a half above the world, looking down and a little forward.
    fn camera_in_world() -> Isometry3<f64> {
        let down = UnitQuaternion::from_axis_angle(&Vector3::x_axis(), std::f64::consts::PI);
        let tilt = UnitQuaternion::from_axis_angle(&Vector3::x_axis(), 0.25);
        Isometry3::from_parts(Translation3::new(120.0, -340.0, 1500.0), tilt * down)
    }

    #[test]
    fn place_should_find_a_fixed_camera_from_a_board_on_the_table() {
        let board = Board::new(9, 6, 25.0).unwrap();
        let camera = camera_in_world();
        // Face up on the table, in sight of the camera, in three places.
        let places = [
            Isometry3::translation(0.0, 0.0, 0.0),
            Isometry3::from_parts(
                Translation3::new(80.0, 60.0, 0.0),
                UnitQuaternion::from_axis_angle(&Vector3::z_axis(), 0.4),
            ),
            Isometry3::translation(-90.0, -30.0, 40.0),
        ];
        let mut seed = 11;
        let sightings: Vec<Sighting> = places
            .iter()
            .map(|&board_in_world| Sighting {
                corners: seen(
                    &board,
                    &TRUE_CAMERA,
                    &TRUE_LENS,
                    &(camera.inverse() * board_in_world),
                    0.1,
                    &mut seed,
                ),
                board_in_parent: board_in_world,
            })
            .collect();

        let placed = place(&board, &TRUE_CAMERA, &TRUE_LENS, &sightings).unwrap();

        let apart = (placed.camera_in_parent.translation.vector - camera.translation.vector).norm();
        let turned = placed
            .camera_in_parent
            .rotation
            .angle_to(&camera.rotation)
            .to_degrees();
        assert!(apart < 2.0, "the camera was put {apart} mm away");
        assert!(turned < 0.1, "the camera was turned {turned}°");
        assert!(placed.error_px < 0.2, "error {}", placed.error_px);
        assert_eq!(placed.pictures.len(), 3);
    }

    #[test]
    fn place_should_find_a_camera_on_an_arm_from_pictures_taken_as_it_moved() {
        let board = Board::new(9, 6, 25.0).unwrap();
        // The camera on the arm's end, 60 mm out and looking along the end's z.
        let camera_on_end = Isometry3::from_parts(
            Translation3::new(0.0, 60.0, 30.0),
            UnitQuaternion::from_axis_angle(&Vector3::z_axis(), 0.1),
        );
        // The board where the calibration tests' poses put it, seen from the end.
        let board_in_world = Isometry3::translation(300.0, 0.0, 0.0);
        let mut seed = 5;
        let sightings: Vec<Sighting> = poses(&board)
            .iter()
            .take(5)
            .map(|board_in_camera| {
                let end_in_world = board_in_world * (camera_on_end * board_in_camera).inverse();
                Sighting {
                    corners: seen(
                        &board,
                        &TRUE_CAMERA,
                        &TRUE_LENS,
                        board_in_camera,
                        0.1,
                        &mut seed,
                    ),
                    // The camera's parent is the end: the board, in the end's frame.
                    board_in_parent: end_in_world.inverse() * board_in_world,
                }
            })
            .collect();

        let placed = place(&board, &TRUE_CAMERA, &TRUE_LENS, &sightings).unwrap();

        let apart =
            (placed.camera_in_parent.translation.vector - camera_on_end.translation.vector).norm();
        assert!(apart < 2.0, "the camera was put {apart} mm away");
        assert!(
            placed
                .camera_in_parent
                .rotation
                .angle_to(&camera_on_end.rotation)
                < 0.002
        );
        assert!(placed.pictures.iter().all(|p| p.apart_mm < 5.0));
    }

    #[test]
    fn place_should_show_a_picture_whose_board_was_not_where_it_was_said_to_be() {
        let board = Board::new(9, 6, 25.0).unwrap();
        let camera = camera_in_world();
        let mut seed = 2;
        let mut sightings: Vec<Sighting> = [0.0, 50.0, -50.0]
            .iter()
            .map(|&x| {
                let board_in_world = Isometry3::translation(x, 0.0, 0.0);
                Sighting {
                    corners: seen(
                        &board,
                        &TRUE_CAMERA,
                        &TRUE_LENS,
                        &(camera.inverse() * board_in_world),
                        0.05,
                        &mut seed,
                    ),
                    board_in_parent: board_in_world,
                }
            })
            .collect();
        // The last board was said to be 30 mm from where it was.
        sightings[2].board_in_parent = Isometry3::translation(-20.0, 0.0, 0.0);

        let placed = place(&board, &TRUE_CAMERA, &TRUE_LENS, &sightings).unwrap();

        assert!(placed.pictures[2].apart_mm > 15.0, "{:?}", placed.pictures);
        assert!(placed.error_px > 1.0);
    }

    #[test]
    fn place_should_refuse_a_board_that_looks_the_same_turned_half_round() {
        let board = Board::new(8, 6, 25.0).unwrap();
        assert!(matches!(
            place(&board, &TRUE_CAMERA, &TRUE_LENS, &[]),
            Err(CalibrationError::Board { .. })
        ));
    }

    #[test]
    fn board_in_camera_should_find_the_board_through_a_bent_lens() {
        let board = Board::new(9, 6, 25.0).unwrap();
        let mut seed = 4;
        let truth = &poses(&board)[3];
        let corners = seen(&board, &TRUE_CAMERA, &TRUE_LENS, truth, 0.0, &mut seed);
        let _ = gaussian(&mut seed);

        let found = board_in_camera(&board, &TRUE_CAMERA, &TRUE_LENS, &corners).unwrap();

        assert!((found.translation.vector - truth.translation.vector).norm() < 1e-6);
    }
}
