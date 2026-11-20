//! A camera's intrinsics and distortion from pictures of a checkerboard, by Zhang's
//! method ("A flexible new technique for camera calibration", 2000).
//!
//! Each picture's corners give a homography from the board's plane to the picture.
//! Every homography puts two constraints on the camera's intrinsics, so three pictures
//! at different angles, with the axes taken as square to each other (no skew, as
//! Viam's model has none), fix them in closed form, and then where the board was in
//! each picture. That first answer ignores distortion. It is then refined by
//! Levenberg–Marquardt over every corner of every picture at once: four intrinsics,
//! five distortion terms and six numbers for each picture's board, until the corners
//! the model puts back are as close as they can be to those found.
//!
//! The answer comes with how far, in pixels, the corners put back are from those
//! found, over all the pictures and for each, and one standard deviation of each
//! parameter, from the curvature of the fit, so a number that the pictures do not pin
//! down shows it.

use nalgebra::{
    DMatrix, DVector, Isometry3, Matrix3, Point3, Rotation3, Translation3, UnitQuaternion, Vector2,
    Vector3,
};

use crate::CalibrationError;
use crate::board::Board;
use crate::lm::{self, minimise};
use crate::model::{Distortion, Intrinsics};

/// The fewest pictures a calibration is made from. More, at more angles and across
/// more of the picture, pin the answer down better; ten to twenty is usual.
pub const FEWEST_PICTURES: usize = 3;

/// How many numbers describe the camera: fx, fy, ppx, ppy, then rk1, rk2, tp1, tp2,
/// rk3, in OpenCV's order.
const CAMERA: usize = 9;
/// How many describe where the board is in one picture: a rotation as an axis scaled
/// by its angle in radians, and a translation in millimetres.
const POSE: usize = 6;

/// A camera's intrinsics and distortion, found from pictures of a board.
#[derive(Debug, Clone, PartialEq)]
pub struct Calibration {
    /// Focal lengths and principal point, for a picture of the size taken.
    pub intrinsics: Intrinsics,
    /// The lens's distortion.
    pub distortion: Distortion,
    /// One standard deviation of each number above, in the same units.
    pub spread: Spread,
    /// The root mean square distance, in pixels, from each corner found to where the
    /// calibrated camera puts it back.
    pub error_px: f64,
    /// The same for each picture, in the order given.
    pub pictures: Vec<PictureFit>,
}

/// One standard deviation of each number a calibration found.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[allow(missing_docs)]
pub struct Spread {
    pub fx: f64,
    pub fy: f64,
    pub ppx: f64,
    pub ppy: f64,
    pub rk1: f64,
    pub rk2: f64,
    pub rk3: f64,
    pub tp1: f64,
    pub tp2: f64,
}

/// How well one picture fits.
#[derive(Debug, Clone, PartialEq)]
pub struct PictureFit {
    /// Root mean square distance from each corner found to where it is put back, in pixels.
    pub error_px: f64,
    /// The furthest of them.
    pub worst_px: f64,
    /// Where the board was, in the camera's frame.
    pub board_in_camera: Isometry3<f64>,
}

/// The intrinsics and distortion of the camera that took `pictures` of `board`, each
/// the board's corners in the order of [`Board::points`], in pictures `width_px` ×
/// `height_px`.
///
/// # Errors
///
/// [`CalibrationError::Pictures`] for fewer than [`FEWEST_PICTURES`] pictures, a
/// picture without every corner, or pictures that do not fix the camera, such as all
/// taken square on; [`CalibrationError::NoAnswer`] when the fit does not settle.
pub fn calibrate(
    board: &Board,
    pictures: &[Vec<[f64; 2]>],
    width_px: u32,
    height_px: u32,
) -> Result<Calibration, CalibrationError> {
    if pictures.len() < FEWEST_PICTURES {
        return Err(CalibrationError::Pictures {
            what: format!(
                "a calibration needs at least {FEWEST_PICTURES} pictures of the board, at different angles"
            ),
        });
    }
    if pictures.iter().any(|p| p.len() != board.count()) {
        return Err(CalibrationError::Pictures {
            what: format!(
                "every picture needs all {} of the board's corners",
                board.count()
            ),
        });
    }
    let points = board.points();
    let homographies: Vec<Matrix3<f64>> = pictures
        .iter()
        .map(|seen| homography(&points, seen))
        .collect::<Option<_>>()
        .ok_or_else(|| CalibrationError::Pictures {
            what: "a picture's corners do not lie on a plane's view".to_owned(),
        })?;
    let k = closed_form(&homographies, width_px, height_px).ok_or_else(|| {
        CalibrationError::Pictures {
            what:
                "the pictures do not fix the camera: take them with the board tilted different ways"
                    .to_owned(),
        }
    })?;

    let mut start = DVector::zeros(CAMERA + POSE * pictures.len());
    start[0] = k[(0, 0)];
    start[1] = k[(1, 1)];
    start[2] = k[(0, 2)];
    start[3] = k[(1, 2)];
    for (n, h) in homographies.iter().enumerate() {
        let pose = pose_from_homography(&k, h);
        start
            .rows_mut(CAMERA + POSE * n, POSE)
            .copy_from(&pose_params(&pose));
    }

    let observed: Vec<Vec<Vector2<f64>>> = pictures
        .iter()
        .map(|seen| seen.iter().map(|p| Vector2::new(p[0], p[1])).collect())
        .collect();
    let residuals = |params: &DVector<f64>| {
        let mut r = DVector::zeros(2 * points.len() * observed.len());
        for (n, seen) in observed.iter().enumerate() {
            let pose = params.rows(CAMERA + POSE * n, POSE);
            let camera = params.rows(0, CAMERA);
            fill_residuals(
                camera.as_slice(),
                pose.as_slice(),
                &points,
                seen,
                r.rows_mut(2 * points.len() * n, 2 * points.len())
                    .as_mut_slice(),
            );
        }
        r
    };
    let jacobian = |params: &DVector<f64>, k3_free: bool| {
        let rows = 2 * points.len() * observed.len();
        let mut j = DMatrix::zeros(rows, params.len());
        // A term held fixed has no column, so no step moves it.
        let free = if k3_free { CAMERA } else { CAMERA - 1 };
        for k in 0..free {
            j.set_column(k, &lm::column(&residuals, params, k));
        }
        // A picture's own six numbers move only its own corners.
        let block = 2 * points.len();
        for (n, seen) in observed.iter().enumerate() {
            for k in 0..POSE {
                let at = CAMERA + POSE * n + k;
                let h = 1e-6 * params[at].abs().max(1e-3);
                let mut up = params.rows(CAMERA + POSE * n, POSE).into_owned();
                let mut down = up.clone();
                up[k] += h;
                down[k] -= h;
                let camera = params.rows(0, CAMERA);
                let mut ru = vec![0.0; block];
                let mut rd = vec![0.0; block];
                fill_residuals(camera.as_slice(), up.as_slice(), &points, seen, &mut ru);
                fill_residuals(camera.as_slice(), down.as_slice(), &points, seen, &mut rd);
                for row in 0..block {
                    j[(block * n + row, at)] = (ru[row] - rd[row]) / (2.0 * h);
                }
            }
        }
        j
    };
    // rk3 is kept only when the pictures pin it down. Where the board never reached
    // the picture's corners, rk2 and rk3 trade off against each other, and a large rk3
    // that fits the middle sends the edges anywhere.
    let mut fit = minimise(start.clone(), &residuals, &|p, _| jacobian(p, true));
    let mut k3_free = true;
    let k3_spread = spread_of(
        &fit.normal,
        fit.residuals.norm_squared(),
        fit.residuals.len(),
        true,
    )[8];
    let pinned = fit.params[8].abs() > 2.0 * k3_spread;
    if !pinned {
        fit = minimise(start, &residuals, &|p, _| jacobian(p, false));
        k3_free = false;
    }
    let p = &fit.params;
    if !p.iter().all(|v| v.is_finite()) || p[0] <= 0.0 || p[1] <= 0.0 {
        return Err(CalibrationError::NoAnswer {
            what: "the fit did not settle on a camera".to_owned(),
        });
    }

    let corners = points.len();
    let pictures_fit = (0..observed.len())
        .map(|n| {
            let r = fit.residuals.rows(2 * corners * n, 2 * corners);
            let (error_px, worst_px) = errors(r.as_slice());
            PictureFit {
                error_px,
                worst_px,
                board_in_camera: pose_from_params(p.rows(CAMERA + POSE * n, POSE).as_slice()),
            }
        })
        .collect();
    let (error_px, _) = errors(fit.residuals.as_slice());
    let spread = spread_of(
        &fit.normal,
        fit.residuals.norm_squared(),
        fit.residuals.len(),
        k3_free,
    );
    Ok(Calibration {
        intrinsics: Intrinsics {
            width_px,
            height_px,
            fx: p[0],
            fy: p[1],
            ppx: p[2],
            ppy: p[3],
        },
        distortion: Distortion {
            rk1: p[4],
            rk2: p[5],
            tp1: p[6],
            tp2: p[7],
            rk3: p[8],
        },
        spread: Spread {
            fx: spread[0],
            fy: spread[1],
            ppx: spread[2],
            ppy: spread[3],
            rk1: spread[4],
            rk2: spread[5],
            tp1: spread[6],
            tp2: spread[7],
            rk3: spread[8],
        },
        error_px,
        pictures: pictures_fit,
    })
}

/// One standard deviation of each of the first [`CAMERA`] parameters: the noise left
/// in the residuals, through the inverse of Jᵀ·J. rk3 held at zero has none.
fn spread_of(normal: &DMatrix<f64>, cost: f64, residuals: usize, k3_free: bool) -> Vec<f64> {
    let mut normal = normal.clone();
    if !k3_free {
        normal[(8, 8)] = 1.0;
    }
    let unknowns = normal.nrows() - usize::from(!k3_free);
    let free = residuals.saturating_sub(unknowns);
    let Some(inverse) = normal.try_inverse().filter(|_| free > 0) else {
        return vec![f64::NAN; CAMERA];
    };
    let mut inverse = inverse;
    if !k3_free {
        inverse[(8, 8)] = 0.0;
    }
    let variance = cost / free as f64;
    (0..CAMERA)
        .map(|k| (variance * inverse[(k, k)]).max(0.0).sqrt())
        .collect()
}

/// The root mean square and the largest distance in pixels, from residuals in pairs.
pub(crate) fn errors(residuals: &[f64]) -> (f64, f64) {
    let mut sum = 0.0;
    let mut worst: f64 = 0.0;
    let pairs = residuals.len() / 2;
    for pair in residuals.as_chunks::<2>().0 {
        let d2 = pair[0] * pair[0] + pair[1] * pair[1];
        sum += d2;
        worst = worst.max(d2.sqrt());
    }
    ((sum / pairs.max(1) as f64).sqrt(), worst)
}

/// Where the camera described by `camera` (fx, fy, ppx, ppy, rk1, rk2, tp1, tp2, rk3)
/// puts each of `points`, placed by `pose`, less where it was `seen`.
pub(crate) fn fill_residuals(
    camera: &[f64],
    pose: &[f64],
    points: &[Point3<f64>],
    seen: &[Vector2<f64>],
    out: &mut [f64],
) {
    let intrinsics = Intrinsics {
        width_px: 0,
        height_px: 0,
        fx: camera[0],
        fy: camera[1],
        ppx: camera[2],
        ppy: camera[3],
    };
    let distortion = Distortion {
        rk1: camera[4],
        rk2: camera[5],
        tp1: camera[6],
        tp2: camera[7],
        rk3: camera[8],
    };
    let placed = pose_from_params(pose);
    for (n, (point, seen)) in points.iter().zip(seen).enumerate() {
        // A corner behind the camera is as far off as a corner can be.
        let at = intrinsics
            .project(&distortion, &(placed * point))
            .unwrap_or(Vector2::new(1e6, 1e6));
        out[2 * n] = at.x - seen.x;
        out[2 * n + 1] = at.y - seen.y;
    }
}

/// A pose as six numbers: a rotation as an axis scaled by its angle, then a translation.
pub(crate) fn pose_params(pose: &Isometry3<f64>) -> DVector<f64> {
    let axis = pose.rotation.scaled_axis();
    let t = pose.translation.vector;
    DVector::from_vec(vec![axis.x, axis.y, axis.z, t.x, t.y, t.z])
}

/// Six numbers made a pose again.
pub(crate) fn pose_from_params(p: &[f64]) -> Isometry3<f64> {
    Isometry3::from_parts(
        Translation3::new(p[3], p[4], p[5]),
        UnitQuaternion::from_scaled_axis(Vector3::new(p[0], p[1], p[2])),
    )
}

/// The homography from the board's plane (x, y in millimetres) to `seen`, by the
/// direct linear transform with both sides normalised, as Hartley advises.
pub(crate) fn homography(points: &[Point3<f64>], seen: &[[f64; 2]]) -> Option<Matrix3<f64>> {
    let from: Vec<Vector2<f64>> = points.iter().map(|p| Vector2::new(p.x, p.y)).collect();
    let to: Vec<Vector2<f64>> = seen.iter().map(|p| Vector2::new(p[0], p[1])).collect();
    let (tf, from) = normalise(&from)?;
    let (tt, to) = normalise(&to)?;
    let mut a = DMatrix::zeros(2 * from.len(), 9);
    for (n, (p, q)) in from.iter().zip(&to).enumerate() {
        let (x, y, u, v) = (p.x, p.y, q.x, q.y);
        let r = 2 * n;
        a.row_mut(r)
            .copy_from_slice(&[x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y, -u]);
        a.row_mut(r + 1)
            .copy_from_slice(&[0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y, -v]);
    }
    let h = least_singular(&a)?;
    let h = Matrix3::new(h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7], h[8]);
    let h = tt.try_inverse()? * h * tf;
    let scale = h[(2, 2)];
    (scale.abs() > 1e-15).then(|| h / scale)
}

/// The unit vector that `a` shrinks most: the right singular vector of its least
/// singular value.
fn least_singular(a: &DMatrix<f64>) -> Option<DVector<f64>> {
    // AᵀA's eigenvector of least eigenvalue, which needs no full SVD of a tall matrix.
    let ata = a.transpose() * a;
    let eigen = nalgebra::SymmetricEigen::new(ata);
    let (least, _) = eigen
        .eigenvalues
        .iter()
        .enumerate()
        .min_by(|x, y| x.1.total_cmp(y.1))?;
    Some(eigen.eigenvectors.column(least).into_owned())
}

/// As [`least_singular`], by a full SVD, for a small matrix whose conditioning matters.
fn least_singular_svd(a: &DMatrix<f64>) -> Option<DVector<f64>> {
    let svd = a.clone().svd(false, true);
    let v_t = svd.v_t?;
    let (least, _) = svd
        .singular_values
        .iter()
        .enumerate()
        .min_by(|x, y| x.1.total_cmp(y.1))?;
    Some(v_t.row(least).transpose())
}

/// Points moved to centre on the origin and scaled to a mean distance of √2, and the
/// matrix that does it.
fn normalise(points: &[Vector2<f64>]) -> Option<(Matrix3<f64>, Vec<Vector2<f64>>)> {
    let n = points.len() as f64;
    let centre = points.iter().sum::<Vector2<f64>>() / n;
    let mean = points.iter().map(|p| (p - centre).norm()).sum::<f64>() / n;
    if mean <= 1e-12 {
        return None;
    }
    let s = std::f64::consts::SQRT_2 / mean;
    let t = Matrix3::new(s, 0.0, -s * centre.x, 0.0, s, -s * centre.y, 0.0, 0.0, 1.0);
    Some((t, points.iter().map(|p| (p - centre) * s).collect()))
}

/// The camera matrix from three or more homographies, with no skew: Zhang's closed
/// form, section 3.1, with the skew term held at zero by one more equation.
///
/// The pixels are first moved to centre on the picture and scaled to about one across:
/// in pixels, the six unknowns differ by a million times, which a 1280 × 720 camera's
/// pictures already push past what the arithmetic holds.
fn closed_form(
    homographies: &[Matrix3<f64>],
    width_px: u32,
    height_px: u32,
) -> Option<Matrix3<f64>> {
    let scale = f64::from(width_px.max(height_px).max(1));
    let (cx, cy) = (f64::from(width_px) / 2.0, f64::from(height_px) / 2.0);
    let normal = Matrix3::new(
        1.0 / scale,
        0.0,
        -cx / scale,
        0.0,
        1.0 / scale,
        -cy / scale,
        0.0,
        0.0,
        1.0,
    );
    let homographies: Vec<Matrix3<f64>> = homographies.iter().map(|h| normal * h).collect();
    let v = |h: &Matrix3<f64>, i: usize, j: usize| {
        let (hi, hj) = (h.column(i), h.column(j));
        [
            hi[0] * hj[0],
            hi[0] * hj[1] + hi[1] * hj[0],
            hi[1] * hj[1],
            hi[2] * hj[0] + hi[0] * hj[2],
            hi[2] * hj[1] + hi[1] * hj[2],
            hi[2] * hj[2],
        ]
    };
    let mut rows = Vec::new();
    for h in &homographies {
        // Scaled so each picture counts alike, whatever its homography's size.
        let h = h / h.norm();
        rows.push(v(&h, 0, 1));
        let a = v(&h, 0, 0);
        let b = v(&h, 1, 1);
        rows.push(std::array::from_fn(|k| a[k] - b[k]));
    }
    rows.push([0.0, 1.0, 0.0, 0.0, 0.0, 0.0]);
    let mut a = DMatrix::zeros(rows.len(), 6);
    for (r, row) in rows.iter().enumerate() {
        a.row_mut(r).copy_from_slice(row);
    }
    let mut b = least_singular_svd(&a)?;
    if b[0] < 0.0 {
        b = -b;
    }
    let (b11, b12, b22, b13, b23, b33) = (b[0], b[1], b[2], b[3], b[4], b[5]);
    let d = b11 * b22 - b12 * b12;
    if d.abs() < 1e-300 || b11 <= 0.0 {
        return None;
    }
    let v0 = (b12 * b13 - b11 * b23) / d;
    let lambda = b33 - (b13 * b13 + v0 * (b12 * b13 - b11 * b23)) / b11;
    let alpha = (lambda / b11).sqrt();
    let beta = (lambda * b11 / d).sqrt();
    let u0 = -b13 * alpha * alpha / lambda;
    let k = normal.try_inverse()? * Matrix3::new(alpha, 0.0, u0, 0.0, beta, v0, 0.0, 0.0, 1.0);
    let (alpha, beta) = (k[(0, 0)], k[(1, 1)]);
    k.iter()
        .all(|x| x.is_finite())
        .then_some(k)
        .filter(|_| alpha > 0.0 && beta > 0.0)
}

/// Where the board was, from its homography and the camera matrix, with the board in
/// front of the camera.
pub(crate) fn pose_from_homography(k: &Matrix3<f64>, h: &Matrix3<f64>) -> Isometry3<f64> {
    let kinv = k.try_inverse().unwrap_or_else(Matrix3::identity);
    let (h1, h2, h3) = (kinv * h.column(0), kinv * h.column(1), kinv * h.column(2));
    let mut scale = 1.0 / h1.norm().max(1e-300);
    if (h3 * scale).z < 0.0 {
        scale = -scale;
    }
    let r1 = h1 * scale;
    let r2 = h2 * scale;
    let t = h3 * scale;
    let r3 = r1.cross(&r2);
    let rotation = Rotation3::from_matrix(&Matrix3::from_columns(&[r1, r2, r3]));
    Isometry3::from_parts(
        Translation3::from(t),
        UnitQuaternion::from_rotation_matrix(&rotation),
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::synthetic::board_pose;

    pub(crate) const TRUE_CAMERA: Intrinsics = Intrinsics {
        width_px: 640,
        height_px: 480,
        fx: 612.5,
        fy: 608.0,
        ppx: 318.4,
        ppy: 243.7,
    };
    pub(crate) const TRUE_LENS: Distortion = Distortion {
        rk1: -0.21,
        rk2: 0.07,
        rk3: -0.012,
        tp1: 0.0011,
        tp2: -0.0007,
    };

    /// Board poses spread over the view and tilted every way, as a person takes them.
    pub(crate) fn poses(board: &Board) -> Vec<Isometry3<f64>> {
        let tilts = [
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
        ];
        tilts
            .iter()
            .map(|&(roll, pitch, yaw, shift, distance)| {
                board_pose(board, distance, roll, pitch, yaw, shift)
            })
            .collect()
    }

    /// Where the camera puts each corner, with noise of standard deviation `noise`
    /// pixels from a fixed sequence, so the test is the same every run.
    pub(crate) fn seen(
        board: &Board,
        camera: &Intrinsics,
        lens: &Distortion,
        pose: &Isometry3<f64>,
        noise: f64,
        seed: &mut u64,
    ) -> Vec<[f64; 2]> {
        board
            .points()
            .iter()
            .map(|p| {
                let q = camera.project(lens, &(pose * p)).unwrap_or_default();
                [q.x + noise * gaussian(seed), q.y + noise * gaussian(seed)]
            })
            .collect()
    }

    /// A standard normal number from a small linear congruential generator.
    pub(crate) fn gaussian(seed: &mut u64) -> f64 {
        let mut uniform = || {
            *seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((*seed >> 11) as f64 + 0.5) / (1u64 << 53) as f64
        };
        let (a, b) = (uniform(), uniform());
        (-2.0 * a.ln()).sqrt() * (std::f64::consts::TAU * b).cos()
    }

    /// How far, in pixels, the calibrated camera puts the corners of boards it was not
    /// calibrated with from where the true camera puts them, once each board is placed
    /// by its own picture: the error a calibration leaves in use.
    pub(crate) fn error_on_new_boards(board: &Board, found: &Calibration) -> f64 {
        let fresh = [
            board_pose(board, 500.0, 0.25, -0.2, 0.3, [-40.0, 25.0]),
            board_pose(board, 460.0, -0.3, 0.25, -0.4, [50.0, -30.0]),
            board_pose(board, 540.0, 0.0, 0.35, 0.9, [0.0, 0.0]),
        ];
        let mut residuals = Vec::new();
        for pose in &fresh {
            let mut seed = 0;
            let truth = seen(board, &TRUE_CAMERA, &TRUE_LENS, pose, 0.0, &mut seed);
            let placed =
                crate::place::board_in_camera(board, &found.intrinsics, &found.distortion, &truth)
                    .expect("the board is placed");
            for (p, t) in board.points().iter().zip(&truth) {
                let q = found
                    .intrinsics
                    .project(&found.distortion, &(placed * p))
                    .expect("in front");
                residuals.extend([q.x - t[0], q.y - t[1]]);
            }
        }
        errors(&residuals).0
    }

    #[test]
    fn calibrate_should_recover_a_camera_exactly_from_corners_without_noise() {
        let board = Board::new(9, 6, 25.0).unwrap();
        let mut seed = 1;
        let pictures: Vec<_> = poses(&board)
            .iter()
            .map(|pose| seen(&board, &TRUE_CAMERA, &TRUE_LENS, pose, 0.0, &mut seed))
            .collect();

        let found = calibrate(&board, &pictures, 640, 480).unwrap();

        let c = found.intrinsics;
        assert!((c.fx - TRUE_CAMERA.fx).abs() < 1e-6, "fx {}", c.fx);
        assert!((c.fy - TRUE_CAMERA.fy).abs() < 1e-6, "fy {}", c.fy);
        assert!((c.ppx - TRUE_CAMERA.ppx).abs() < 1e-6, "ppx {}", c.ppx);
        assert!((c.ppy - TRUE_CAMERA.ppy).abs() < 1e-6, "ppy {}", c.ppy);
        assert!((found.distortion.rk1 - TRUE_LENS.rk1).abs() < 1e-7);
        assert!((found.distortion.tp2 - TRUE_LENS.tp2).abs() < 1e-8);
        assert!(found.error_px < 1e-6, "error {}", found.error_px);
    }

    #[test]
    fn calibrate_should_recover_a_camera_within_its_stated_spread_from_noisy_corners() {
        let board = Board::new(9, 6, 25.0).unwrap();
        let mut seed = 7;
        // A tenth of a pixel, about what a good corner finder manages on a real camera.
        let pictures: Vec<_> = poses(&board)
            .iter()
            .map(|pose| seen(&board, &TRUE_CAMERA, &TRUE_LENS, pose, 0.1, &mut seed))
            .collect();

        let found = calibrate(&board, &pictures, 640, 480).unwrap();

        let (c, s) = (found.intrinsics, found.spread);
        // Within four standard deviations, and the deviations themselves small.
        for (name, got, truth, spread) in [
            ("fx", c.fx, TRUE_CAMERA.fx, s.fx),
            ("fy", c.fy, TRUE_CAMERA.fy, s.fy),
            ("ppx", c.ppx, TRUE_CAMERA.ppx, s.ppx),
            ("ppy", c.ppy, TRUE_CAMERA.ppy, s.ppy),
        ] {
            assert!(
                (got - truth).abs() < 4.0 * spread,
                "{name} {got} ± {spread}, truth {truth}"
            );
            assert!(spread < 1.0, "{name} spread {spread}");
        }
        assert!(
            (found.error_px - 0.1 * std::f64::consts::SQRT_2).abs() < 0.03,
            "error {}",
            found.error_px
        );
        let in_use = error_on_new_boards(&board, &found);
        assert!(in_use < 0.05, "corners of new boards put {in_use} px off");
        assert_eq!(found.pictures.len(), pictures.len());
    }

    #[test]
    fn calibrate_should_recover_the_camera_from_rendered_pictures_of_the_board() {
        let board = Board::new(9, 6, 25.0).unwrap();
        let lens = crate::synthetic::Lens::new(TRUE_CAMERA, TRUE_LENS, 3);
        let pictures: Vec<Vec<[f64; 2]>> = poses(&board)
            .iter()
            .map(|pose| {
                let grey = lens.picture(&board, pose);
                let view = crate::Gray {
                    width: 640,
                    height: 480,
                    pixels: &grey,
                };
                crate::find_corners(&view, &board).expect("the board is found")
            })
            .collect();

        let found = calibrate(&board, &pictures, 640, 480).unwrap();

        let c = found.intrinsics;
        assert!((c.fx - TRUE_CAMERA.fx).abs() < 1.5, "fx {}", c.fx);
        assert!((c.fy - TRUE_CAMERA.fy).abs() < 1.5, "fy {}", c.fy);
        assert!((c.ppx - TRUE_CAMERA.ppx).abs() < 1.5, "ppx {}", c.ppx);
        assert!((c.ppy - TRUE_CAMERA.ppy).abs() < 1.5, "ppy {}", c.ppy);
        assert!(found.error_px < 0.1, "error {}", found.error_px);
        let in_use = error_on_new_boards(&board, &found);
        assert!(in_use < 0.1, "corners of new boards put {in_use} px off");
    }

    #[test]
    fn calibrate_should_hold_rk3_at_zero_when_the_pictures_do_not_pin_it_down() {
        let board = Board::new(9, 6, 25.0).unwrap();
        let lens = Distortion {
            rk3: 0.0,
            ..TRUE_LENS
        };
        let mut seed = 21;
        // Only the middle of the picture: the board kept far away and near the centre.
        let pictures: Vec<_> = poses(&board)
            .iter()
            .map(|pose| {
                let mut far = *pose;
                far.translation.vector.z *= 1.6;
                seen(&board, &TRUE_CAMERA, &lens, &far, 0.2, &mut seed)
            })
            .collect();

        let found = calibrate(&board, &pictures, 640, 480).unwrap();

        assert_eq!(found.distortion.rk3, 0.0);
        assert_eq!(found.spread.rk3, 0.0);
        assert!((found.distortion.rk1 - lens.rk1).abs() < 5.0 * found.spread.rk1);
    }

    #[test]
    fn calibrate_should_say_where_the_board_was_in_each_picture() {
        let board = Board::new(9, 6, 25.0).unwrap();
        let mut seed = 3;
        let poses = poses(&board);
        let pictures: Vec<_> = poses
            .iter()
            .map(|pose| seen(&board, &TRUE_CAMERA, &TRUE_LENS, pose, 0.05, &mut seed))
            .collect();

        let found = calibrate(&board, &pictures, 640, 480).unwrap();

        for (fit, truth) in found.pictures.iter().zip(&poses) {
            let apart = (fit.board_in_camera.translation.vector - truth.translation.vector).norm();
            assert!(apart < 1.0, "the board was put {apart} mm away");
            assert!(fit.board_in_camera.rotation.angle_to(&truth.rotation) < 0.002);
        }
    }

    #[test]
    fn calibrate_should_refuse_too_few_pictures() {
        let board = Board::new(9, 6, 25.0).unwrap();
        let mut seed = 1;
        let pictures: Vec<_> = poses(&board)[..2]
            .iter()
            .map(|pose| seen(&board, &TRUE_CAMERA, &TRUE_LENS, pose, 0.0, &mut seed))
            .collect();
        assert!(matches!(
            calibrate(&board, &pictures, 640, 480),
            Err(CalibrationError::Pictures { .. })
        ));
    }

    #[test]
    fn calibrate_should_refuse_pictures_all_taken_square_on() {
        let board = Board::new(9, 6, 25.0).unwrap();
        let mut seed = 1;
        let pictures: Vec<_> = [[0.0, 0.0], [40.0, 20.0], [-40.0, -20.0]]
            .iter()
            .map(|&shift| {
                let pose = board_pose(&board, 500.0, 0.0, 0.0, 0.0, shift);
                seen(&board, &TRUE_CAMERA, &TRUE_LENS, &pose, 0.0, &mut seed)
            })
            .collect();
        assert!(calibrate(&board, &pictures, 640, 480).is_err());
    }

    #[test]
    fn homography_should_map_the_board_onto_a_pinholes_picture_exactly() {
        let board = Board::new(5, 4, 30.0).unwrap();
        let pose = board_pose(&board, 400.0, 0.2, 0.1, 0.3, [5.0, 5.0]);
        let mut seed = 0;
        let seen = seen(
            &board,
            &TRUE_CAMERA,
            &Distortion::default(),
            &pose,
            0.0,
            &mut seed,
        );
        let h = homography(&board.points(), &seen).unwrap();
        for (p, q) in board.points().iter().zip(&seen) {
            let m = h * Vector3::new(p.x, p.y, 1.0);
            assert!((m.x / m.z - q[0]).abs() < 1e-8 && (m.y / m.z - q[1]).abs() < 1e-8);
        }
    }
}
