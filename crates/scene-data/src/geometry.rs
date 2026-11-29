//! Poses within one message's frame: composing a primitive's pose with its parent's, and
//! the turns that point a shape along a line. Nothing here moves anything between frames.

use disrupt_clouds::Pose;

/// A quaternion, `x`, `y`, `z`, `w`.
pub(crate) type Quat = [f64; 4];

/// The unturned quaternion.
pub(crate) const IDENTITY: Quat = [0.0, 0.0, 0.0, 1.0];

/// `q` of length 1. A quaternion of length 0 (or not finite) is taken as unturned, as
/// RViz takes an uninitialised one.
pub(crate) fn normalise(q: Quat) -> Quat {
    let length = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if !(length.is_finite() && length > 0.0) {
        return IDENTITY;
    }
    q.map(|c| c / length)
}

/// The turn `a` then `b` in `a`'s frame: `a × b`.
pub(crate) fn multiply(a: Quat, b: Quat) -> Quat {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

/// `v` turned by the unit quaternion `q`.
pub(crate) fn rotate(q: Quat, v: [f64; 3]) -> [f64; 3] {
    let [x, y, z, w] = q;
    // t = 2 q.xyz × v; v' = v + w t + q.xyz × t
    let t = [
        2.0 * (y * v[2] - z * v[1]),
        2.0 * (z * v[0] - x * v[2]),
        2.0 * (x * v[1] - y * v[0]),
    ];
    [
        v[0] + w * t[0] + (y * t[2] - z * t[1]),
        v[1] + w * t[1] + (z * t[0] - x * t[2]),
        v[2] + w * t[2] + (x * t[1] - y * t[0]),
    ]
}

/// A pose whose quaternion has length 1.
pub(crate) fn unit(pose: &Pose) -> Pose {
    Pose {
        position: pose.position,
        orientation: normalise(pose.orientation),
    }
}

/// A point given in `pose`'s frame, in the frame `pose` is in. `pose` must be [`unit`].
pub(crate) fn apply(pose: &Pose, point: [f64; 3]) -> [f64; 3] {
    let turned = rotate(pose.orientation, point);
    [
        pose.position[0] + turned[0],
        pose.position[1] + turned[1],
        pose.position[2] + turned[2],
    ]
}

/// `child`, given in `parent`'s frame, in the frame `parent` is in. Both must be [`unit`].
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "for grids and poses, which are not drawn yet")
)]
pub(crate) fn compose(parent: &Pose, child: &Pose) -> Pose {
    Pose {
        position: apply(parent, child.position),
        orientation: multiply(parent.orientation, child.orientation),
    }
}

/// The shortest turn taking the direction +z to the unit vector `to`.
pub(crate) fn from_z(to: [f64; 3]) -> Quat {
    // The half-way vector trick: q = (z × to, 1 + z·to), normalised.
    let w = 1.0 + to[2];
    if w < 1e-12 {
        // Straight down: half a turn about x.
        return [1.0, 0.0, 0.0, 0.0];
    }
    normalise([-to[1], to[0], 0.0, w])
}

/// A quarter turn about y, taking +z to +x: how a cylinder along z is laid along x.
pub(crate) const Z_TO_X: Quat = [
    0.0,
    std::f64::consts::FRAC_1_SQRT_2,
    0.0,
    std::f64::consts::FRAC_1_SQRT_2,
];

/// A quarter turn about x, taking +z to +y.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "for grids and poses, which are not drawn yet")
)]
pub(crate) const Z_TO_Y: Quat = [
    -std::f64::consts::FRAC_1_SQRT_2,
    0.0,
    0.0,
    std::f64::consts::FRAC_1_SQRT_2,
];

/// Three numbers as `f32`.
pub(crate) fn f32x3(v: [f64; 3]) -> [f32; 3] {
    v.map(|c| c as f32)
}

/// Four numbers as `f32`.
pub(crate) fn f32x4(v: [f64; 4]) -> [f32; 4] {
    v.map(|c| c as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f64; 3], b: [f64; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-12)
    }

    fn about_z(degrees: f64) -> Quat {
        let half = degrees.to_radians() / 2.0;
        [0.0, 0.0, half.sin(), half.cos()]
    }

    #[test]
    fn rotate_should_turn_x_to_y_by_a_quarter_turn_about_z() {
        assert!(close(
            rotate(about_z(90.0), [1.0, 0.0, 0.0]),
            [0.0, 1.0, 0.0]
        ));
    }

    #[test]
    fn multiply_should_add_turns_about_one_axis() {
        let q = multiply(about_z(30.0), about_z(60.0));

        assert!(close(rotate(q, [1.0, 0.0, 0.0]), [0.0, 1.0, 0.0]));
    }

    #[test]
    fn normalise_should_take_a_zero_quaternion_as_unturned() {
        assert_eq!(normalise([0.0; 4]), IDENTITY);
    }

    #[test]
    fn compose_should_turn_then_move() {
        let parent = Pose {
            position: [1.0, 0.0, 0.0],
            orientation: about_z(90.0),
        };
        let child = Pose {
            position: [1.0, 0.0, 0.0],
            orientation: IDENTITY,
        };

        assert!(close(compose(&parent, &child).position, [1.0, 1.0, 0.0]));
    }

    #[test]
    fn from_z_should_point_z_along_the_direction() {
        for to in [
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.0, 0.0, -1.0],
            [0.6, 0.0, 0.8],
        ] {
            assert!(close(rotate(from_z(to), [0.0, 0.0, 1.0]), to), "{to:?}");
        }
    }

    #[test]
    fn z_to_x_and_z_to_y_should_lay_z_along_those_axes() {
        assert!(close(rotate(Z_TO_X, [0.0, 0.0, 1.0]), [1.0, 0.0, 0.0]));
        assert!(close(rotate(Z_TO_Y, [0.0, 0.0, 1.0]), [0.0, 1.0, 0.0]));
    }
}
