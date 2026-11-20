//! Finding a checkerboard's inner corners in a grey picture, in the board's order.
//!
//! Corners are found by `calib-targets-chessboard`, which runs the ChESS corner
//! detector, refines each corner to a fraction of a pixel and labels them by row and
//! column, refusing any label it cannot prove. Its labels start at whichever corner is
//! top left in the picture; this module turns them into the board's own (see
//! [`crate::board`]): x and y the right way round for a board seen from its printed
//! face, and the origin beside the dark corner square. A board that looks the same
//! turned half round (see [`Board::looks_the_same_turned`]) keeps one of its two
//! readings, which intrinsics do not mind.

use calib_targets_chessboard::{
    ChessboardDetector, ChessboardParams, GrayImageView, default_chess_config, detect_corners,
};
use nalgebra::Vector2;

use crate::board::Board;

/// A grey picture, one byte a pixel, row by row.
#[derive(Debug, Clone, Copy)]
pub struct Gray<'a> {
    /// Its width in pixels.
    pub width: usize,
    /// Its height in pixels.
    pub height: usize,
    /// `width × height` bytes.
    pub pixels: &'a [u8],
}

impl Gray<'_> {
    /// The mean grey of the 3 × 3 pixels round `at`, or `None` when they are not all
    /// in the picture.
    fn around(&self, at: Vector2<f64>) -> Option<f64> {
        let (u, v) = (at.x.round(), at.y.round());
        if u < 1.0 || v < 1.0 || u + 1.0 >= self.width as f64 || v + 1.0 >= self.height as f64 {
            return None;
        }
        let (u, v) = (u as usize, v as usize);
        let mut sum = 0.0;
        for y in v - 1..=v + 1 {
            for x in u - 1..=u + 1 {
                sum += f64::from(self.pixels[y * self.width + x]);
            }
        }
        Some(sum / 9.0)
    }
}

/// The board's inner corners in `picture`, in pixels, in the order of
/// [`Board::points`], or `None` when not every one of them is found.
#[must_use]
pub fn find_corners(picture: &Gray<'_>, board: &Board) -> Option<Vec<[f64; 2]>> {
    if picture.pixels.len() != picture.width * picture.height {
        return None;
    }
    let view = GrayImageView {
        width: picture.width,
        height: picture.height,
        data: picture.pixels,
    };
    let found = detect_corners(&view, &default_chess_config());
    // The same sweep of settings the crate's own `detect_chessboard_best` tries, kept
    // to the first that finds the whole board.
    for params in ChessboardParams::sweep_default() {
        let Ok(detector) = ChessboardDetector::new(params) else {
            continue;
        };
        for detection in detector.detect_all(&found) {
            let labelled: Vec<(i64, i64, Vector2<f64>)> = detection
                .corners
                .iter()
                .map(|c| {
                    (
                        i64::from(c.grid.u),
                        i64::from(c.grid.v),
                        Vector2::new(f64::from(c.position.x), f64::from(c.position.y)),
                    )
                })
                .collect();
            if let Some(corners) = in_board_order(&labelled, board, picture) {
                return Some(refine(picture, board, corners));
            }
        }
    }
    None
}

/// The corners moved to where the picture's edges cross, as OpenCV's `cornerSubPix`
/// does: at a corner, every gradient nearby is square to the line from the corner to
/// where it is taken, so the corner is the point that best makes it so. The corner
/// finder's own refinement left corners up to half a pixel out on sharp pictures; this
/// leaves them within about a seventh, a few hundredths on average. Each window is sized by how far its neighbours are,
/// so it never reaches the next corner.
fn refine(picture: &Gray<'_>, board: &Board, corners: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    let cols = board.columns as usize;
    let at = |c: usize, r: usize| Vector2::new(corners[r * cols + c][0], corners[r * cols + c][1]);
    let mut refined = Vec::with_capacity(corners.len());
    for row in 0..board.rows as usize {
        for column in 0..cols {
            let here = at(column, row);
            let mut nearest = f64::INFINITY;
            for (dc, dr) in [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)] {
                let (c, r) = (column as i64 + dc, row as i64 + dr);
                if c >= 0 && r >= 0 && (c as usize) < cols && (r as usize) < board.rows as usize {
                    nearest = nearest.min((at(c as usize, r as usize) - here).norm());
                }
            }
            let half = (0.4 * nearest).clamp(2.0, 12.0);
            let moved = refine_one(picture, here, half).unwrap_or(here);
            refined.push([moved.x, moved.y]);
        }
    }
    refined
}

/// One corner, refined within a window `half` pixels each way; `None` when the window
/// leaves the picture or holds no edges.
fn refine_one(picture: &Gray<'_>, start: Vector2<f64>, half: f64) -> Option<Vector2<f64>> {
    let (w, h) = (picture.width as i64, picture.height as i64);
    let pixel = |x: i64, y: i64| f64::from(picture.pixels[(y * w + x) as usize]);
    let reach = half.ceil() as i64;
    let sigma = half / 1.5;
    let mut q = start;
    for _ in 0..20 {
        let (cx, cy) = (q.x.round() as i64, q.y.round() as i64);
        if cx - reach - 1 < 0 || cy - reach - 1 < 0 || cx + reach + 1 >= w || cy + reach + 1 >= h {
            return None;
        }
        let mut a = nalgebra::Matrix2::zeros();
        let mut b = Vector2::zeros();
        for y in cy - reach..=cy + reach {
            for x in cx - reach..=cx + reach {
                let p = Vector2::new(x as f64, y as f64);
                let d = p - q;
                if d.x.abs() > half || d.y.abs() > half {
                    continue;
                }
                // Gradients right at the corner point every way, so they are left out.
                let weight = (-(d.norm_squared()) / (2.0 * sigma * sigma)).exp()
                    * (1.0 - (-(d.norm_squared()) / 1.0).exp());
                // Sobel's, which smooth across each edge as well as along it: a picture
                // as sharp as a pixel otherwise leaves the corner a tenth of one out.
                let g = Vector2::new(
                    (pixel(x + 1, y - 1) + 2.0 * pixel(x + 1, y) + pixel(x + 1, y + 1)
                        - pixel(x - 1, y - 1)
                        - 2.0 * pixel(x - 1, y)
                        - pixel(x - 1, y + 1))
                        / 8.0,
                    (pixel(x - 1, y + 1) + 2.0 * pixel(x, y + 1) + pixel(x + 1, y + 1)
                        - pixel(x - 1, y - 1)
                        - 2.0 * pixel(x, y - 1)
                        - pixel(x + 1, y - 1))
                        / 8.0,
                );
                let gg = g * g.transpose() * weight;
                a += gg;
                b += gg * p;
            }
        }
        let next = a.try_inverse().map(|inverse| inverse * b)?;
        let step = (next - q).norm();
        // A corner that wanders off its window was not a corner of this board.
        if (next - start).norm() > half {
            return None;
        }
        q = next;
        if step < 1e-3 {
            break;
        }
    }
    Some(q)
}

/// Corners labelled `(i, j)` from any corner, put in the board's order, or `None` when
/// they are not the whole board.
fn in_board_order(
    labelled: &[(i64, i64, Vector2<f64>)],
    board: &Board,
    picture: &Gray<'_>,
) -> Option<Vec<[f64; 2]>> {
    if labelled.len() != board.count() {
        return None;
    }
    let i0 = labelled.iter().map(|c| c.0).min()?;
    let j0 = labelled.iter().map(|c| c.1).min()?;
    let ni = labelled.iter().map(|c| c.0).max()? - i0 + 1;
    let nj = labelled.iter().map(|c| c.1).max()? - j0 + 1;
    let (cols, rows) = (i64::from(board.columns), i64::from(board.rows));
    let mut first = None;
    for swap in [false, true] {
        let (na, nb) = if swap { (nj, ni) } else { (ni, nj) };
        if (na, nb) != (cols, rows) {
            continue;
        }
        for (flip_a, flip_b) in [(false, false), (true, true), (true, false), (false, true)] {
            let mut ordered = vec![None; board.count()];
            for &(i, j, at) in labelled {
                let (a, b) = if swap {
                    (j - j0, i - i0)
                } else {
                    (i - i0, j - j0)
                };
                let column = if flip_a { cols - 1 - a } else { a };
                let row = if flip_b { rows - 1 - b } else { b };
                let slot = ordered.get_mut((row * cols + column) as usize)?;
                if slot.is_some() {
                    return None;
                }
                *slot = Some(at);
            }
            let ordered: Option<Vec<Vector2<f64>>> = ordered.into_iter().collect();
            let ordered = ordered?;
            let origin = ordered[0];
            let x = ordered[1] - origin;
            let y = ordered[cols as usize] - origin;
            // Seen from its printed face, z comes toward the camera, so x turns to y
            // anticlockwise on screen: with the picture's y down, x × y is negative.
            if x.x * y.y - x.y * y.x >= 0.0 {
                continue;
            }
            let corners = ordered.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>();
            // Square (0, 0) is dark and square (1, 0) beside it paper.
            let dark = picture.around(origin + 0.5 * (x + y));
            let light = picture.around(origin + 1.5 * x + 0.5 * y);
            match (dark, light) {
                (Some(dark), Some(light)) if dark < light => return Some(corners),
                _ => {
                    first.get_or_insert(corners);
                }
            }
        }
    }
    // Neither reading has the dark square at its origin, which only a board that looks
    // the same turned half round, or a picture too blurred to tell, gives.
    if board.looks_the_same_turned() {
        first
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Distortion, Intrinsics};
    use crate::synthetic::{Lens, board_pose};

    fn lens(distortion: Distortion) -> Lens {
        Lens::new(
            Intrinsics {
                width_px: 640,
                height_px: 480,
                fx: 560.0,
                fy: 555.0,
                ppx: 322.0,
                ppy: 236.0,
            },
            distortion,
        )
    }

    fn worst_error(found: &[[f64; 2]], truth: &[[f64; 2]]) -> f64 {
        found
            .iter()
            .zip(truth)
            .map(|(a, b)| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt())
            .fold(0.0, f64::max)
    }

    #[test]
    fn find_corners_should_find_every_corner_of_a_board_within_a_fifth_of_a_pixel() {
        let board = Board::new(9, 6, 25.0).unwrap();
        let lens = lens(Distortion::default());
        let pose = board_pose(&board, 450.0, 0.2, -0.3, 0.1, [10.0, -5.0]);
        let picture = lens.picture(&board, &pose);
        let gray = Gray {
            width: 640,
            height: 480,
            pixels: &picture,
        };

        let found = find_corners(&gray, &board).expect("the board is found");

        let worst = worst_error(&found, &lens.corners(&board, &pose));
        assert!(worst < 0.2, "a corner was {worst} px from where it is");
    }

    #[test]
    fn find_corners_should_find_a_board_square_to_the_picture_within_a_fifth_of_a_pixel() {
        // Edges along the picture's axes are where a renderer's own sampling shows.
        let board = Board::new(9, 6, 25.0).unwrap();
        let lens = lens(Distortion::default());
        let pose = board_pose(&board, 600.0, 0.0, 0.0, 0.0, [0.0, 0.0]);
        let picture = lens.picture(&board, &pose);
        let gray = Gray {
            width: 640,
            height: 480,
            pixels: &picture,
        };

        let found = find_corners(&gray, &board).expect("the board is found");

        let worst = worst_error(&found, &lens.corners(&board, &pose));
        assert!(worst < 0.2, "a corner was {worst} px from where it is");
    }

    #[test]
    fn find_corners_should_put_the_origin_beside_the_dark_square_when_the_board_is_upside_down() {
        let board = Board::new(9, 6, 25.0).unwrap();
        let lens = lens(Distortion::default());
        // Turned half round in the picture: the origin is at the bottom right.
        let pose = board_pose(
            &board,
            450.0,
            0.1,
            0.1,
            std::f64::consts::PI + 0.2,
            [0.0, 0.0],
        );
        let picture = lens.picture(&board, &pose);
        let gray = Gray {
            width: 640,
            height: 480,
            pixels: &picture,
        };

        let found = find_corners(&gray, &board).expect("the board is found");

        let worst = worst_error(&found, &lens.corners(&board, &pose));
        assert!(worst < 0.2, "a corner was {worst} px from where it is");
    }

    #[test]
    fn find_corners_should_find_a_board_through_a_wide_lens() {
        let board = Board::new(9, 6, 25.0).unwrap();
        let lens = lens(Distortion {
            rk1: -0.3,
            rk2: 0.1,
            rk3: 0.0,
            tp1: 0.001,
            tp2: -0.001,
        });
        let pose = board_pose(&board, 330.0, -0.25, 0.35, -0.2, [40.0, 30.0]);
        let picture = lens.picture(&board, &pose);
        let gray = Gray {
            width: 640,
            height: 480,
            pixels: &picture,
        };

        let found = find_corners(&gray, &board).expect("the board is found");

        let worst = worst_error(&found, &lens.corners(&board, &pose));
        assert!(worst < 0.2, "a corner was {worst} px from where it is");
    }

    #[test]
    fn find_corners_should_find_nothing_when_part_of_the_board_is_out_of_the_picture() {
        let board = Board::new(9, 6, 25.0).unwrap();
        let lens = lens(Distortion::default());
        let pose = board_pose(&board, 450.0, 0.0, 0.0, 0.0, [230.0, 0.0]);
        let picture = lens.picture(&board, &pose);
        let gray = Gray {
            width: 640,
            height: 480,
            pixels: &picture,
        };

        assert!(find_corners(&gray, &board).is_none());
    }

    #[test]
    fn find_corners_should_find_nothing_in_a_blank_picture() {
        let picture = vec![128u8; 640 * 480];
        let gray = Gray {
            width: 640,
            height: 480,
            pixels: &picture,
        };
        assert!(find_corners(&gray, &Board::new(9, 6, 25.0).unwrap()).is_none());
    }
}
