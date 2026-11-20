//! The camera model Viam's configuration describes: a pinhole with Brown–Conrady
//! distortion, as RDK's `rimage/transform` and OpenCV write it.
//!
//! A point in the camera's frame (x right, y down, z out along the optical axis, in
//! millimetres) is divided by its depth, distorted, then scaled and shifted into
//! pixels. Pixel centres are at whole numbers: the top left pixel's centre is (0, 0).

use nalgebra::{Point3, Vector2};

/// A camera's intrinsic parameters, as Viam's `intrinsic_parameters` holds them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Intrinsics {
    /// The picture's width, in pixels.
    pub width_px: u32,
    /// The picture's height, in pixels.
    pub height_px: u32,
    /// Focal length along x, in pixels.
    pub fx: f64,
    /// Focal length along y, in pixels.
    pub fy: f64,
    /// Where the optical axis meets the picture, along x, in pixels.
    pub ppx: f64,
    /// Where the optical axis meets the picture, along y, in pixels.
    pub ppy: f64,
}

/// Brown–Conrady distortion, as Viam's `distortion_parameters` holds it: three radial
/// terms and two tangential ones. All zero is a perfect pinhole.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Distortion {
    /// Radial, times r².
    pub rk1: f64,
    /// Radial, times r⁴.
    pub rk2: f64,
    /// Radial, times r⁶.
    pub rk3: f64,
    /// Tangential, the first.
    pub tp1: f64,
    /// Tangential, the second.
    pub tp2: f64,
}

impl Distortion {
    /// Where a point at `(x, y)` on the plane one millimetre in front of the camera
    /// lands once the lens has bent it, as RDK's `BrownConrady.Transform` does.
    #[must_use]
    pub fn distort(&self, x: f64, y: f64) -> Vector2<f64> {
        let r2 = x * x + y * y;
        let radial = 1.0 + r2 * (self.rk1 + r2 * (self.rk2 + r2 * self.rk3));
        Vector2::new(
            x * radial + 2.0 * self.tp1 * x * y + self.tp2 * (r2 + 2.0 * x * x),
            y * radial + 2.0 * self.tp2 * x * y + self.tp1 * (r2 + 2.0 * y * y),
        )
    }

    /// The inverse of [`Distortion::distort`], found by iterating as OpenCV's
    /// `undistortPoints` does. Exact enough for any lens a calibration would accept;
    /// a lens bent so far that the iteration diverges gives a point that is not finite.
    #[must_use]
    pub fn undistort(&self, xd: f64, yd: f64) -> Vector2<f64> {
        let (mut x, mut y) = (xd, yd);
        for _ in 0..30 {
            let r2 = x * x + y * y;
            let radial = 1.0 + r2 * (self.rk1 + r2 * (self.rk2 + r2 * self.rk3));
            let dx = 2.0 * self.tp1 * x * y + self.tp2 * (r2 + 2.0 * x * x);
            let dy = self.tp1 * (r2 + 2.0 * y * y) + 2.0 * self.tp2 * x * y;
            x = (xd - dx) / radial;
            y = (yd - dy) / radial;
        }
        Vector2::new(x, y)
    }
}

impl Intrinsics {
    /// Where a point in the camera's frame lands in the picture, in pixels; `None` for a
    /// point at or behind the camera.
    #[must_use]
    pub fn project(&self, distortion: &Distortion, point: &Point3<f64>) -> Option<Vector2<f64>> {
        if point.z <= 0.0 {
            return None;
        }
        let bent = distortion.distort(point.x / point.z, point.y / point.z);
        Some(Vector2::new(
            self.fx * bent.x + self.ppx,
            self.fy * bent.y + self.ppy,
        ))
    }

    /// The direction a pixel looks along, as a point on the plane one millimetre in
    /// front of the camera, with the lens's bending taken out.
    #[must_use]
    pub fn ray(&self, distortion: &Distortion, pixel: Vector2<f64>) -> Vector2<f64> {
        distortion.undistort(
            (pixel.x - self.ppx) / self.fx,
            (pixel.y - self.ppy) / self.fy,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LENS: Distortion = Distortion {
        rk1: -0.28,
        rk2: 0.09,
        rk3: -0.01,
        tp1: 0.0012,
        tp2: -0.0008,
    };

    #[test]
    fn undistort_should_undo_distort_across_a_wide_lens() {
        for &(x, y) in &[(0.0, 0.0), (0.3, -0.2), (-0.55, 0.4), (0.6, 0.45)] {
            let bent = LENS.distort(x, y);
            let back = LENS.undistort(bent.x, bent.y);
            assert!(
                (back.x - x).abs() < 1e-9 && (back.y - y).abs() < 1e-9,
                "{x},{y} -> {back}"
            );
        }
    }

    #[test]
    fn distort_should_match_rdks_formula_for_the_tangential_terms() {
        // RDK: tanDistX = 2·p1·x·y + p2·(r² + 2x²); tanDistY = 2·p2·x·y + p1·(r² + 2y²).
        let lens = Distortion {
            tp1: 0.01,
            tp2: 0.02,
            ..Distortion::default()
        };
        let (x, y) = (0.3, 0.2);
        let r2 = x * x + y * y;
        let bent = lens.distort(x, y);
        assert!((bent.x - (x + 2.0 * 0.01 * x * y + 0.02 * (r2 + 2.0 * x * x))).abs() < 1e-15);
        assert!((bent.y - (y + 2.0 * 0.02 * x * y + 0.01 * (r2 + 2.0 * y * y))).abs() < 1e-15);
    }

    #[test]
    fn project_should_refuse_a_point_behind_the_camera() {
        let intrinsics = Intrinsics {
            width_px: 640,
            height_px: 480,
            fx: 600.0,
            fy: 600.0,
            ppx: 320.0,
            ppy: 240.0,
        };
        assert!(
            intrinsics
                .project(&LENS, &Point3::new(0.0, 0.0, -1.0))
                .is_none()
        );
        let centre = intrinsics.project(&LENS, &Point3::new(0.0, 0.0, 500.0));
        assert_eq!(centre, Some(Vector2::new(320.0, 240.0)));
    }
}
