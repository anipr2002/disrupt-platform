//! Rigid transforms: a rotation followed by a translation, composed, inverted, interpolated
//! and written out as matrices, with the arithmetic tf2 uses, so that a lookup here and a
//! lookup in tf2 agree to the last few bits.

/// A rigid transform from a child frame to its parent: a point given in the child frame is
/// rotated by [`rotation`](Self::rotation), then moved by [`translation`](Self::translation),
/// to give the same point in the parent frame. Metres, and a unit quaternion.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    /// Where the child frame's origin is in the parent frame: x, y, z.
    pub translation: [f64; 3],
    /// How the child frame is turned in the parent frame, as a unit quaternion: x, y, z, w.
    pub rotation: [f64; 4],
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform {
    /// The transform that moves nothing.
    pub const IDENTITY: Transform = Transform {
        translation: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
    };

    /// A transform from a translation and a quaternion (x, y, z, w), taken as given.
    pub const fn new(translation: [f64; 3], rotation: [f64; 4]) -> Self {
        Self {
            translation,
            rotation,
        }
    }

    /// A transform from a translation and roll, pitch and yaw about the parent's fixed x, y and
    /// z axes, applied in that order, as URDF and ROS write them. The quaternion is the one
    /// urdfdom computes (`Rotation::setFromRPY`).
    pub fn from_rpy(translation: [f64; 3], rpy: [f64; 3]) -> Self {
        Self {
            translation,
            rotation: quaternion_from_rpy(rpy),
        }
    }

    /// `self` after `inner`: the transform to `self`'s parent from the child of `inner`, where
    /// `inner`'s parent is `self`'s child. `parent_from_mid.then(mid_from_child)` reads as the
    /// usual `parent_T_child = parent_T_mid * mid_T_child`.
    #[must_use]
    pub fn then(&self, inner: &Transform) -> Transform {
        Transform {
            translation: add(
                quat_rotate(self.rotation, inner.translation),
                self.translation,
            ),
            rotation: quat_mul(self.rotation, inner.rotation),
        }
    }

    /// The transform that undoes this one.
    #[must_use]
    pub fn inverse(&self) -> Transform {
        let rotation = conjugate(self.rotation);
        Transform {
            translation: quat_rotate(rotation, neg(self.translation)),
            rotation,
        }
    }

    /// A point given in the child frame, in the parent frame.
    pub fn apply(&self, point: [f64; 3]) -> [f64; 3] {
        add(quat_rotate(self.rotation, point), self.translation)
    }

    /// The transform `ratio` of the way from `self` to `other`, as tf2 interpolates between
    /// two stamps: the translation linearly, the rotation by spherical interpolation along the
    /// shorter way round.
    #[must_use]
    pub fn interpolate(&self, other: &Transform, ratio: f64) -> Transform {
        let s = 1.0 - ratio;
        Transform {
            translation: [
                s * self.translation[0] + ratio * other.translation[0],
                s * self.translation[1] + ratio * other.translation[1],
                s * self.translation[2] + ratio * other.translation[2],
            ],
            rotation: slerp(self.rotation, other.rotation, ratio),
        }
    }

    /// The transform as a 4 × 4 matrix in column-major order, as three.js's
    /// `Matrix4.fromArray` and WebGL take one.
    pub fn matrix(&self) -> [f64; 16] {
        let [x, y, z, w] = self.rotation;
        let [tx, ty, tz] = self.translation;
        let (x2, y2, z2) = (x + x, y + y, z + z);
        let (xx, xy, xz) = (x * x2, x * y2, x * z2);
        let (yy, yz, zz) = (y * y2, y * z2, z * z2);
        let (wx, wy, wz) = (w * x2, w * y2, w * z2);
        [
            1.0 - (yy + zz),
            xy + wz,
            xz - wy,
            0.0,
            xy - wz,
            1.0 - (xx + zz),
            yz + wx,
            0.0,
            xz + wy,
            yz - wx,
            1.0 - (xx + yy),
            0.0,
            tx,
            ty,
            tz,
            1.0,
        ]
    }

    /// [`matrix`](Self::matrix) in single precision, as a GPU takes it.
    pub fn matrix_f32(&self) -> [f32; 16] {
        self.matrix().map(|v| v as f32)
    }

    /// Whether every number is finite.
    pub fn is_finite(&self) -> bool {
        self.translation.iter().all(|v| v.is_finite())
            && self.rotation.iter().all(|v| v.is_finite())
    }

    /// Roll, pitch and yaw (radians) of the rotation: about x, then y, then z, all fixed. At
    /// pitch ±90° only the difference or sum of roll and yaw is defined; roll is then zero.
    pub fn rpy(&self) -> [f64; 3] {
        let [x, y, z, w] = self.rotation;
        let sin_pitch = (2.0 * (w * y - z * x)).clamp(-1.0, 1.0);
        let pitch = sin_pitch.asin();
        if sin_pitch.abs() > 1.0 - 1e-12 {
            // Gimbal lock: put all of the turn about z into yaw.
            let yaw = 2.0 * x.atan2(w) * -sin_pitch.signum();
            return [0.0, pitch, wrap_angle(yaw)];
        }
        let roll = (2.0 * (w * x + y * z)).atan2(1.0 - 2.0 * (x * x + y * y));
        let yaw = (2.0 * (w * z + x * y)).atan2(1.0 - 2.0 * (y * y + z * z));
        [roll, pitch, yaw]
    }
}

fn wrap_angle(a: f64) -> f64 {
    let wrapped = (a + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU);
    wrapped - std::f64::consts::PI
}

/// The quaternion (x, y, z, w) for roll, pitch and yaw about fixed x, y and z, computed as
/// urdfdom does, normalised.
pub fn quaternion_from_rpy([roll, pitch, yaw]: [f64; 3]) -> [f64; 4] {
    let (phi, the, psi) = (roll / 2.0, pitch / 2.0, yaw / 2.0);
    let (sp, cp) = phi.sin_cos();
    let (st, ct) = the.sin_cos();
    let (ss, cs) = psi.sin_cos();
    let q = [
        sp * ct * cs - cp * st * ss,
        cp * st * cs + sp * ct * ss,
        cp * ct * ss - sp * st * cs,
        cp * ct * cs + sp * st * ss,
    ];
    normalize(q).unwrap_or([0.0, 0.0, 0.0, 1.0])
}

/// The quaternion scaled to unit length, or `None` if it has no length or holds a number that
/// is not finite. Scaled first, so a quaternion of huge but finite numbers keeps its turn.
pub fn normalize(q: [f64; 4]) -> Option<[f64; 4]> {
    let largest = q.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    if largest == 0.0 || !largest.is_finite() || q.iter().any(|v| v.is_nan()) {
        return None;
    }
    let scaled = q.map(|v| v / largest);
    let norm = scaled.iter().map(|v| v * v).sum::<f64>().sqrt();
    Some(scaled.map(|v| v / norm))
}

/// The Hamilton product `a * b`: the turn `b`, then the turn `a` about the axes `b` left.
pub fn quat_mul(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by + ay * bw + az * bx - ax * bz,
        aw * bz + az * bw + ax * by - ay * bx,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

/// `v` turned by the unit quaternion `q`.
pub fn quat_rotate(q: [f64; 4], v: [f64; 3]) -> [f64; 3] {
    // v + 2w(u × v) + 2u × (u × v), with u the quaternion's vector part.
    let [qx, qy, qz, qw] = q;
    let [vx, vy, vz] = v;
    let tx = 2.0 * (qy * vz - qz * vy);
    let ty = 2.0 * (qz * vx - qx * vz);
    let tz = 2.0 * (qx * vy - qy * vx);
    [
        vx + qw * tx + (qy * tz - qz * ty),
        vy + qw * ty + (qz * tx - qx * tz),
        vz + qw * tz + (qx * ty - qy * tx),
    ]
}

/// tf2's spherical interpolation (`tf2::slerp`), along the shorter way round.
pub fn slerp(a: [f64; 4], b: [f64; 4], t: f64) -> [f64; 4] {
    let dot = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
    let lengths = (length2(a) * length2(b)).sqrt();
    let theta = (dot.abs() / lengths).clamp(-1.0, 1.0).acos();
    if theta == 0.0 {
        return a;
    }
    let d = 1.0 / theta.sin();
    let s0 = ((1.0 - t) * theta).sin();
    let s1 = (t * theta).sin();
    let sign = if dot < 0.0 { -1.0 } else { 1.0 };
    [
        (a[0] * s0 + sign * b[0] * s1) * d,
        (a[1] * s0 + sign * b[1] * s1) * d,
        (a[2] * s0 + sign * b[2] * s1) * d,
        (a[3] * s0 + sign * b[3] * s1) * d,
    ]
}

fn length2(q: [f64; 4]) -> f64 {
    q.iter().map(|v| v * v).sum()
}

fn conjugate([x, y, z, w]: [f64; 4]) -> [f64; 4] {
    [-x, -y, -z, w]
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn neg(a: [f64; 3]) -> [f64; 3] {
    [-a[0], -a[1], -a[2]]
}

#[cfg(test)]
mod tests {
    use std::f64::consts::{FRAC_PI_2, PI};

    use proptest::prelude::*;

    use super::*;

    fn close(a: &[f64], b: &[f64]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
    }

    /// Two quaternions turn the same way when they are equal or opposite.
    fn same_turn(a: [f64; 4], b: [f64; 4]) -> bool {
        close(&a, &b) || close(&a, &b.map(|v| -v))
    }

    fn quaternion() -> impl Strategy<Value = [f64; 4]> {
        prop::array::uniform4(-1.0f64..1.0).prop_filter_map("has a length", normalize)
    }

    fn transform() -> impl Strategy<Value = Transform> {
        (prop::array::uniform3(-10.0f64..10.0), quaternion())
            .prop_map(|(t, q)| Transform::new(t, q))
    }

    #[test]
    fn from_rpy_should_turn_about_fixed_axes_roll_first() {
        // A quarter turn of roll, then a quarter of yaw: y goes to z (roll), z stays z under
        // yaw, so y lands on z; x goes to y under the yaw alone.
        let t = Transform::from_rpy([0.0; 3], [FRAC_PI_2, 0.0, FRAC_PI_2]);

        assert!(close(&t.apply([0.0, 1.0, 0.0]), &[0.0, 0.0, 1.0]));
        assert!(close(&t.apply([1.0, 0.0, 0.0]), &[0.0, 1.0, 0.0]));
    }

    #[test]
    fn quaternion_from_rpy_should_match_urdfdom_for_a_known_turn() {
        // urdfdom's setFromRPY for (0.1, -0.2, 0.3), evaluated in Python.
        let q = quaternion_from_rpy([0.1, -0.2, 0.3]);

        assert!(close(
            &q,
            &[
                0.064_071_347_706_071_17,
                -0.091_157_549_342_990_72,
                0.153_439_302_024_222_6,
                0.981_856_172_866_081
            ]
        ));
    }

    #[test]
    fn then_should_apply_the_inner_transform_first() {
        let outer = Transform::new([1.0, 0.0, 0.0], quaternion_from_rpy([0.0, 0.0, FRAC_PI_2]));
        let inner = Transform::new([0.0, 2.0, 0.0], [0.0, 0.0, 0.0, 1.0]);

        let composed = outer.then(&inner);

        // The inner origin is at (0, 2, 0) in the middle frame; turned a quarter about z that
        // is (-2, 0, 0), then moved by (1, 0, 0).
        assert!(close(&composed.translation, &[-1.0, 0.0, 0.0]));
    }

    #[test]
    fn rpy_should_give_back_the_angles_a_transform_was_made_from() {
        let rpy = [0.3, -0.4, 2.5];

        let back = Transform::from_rpy([0.0; 3], rpy).rpy();

        assert!(close(&back, &rpy), "{back:?}");
    }

    #[test]
    fn rpy_should_put_the_turn_in_yaw_at_gimbal_lock() {
        let t = Transform::from_rpy([0.0; 3], [0.0, FRAC_PI_2, 0.7]);

        let [roll, pitch, yaw] = t.rpy();

        assert_eq!(roll, 0.0);
        assert!((pitch - FRAC_PI_2).abs() < 1e-6);
        // The same turn, read back as the angles say.
        let again = Transform::from_rpy([0.0; 3], [roll, pitch, yaw]);
        assert!(same_turn(again.rotation, t.rotation), "{yaw}");
    }

    #[test]
    fn normalize_should_refuse_a_quaternion_with_no_length() {
        assert_eq!(normalize([0.0; 4]), None);
    }

    #[test]
    fn normalize_should_refuse_a_quaternion_holding_nan() {
        assert_eq!(normalize([f64::NAN, 0.0, 0.0, 1.0]), None);
    }

    #[test]
    fn normalize_should_keep_the_turn_of_huge_numbers() {
        let q = normalize([0.0, 0.0, 1e300, 1e300]).unwrap_or_default();

        assert!(close(&q, &[0.0, 0.0, 0.5f64.sqrt(), 0.5f64.sqrt()]));
    }

    #[test]
    fn slerp_should_take_the_shorter_way_round() {
        // A turn of 170° about z and one of -170° (written with w < 0, the long way): halfway
        // along the short way is 180°, not 0°.
        let a = quaternion_from_rpy([0.0, 0.0, 170f64.to_radians()]);
        let b = quaternion_from_rpy([0.0, 0.0, -170f64.to_radians()]);

        let half = slerp(a, b, 0.5);

        assert!(
            same_turn(half, quaternion_from_rpy([0.0, 0.0, PI])),
            "{half:?}"
        );
    }

    #[test]
    fn slerp_should_return_the_first_when_both_are_the_same() {
        let a = quaternion_from_rpy([0.1, 0.2, 0.3]);

        assert_eq!(slerp(a, a, 0.7), a);
    }

    #[test]
    fn matrix_should_place_points_as_apply_does() {
        let t = Transform::new([1.0, -2.0, 3.0], quaternion_from_rpy([0.4, -0.5, 0.6]));
        let p = [0.3, 0.7, -1.1];

        let m = t.matrix();
        let by_matrix = [
            m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
            m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
            m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
        ];

        assert!(close(&by_matrix, &t.apply(p)));
        assert_eq!(&m[3..4], &[0.0]);
        assert_eq!(m[15], 1.0);
    }

    #[test]
    fn interpolate_should_be_the_first_at_zero_and_the_second_at_one() {
        let a = Transform::new([0.0, 0.0, 0.0], quaternion_from_rpy([0.0, 0.0, 0.2]));
        let b = Transform::new([2.0, 4.0, -2.0], quaternion_from_rpy([0.0, 0.0, 1.2]));

        assert!(close(&a.interpolate(&b, 0.0).translation, &a.translation));
        assert!(same_turn(a.interpolate(&b, 1.0).rotation, b.rotation));
        assert!(close(
            &a.interpolate(&b, 0.25).translation,
            &[0.5, 1.0, -0.5]
        ));
        assert!(same_turn(
            a.interpolate(&b, 0.25).rotation,
            quaternion_from_rpy([0.0, 0.0, 0.45])
        ));
    }

    proptest! {
        #[test]
        fn inverse_should_undo_a_transform(t in transform(), p in prop::array::uniform3(-5.0f64..5.0)) {
            let back = t.inverse().apply(t.apply(p));
            prop_assert!(close(&back, &p), "{back:?} {p:?}");
        }

        #[test]
        fn then_should_apply_like_applying_each_in_turn(
            a in transform(), b in transform(), p in prop::array::uniform3(-5.0f64..5.0)
        ) {
            let composed = a.then(&b).apply(p);
            let in_turn = a.apply(b.apply(p));
            prop_assert!(close(&composed, &in_turn), "{composed:?} {in_turn:?}");
        }
    }
}
