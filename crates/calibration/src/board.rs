//! The checkerboard a camera is calibrated against, and the frame it defines.
//!
//! A board is counted by its inner corners, where four squares meet, as OpenCV and
//! Viam's own calibration script count it: a board of 10 × 7 squares has 9 × 6 inner
//! corners. Its frame has its origin at the inner corner beside a dark corner
//! square, x along the side with `columns` corners, y along the side with `rows`, and
//! z = x × y coming out of the printed face, so a board lying face up on a table has
//! z up. Square (a, b), between corners (a, b) and (a + 1, b + 1), is dark when
//! a + b is even, counting the outermost squares as −1.

use nalgebra::Point3;

use crate::CalibrationError;

/// A checkerboard of known size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Board {
    /// Inner corners along the board's x axis.
    pub columns: u32,
    /// Inner corners along the board's y axis.
    pub rows: u32,
    /// The side of one square, in millimetres.
    pub square_mm: f64,
}

/// The fewest inner corners a side may have: fewer and the grid is too small to tell
/// a board from a pattern in the background.
pub const FEWEST_CORNERS: u32 = 3;
/// The most a side may have, far past any printed board.
pub const MOST_CORNERS: u32 = 64;

impl Board {
    /// A board with `columns` × `rows` inner corners and squares `square_mm` across.
    ///
    /// # Errors
    ///
    /// [`CalibrationError::Board`] when a side has fewer than 3 or more than 64 inner
    /// corners, or the square is not a positive size.
    pub fn new(columns: u32, rows: u32, square_mm: f64) -> Result<Self, CalibrationError> {
        let sides = FEWEST_CORNERS..=MOST_CORNERS;
        if !sides.contains(&columns) || !sides.contains(&rows) {
            return Err(CalibrationError::Board {
                what: format!(
                    "a board needs {FEWEST_CORNERS} to {MOST_CORNERS} inner corners each way, not {columns} × {rows}"
                ),
            });
        }
        if !(square_mm.is_finite() && square_mm > 0.0) {
            return Err(CalibrationError::Board {
                what: "a board's squares need a size above zero".to_owned(),
            });
        }
        Ok(Self {
            columns,
            rows,
            square_mm,
        })
    }

    /// How many inner corners it has.
    #[must_use]
    pub fn count(&self) -> usize {
        self.columns as usize * self.rows as usize
    }

    /// Where each inner corner is in the board's frame, row by row from the origin.
    /// Every list of corners in this crate is in this order.
    #[must_use]
    pub fn points(&self) -> Vec<Point3<f64>> {
        let mut points = Vec::with_capacity(self.count());
        for row in 0..self.rows {
            for column in 0..self.columns {
                points.push(Point3::new(
                    f64::from(column) * self.square_mm,
                    f64::from(row) * self.square_mm,
                    0.0,
                ));
            }
        }
        points
    }

    /// Whether the board looks the same turned half round, as one whose two counts are
    /// both odd or both even does: its corners then cannot say which way round it is,
    /// which a camera's intrinsics do not need and its place does.
    #[must_use]
    pub fn looks_the_same_turned(&self) -> bool {
        (self.columns + self.rows).is_multiple_of(2)
    }

    /// Whether square (a, b) is dark, counting the outermost squares as −1.
    #[must_use]
    pub fn is_dark(a: i64, b: i64) -> bool {
        (a + b).rem_euclid(2) == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_should_refuse_a_board_too_small_to_tell_from_the_background() {
        assert!(matches!(
            Board::new(2, 6, 25.0),
            Err(CalibrationError::Board { .. })
        ));
        assert!(matches!(
            Board::new(9, 6, 0.0),
            Err(CalibrationError::Board { .. })
        ));
    }

    #[test]
    fn points_should_run_row_by_row_from_the_origin() {
        let board = Board::new(3, 4, 10.0).unwrap();
        let points = board.points();
        assert_eq!(points.len(), 12);
        assert_eq!(points[1], Point3::new(10.0, 0.0, 0.0));
        assert_eq!(points[3], Point3::new(0.0, 10.0, 0.0));
        assert_eq!(points[11], Point3::new(20.0, 30.0, 0.0));
    }

    #[test]
    fn looks_the_same_turned_should_hold_when_both_counts_are_odd_or_both_even() {
        assert!(Board::new(8, 6, 25.0).unwrap().looks_the_same_turned());
        assert!(Board::new(7, 5, 25.0).unwrap().looks_the_same_turned());
        assert!(!Board::new(9, 6, 25.0).unwrap().looks_the_same_turned());
    }

    #[test]
    fn is_dark_should_make_the_squares_either_side_of_the_origin_dark() {
        assert!(Board::is_dark(-1, -1));
        assert!(Board::is_dark(0, 0));
        assert!(!Board::is_dark(0, -1));
        assert!(!Board::is_dark(1, 0));
    }
}
