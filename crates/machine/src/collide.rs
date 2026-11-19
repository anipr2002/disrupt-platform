//! Whether two of viam's shapes touch: boxes, balls and capsules, each placed in the
//! world.
//!
//! viam-server's planner counts two shapes as colliding when they are closer than a
//! hundred-millionth of a millimetre. Here they touch when within [`TOUCHING`], which is
//! as close as arithmetic on placements composed from a machine's frames can be trusted.
//! Meshes and point clouds are not checked: their shapes are not kept.

use crate::frames::{Placement, Shape};

/// How close two shapes must come to touch, in millimetres.
pub(crate) const TOUCHING: f64 = 1e-6;

/// A shape reduced to what distances are measured on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Solid {
    /// Every point within `radius` of the segment from `a` to `b`: a capsule, or a ball
    /// when the two ends are the same point.
    Swept {
        a: [f64; 3],
        b: [f64; 3],
        radius: f64,
    },
    /// A box: its centre, its three axes in the world, and half its size along each.
    Cuboid {
        center: [f64; 3],
        axes: [[f64; 3]; 3],
        half: [f64; 3],
    },
}

/// The solid a shape placed at `at` fills, or `None` for a mesh or a point cloud.
pub(crate) fn solid(shape: &Shape, at: Placement) -> Option<Solid> {
    let center = at.point();
    match shape {
        Shape::Sphere { radius } => Some(Solid::Swept {
            a: center,
            b: center,
            radius: *radius,
        }),
        Shape::Capsule { radius, length } => {
            // Viam's length runs end to end, the rounded ends included.
            let reach = (length / 2.0 - radius).max(0.0);
            let along = at.rotation.rotate([0.0, 0.0, reach]);
            Some(Solid::Swept {
                a: sub(center, along),
                b: add(center, along),
                radius: *radius,
            })
        }
        Shape::Box { x, y, z } => Some(Solid::Cuboid {
            center,
            axes: [
                at.rotation.rotate([1.0, 0.0, 0.0]),
                at.rotation.rotate([0.0, 1.0, 0.0]),
                at.rotation.rotate([0.0, 0.0, 1.0]),
            ],
            half: [x / 2.0, y / 2.0, z / 2.0],
        }),
        Shape::Mesh { .. } | Shape::Points => None,
    }
}

/// Whether `a` and `b` touch or overlap.
pub(crate) fn touch(a: &Solid, b: &Solid) -> bool {
    match (a, b) {
        (
            Solid::Swept {
                a: a0,
                b: a1,
                radius: ra,
            },
            Solid::Swept {
                a: b0,
                b: b1,
                radius: rb,
            },
        ) => segment_to_segment(*a0, *a1, *b0, *b1) <= ra + rb + TOUCHING,
        (Solid::Swept { a, b, radius }, Solid::Cuboid { center, axes, half })
        | (Solid::Cuboid { center, axes, half }, Solid::Swept { a, b, radius }) => {
            segment_to_cuboid(*a, *b, *center, axes, *half) <= radius + TOUCHING
        }
        (
            Solid::Cuboid {
                center: ca,
                axes: aa,
                half: ha,
            },
            Solid::Cuboid {
                center: cb,
                axes: ab,
                half: hb,
            },
        ) => cuboids_overlap(*ca, aa, *ha, *cb, ab, *hb),
    }
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(a: [f64; 3], k: f64) -> [f64; 3] {
    [a[0] * k, a[1] * k, a[2] * k]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn length(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

/// The least distance between the segments `p0`–`p1` and `q0`–`q1`, either of which
/// may be a single point. Ericson, *Real-Time Collision Detection*, 5.1.9.
fn segment_to_segment(p0: [f64; 3], p1: [f64; 3], q0: [f64; 3], q1: [f64; 3]) -> f64 {
    const TINY: f64 = 1e-12;
    let d1 = sub(p1, p0);
    let d2 = sub(q1, q0);
    let r = sub(p0, q0);
    let a = dot(d1, d1);
    let e = dot(d2, d2);
    let f = dot(d2, r);
    let (s, t) = if a <= TINY && e <= TINY {
        (0.0, 0.0)
    } else if a <= TINY {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = dot(d1, r);
        if e <= TINY {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = dot(d1, d2);
            let denom = a * e - b * b;
            let mut s = if denom > TINY {
                ((b * f - c * e) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let mut t = (b * s + f) / e;
            if t < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            }
            (s, t)
        }
    };
    length(sub(add(p0, scale(d1, s)), add(q0, scale(d2, t))))
}

/// The distance from `point`, given in a box's own axes, to the box.
fn point_to_box(point: [f64; 3], half: [f64; 3]) -> f64 {
    let outside = |i: usize| (point[i].abs() - half[i]).max(0.0);
    length([outside(0), outside(1), outside(2)])
}

/// The least distance between the segment `a`–`b` and a box.
fn segment_to_cuboid(
    a: [f64; 3],
    b: [f64; 3],
    center: [f64; 3],
    axes: &[[f64; 3]; 3],
    half: [f64; 3],
) -> f64 {
    let local = |p: [f64; 3]| {
        let d = sub(p, center);
        [dot(d, axes[0]), dot(d, axes[1]), dot(d, axes[2])]
    };
    let (la, lb) = (local(a), local(b));
    let at = |t: f64| point_to_box(add(la, scale(sub(lb, la), t)), half);
    // Distance to a convex shape is convex along a line, so a golden-section search
    // finds its least value; sixty steps narrow a segment of a metre below a nanometre.
    let golden = (5.0_f64.sqrt() - 1.0) / 2.0;
    let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
    let mut x1 = hi - golden * (hi - lo);
    let mut x2 = lo + golden * (hi - lo);
    let (mut f1, mut f2) = (at(x1), at(x2));
    for _ in 0..60 {
        if f1 <= f2 {
            hi = x2;
            x2 = x1;
            f2 = f1;
            x1 = hi - golden * (hi - lo);
            f1 = at(x1);
        } else {
            lo = x1;
            x1 = x2;
            f1 = f2;
            x2 = lo + golden * (hi - lo);
            f2 = at(x2);
        }
    }
    at(0.0).min(at(1.0)).min(f1).min(f2)
}

/// Whether two boxes overlap or touch: no axis separates them (the separating axis
/// test, over each box's three axes and the nine crossings of one with the other).
fn cuboids_overlap(
    ca: [f64; 3],
    aa: &[[f64; 3]; 3],
    ha: [f64; 3],
    cb: [f64; 3],
    ab: &[[f64; 3]; 3],
    hb: [f64; 3],
) -> bool {
    let between = sub(cb, ca);
    let reach = |axes: &[[f64; 3]; 3], half: [f64; 3], axis: [f64; 3]| {
        (0..3)
            .map(|i| half[i] * dot(axes[i], axis).abs())
            .sum::<f64>()
    };
    let separates = |axis: [f64; 3]| {
        let size = length(axis);
        // Two axes that are parallel cross in nothing, which separates nothing.
        if size < 1e-9 {
            return false;
        }
        let axis = scale(axis, 1.0 / size);
        dot(between, axis).abs() > reach(aa, ha, axis) + reach(ab, hb, axis) + TOUCHING
    };
    let mut axes: Vec<[f64; 3]> = aa.iter().chain(ab.iter()).copied().collect();
    for a in aa {
        for b in ab {
            axes.push(cross(*a, *b));
        }
    }
    !axes.into_iter().any(separates)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frames::Rotation;

    fn at(x: f64, y: f64, z: f64) -> Placement {
        Placement {
            x,
            y,
            z,
            rotation: Rotation::NONE,
        }
    }

    fn turned(p: Placement, axis: [f64; 3], degrees: f64) -> Placement {
        Placement {
            rotation: Rotation::from_axis_angle(axis[0], axis[1], axis[2], degrees),
            ..p
        }
    }

    fn ball(radius: f64, p: Placement) -> Solid {
        solid(&Shape::Sphere { radius }, p).unwrap()
    }

    fn cube(size: f64, p: Placement) -> Solid {
        solid(
            &Shape::Box {
                x: size,
                y: size,
                z: size,
            },
            p,
        )
        .unwrap()
    }

    fn capsule(radius: f64, length: f64, p: Placement) -> Solid {
        solid(&Shape::Capsule { radius, length }, p).unwrap()
    }

    #[test]
    fn balls_should_touch_when_closer_than_their_radii() {
        assert!(touch(
            &ball(10.0, at(0.0, 0.0, 0.0)),
            &ball(10.0, at(19.0, 0.0, 0.0))
        ));
    }

    #[test]
    fn balls_should_not_touch_when_further_than_their_radii() {
        assert!(!touch(
            &ball(10.0, at(0.0, 0.0, 0.0)),
            &ball(10.0, at(21.0, 0.0, 0.0))
        ));
    }

    #[test]
    fn a_capsule_should_reach_along_its_own_z_axis() {
        // 100 mm end to end with a 10 mm radius: its segment reaches 40 mm each way.
        let upright = capsule(10.0, 100.0, at(0.0, 0.0, 0.0));
        assert!(touch(&upright, &ball(5.0, at(0.0, 0.0, 54.0))));
        assert!(!touch(&upright, &ball(5.0, at(0.0, 0.0, 56.0))));
    }

    #[test]
    fn a_turned_capsule_should_reach_where_it_is_turned_to() {
        let lying = capsule(
            10.0,
            100.0,
            turned(at(0.0, 0.0, 0.0), [0.0, 1.0, 0.0], 90.0),
        );
        assert!(touch(&lying, &ball(5.0, at(54.0, 0.0, 0.0))));
        assert!(!touch(&lying, &ball(5.0, at(0.0, 0.0, 16.0))));
    }

    #[test]
    fn crossing_capsules_should_touch() {
        let along_x = capsule(5.0, 200.0, turned(at(0.0, 0.0, 0.0), [0.0, 1.0, 0.0], 90.0));
        let along_y = capsule(5.0, 200.0, turned(at(0.0, 0.0, 9.0), [1.0, 0.0, 0.0], 90.0));
        assert!(touch(&along_x, &along_y));
    }

    #[test]
    fn parallel_capsules_apart_should_not_touch() {
        let one = capsule(5.0, 200.0, at(0.0, 0.0, 0.0));
        let other = capsule(5.0, 200.0, at(11.0, 0.0, 0.0));
        assert!(!touch(&one, &other));
    }

    #[test]
    fn a_ball_should_touch_a_box_near_its_corner_only_within_its_radius() {
        let box_ = cube(100.0, at(0.0, 0.0, 0.0));
        // The corner is at (50, 50, 50); a ball 10 mm from it along the diagonal.
        let off = 10.0 / 3.0_f64.sqrt();
        assert!(touch(
            &ball(10.5, at(50.0 + off, 50.0 + off, 50.0 + off)),
            &box_
        ));
        assert!(!touch(
            &ball(9.5, at(50.0 + off, 50.0 + off, 50.0 + off)),
            &box_
        ));
    }

    #[test]
    fn a_capsule_passing_through_a_box_should_touch_it() {
        let box_ = cube(100.0, at(0.0, 0.0, 0.0));
        let through = capsule(1.0, 400.0, turned(at(0.0, 0.0, 0.0), [0.0, 1.0, 0.0], 90.0));
        assert!(touch(&through, &box_));
    }

    #[test]
    fn a_capsule_beside_a_turned_box_should_not_touch_it() {
        // A cube turned 45° about z reaches 70.7 mm along x.
        let box_ = cube(100.0, turned(at(0.0, 0.0, 0.0), [0.0, 0.0, 1.0], 45.0));
        let beside = capsule(5.0, 300.0, at(77.0, 0.0, 0.0));
        assert!(!touch(&beside, &box_));
        let closer = capsule(5.0, 300.0, at(75.0, 0.0, 0.0));
        assert!(touch(&closer, &box_));
    }

    #[test]
    fn boxes_should_touch_face_to_face() {
        assert!(touch(
            &cube(100.0, at(0.0, 0.0, 0.0)),
            &cube(100.0, at(100.0, 0.0, 0.0))
        ));
    }

    #[test]
    fn boxes_apart_should_not_touch() {
        assert!(!touch(
            &cube(100.0, at(0.0, 0.0, 0.0)),
            &cube(100.0, at(100.1, 0.0, 0.0))
        ));
    }

    #[test]
    fn a_turned_box_should_reach_as_far_as_its_corner() {
        // A cube turned 45° about z reaches 70.7 mm along x.
        let turned_cube = cube(100.0, turned(at(0.0, 0.0, 0.0), [0.0, 0.0, 1.0], 45.0));
        assert!(touch(&turned_cube, &cube(100.0, at(120.0, 0.0, 0.0))));
        assert!(!touch(&turned_cube, &cube(100.0, at(121.5, 0.0, 0.0))));
    }

    #[test]
    fn a_mesh_should_have_no_solid() {
        let mesh = Shape::Mesh {
            content_type: "model/stl".to_owned(),
        };
        assert_eq!(solid(&mesh, at(0.0, 0.0, 0.0)), None);
    }
}
