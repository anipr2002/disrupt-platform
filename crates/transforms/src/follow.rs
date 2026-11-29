//! Foxglove's follow modes: how a 3D view's camera moves with the display frame. The
//! camera is set in a frame of its own, the view frame, whose place in the fixed frame each
//! mode gives; the camera's own orbit (distance, angles, offset) is then relative to it.

use crate::transform::{Transform, quaternion_from_rpy};

/// How the camera follows the display frame, as Foxglove's 3D panel offers
/// (`follow-pose`, `follow-heading`, `follow-position`, `follow-none`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Follow {
    /// The display frame's position and its roll, pitch and yaw.
    #[default]
    Pose,
    /// Its position and yaw, with roll and pitch removed, so the horizon stays level and
    /// the fixed frame's z axis stays up.
    Heading,
    /// Its position only, turned as the fixed frame is.
    Position,
    /// The view does not move.
    Off,
}

impl Follow {
    /// The view frame's place in the fixed frame, given the display frame's; `None` for
    /// [`Follow::Off`], where the view stays wherever it was.
    pub fn view(self, fixed_from_display: &Transform) -> Option<Transform> {
        let at = fixed_from_display.translation;
        match self {
            Follow::Pose => Some(*fixed_from_display),
            Follow::Heading => Some(Transform::new(
                at,
                quaternion_from_rpy([0.0, 0.0, heading(fixed_from_display.rotation)]),
            )),
            Follow::Position => Some(Transform::new(at, Transform::IDENTITY.rotation)),
            Follow::Off => None,
        }
    }

    /// [`view`](Self::view) as a column-major 4 × 4 matrix in single precision, as
    /// three.js's `Matrix4.fromArray` takes it.
    pub fn matrix(self, fixed_from_display: &Transform) -> Option<[f32; 16]> {
        self.view(fixed_from_display).map(|t| t.matrix_f32())
    }
}

/// The direction a turned frame's x axis points in its parent's x-y plane, in radians from
/// the parent's x axis towards its y axis. When the x axis points straight up or down, the
/// y axis's direction, a quarter turn back, stands in for it.
pub fn heading([x, y, z, w]: [f64; 4]) -> f64 {
    // The first column of the rotation matrix is where the x axis goes.
    let (xx, xy) = (1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + w * z));
    if xx * xx + xy * xy > 1e-12 {
        return xy.atan2(xx);
    }
    // The second column is where the y axis goes.
    let (yx, yy) = (2.0 * (x * y - w * z), 1.0 - 2.0 * (x * x + z * z));
    (-yx).atan2(yy)
}

#[cfg(test)]
mod tests {
    use std::f64::consts::FRAC_PI_2;

    use super::*;

    fn close(a: &[f64], b: &[f64]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
    }

    fn display() -> Transform {
        Transform::from_rpy([1.0, 2.0, 3.0], [0.3, -0.2, 1.1])
    }

    #[test]
    fn pose_should_follow_every_turn() {
        assert_eq!(Follow::Pose.view(&display()), Some(display()));
    }

    #[test]
    fn heading_should_keep_the_yaw_and_level_the_horizon() {
        let view = Follow::Heading.view(&display()).unwrap_or_default();

        assert_eq!(view.translation, [1.0, 2.0, 3.0]);
        // The view's z axis is the fixed frame's.
        assert!(close(&view.apply([0.0, 0.0, 1.0]), &[1.0, 2.0, 4.0]));
        // Its x axis points where the display frame's does, seen from above.
        let ahead = display().apply([1.0, 0.0, 0.0]);
        let level = view.apply([1.0, 0.0, 0.0]);
        let (a, b) = (
            (ahead[1] - 2.0).atan2(ahead[0] - 1.0),
            (level[1] - 2.0).atan2(level[0] - 1.0),
        );
        assert!((a - b).abs() < 1e-9, "{a} {b}");
    }

    #[test]
    fn heading_should_be_the_yaw_for_a_frame_turned_about_z_alone() {
        let q = quaternion_from_rpy([0.0, 0.0, 2.5]);

        assert!((heading(q) - 2.5).abs() < 1e-12);
    }

    #[test]
    fn heading_should_use_the_y_axis_when_the_x_axis_points_up() {
        // Pitched a quarter turn nose up, after a yaw of 0.4: the y axis still points 0.4
        // plus a quarter turn round.
        let q = quaternion_from_rpy([0.0, -FRAC_PI_2, 0.4]);

        assert!((heading(q) - 0.4).abs() < 1e-6, "{}", heading(q));
    }

    #[test]
    fn position_should_follow_the_position_only() {
        let view = Follow::Position.view(&display());

        assert_eq!(
            view,
            Some(Transform::new([1.0, 2.0, 3.0], [0.0, 0.0, 0.0, 1.0]))
        );
    }

    #[test]
    fn off_should_leave_the_view_where_it_was() {
        assert_eq!(Follow::Off.view(&display()), None);
    }

    #[test]
    fn matrix_should_be_the_view_in_single_precision() {
        let m = Follow::Position.matrix(&display()).unwrap_or_default();

        assert_eq!(&m[12..], &[1.0, 2.0, 3.0, 1.0]);
        assert_eq!(m[0], 1.0);
    }
}
