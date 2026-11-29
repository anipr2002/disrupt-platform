//! Laser scans: `sensor_msgs/LaserScan` and `foxglove.LaserScan`, as points in the
//! scan's plane.
//!
//! Where each rule comes from:
//!
//! - A ray's angle is `angle_min + i × angle_increment`, worked out in `f64`, as
//!   laser_geometry's `projectLaser` works it out. Foxglove's panel divides the span from
//!   `angle_min` to `angle_max` evenly instead, which is the same for any scan whose
//!   numbers agree. `foxglove.LaserScan` has no increment, so its rays divide
//!   `start_angle` to `end_angle` evenly, as Foxglove divides them; a scan of one ray is
//!   drawn at `start_angle`, where Foxglove's division by zero draws nothing.
//! - A ray is drawn when its range is finite and from `range_min` to `range_max`, both
//!   included, as Foxglove's shader keeps it. laser_geometry also leaves out a range equal
//!   to `range_max`, which many drivers send for no return; Foxglove draws it, and so does
//!   this. `foxglove.LaserScan` has no limits.
//! - Colour by `intensity` (Foxglove's default for scans) or by `range`, Foxglove's only two
//!   choices; a ray without an intensity has 0, and intensities that are neither none nor
//!   one a ray are refused, as Foxglove refuses them. Packed and separate-field colours
//!   are not offered for scans, as in Foxglove.

use disrupt_clouds::{Pose, Time};
use disrupt_decode::Value;

use crate::drawing::{PointColours, PointField, Points};
use crate::points::{ColourBy, PointOptions, finite_range};
use crate::read::{field, floats, header, number, pose, text, time};
use crate::thin::thin;
use crate::{Drawing, Group, SceneError};

/// The two fields a scan's points can be coloured by.
const FIELDS: [&str; 2] = ["range", "intensity"];

/// One scan, read.
struct Scan {
    frame_id: String,
    stamp: Time,
    pose: Pose,
    angle_min: f64,
    increment: f64,
    range_min: f64,
    range_max: f64,
    ranges: Vec<f32>,
    intensities: Vec<f32>,
}

/// Draws a `sensor_msgs/LaserScan`.
pub fn laser_scan(message: &Value, options: &PointOptions) -> Result<Drawing, SceneError> {
    let (frame_id, stamp) = header(message)?;
    draw(
        Scan {
            frame_id: frame_id.to_string(),
            stamp,
            pose: Pose::default(),
            angle_min: number(message, "angle_min")?,
            increment: number(message, "angle_increment")?,
            range_min: number(message, "range_min")?,
            range_max: number(message, "range_max")?,
            ranges: floats(message, "ranges")?,
            intensities: floats(message, "intensities")?,
        },
        options,
    )
}

/// Draws a `foxglove.LaserScan`.
pub fn foxglove_laser_scan(message: &Value, options: &PointOptions) -> Result<Drawing, SceneError> {
    let ranges = floats(message, "ranges")?;
    let start = number(message, "start_angle")?;
    let end = number(message, "end_angle")?;
    let increment = if ranges.len() > 1 {
        (end - start) / (ranges.len() - 1) as f64
    } else {
        0.0
    };
    draw(
        Scan {
            frame_id: text(message, "frame_id")?.to_string(),
            stamp: time(field(message, "timestamp"), "timestamp")?,
            pose: pose(field(message, "pose"))?,
            angle_min: start,
            increment,
            range_min: f64::NEG_INFINITY,
            range_max: f64::INFINITY,
            ranges,
            intensities: floats(message, "intensities")?,
        },
        options,
    )
}

fn draw(scan: Scan, options: &PointOptions) -> Result<Drawing, SceneError> {
    let mut problems = Vec::new();
    if !scan.intensities.is_empty() && scan.intensities.len() != scan.ranges.len() {
        return Err(SceneError::Invalid(format!(
            "the scan has {} intensities for {} ranges",
            scan.intensities.len(),
            scan.ranges.len()
        )));
    }
    let by_range = match &options.colour {
        ColourBy::Flat => None,
        ColourBy::Auto => Some(false),
        ColourBy::Value(name) if name == "intensity" => Some(false),
        ColourBy::Value(name) if name == "range" => Some(true),
        other => {
            problems.push(format!(
                "a scan is coloured by `range` or `intensity`, not {other:?}: coloured by `intensity`"
            ));
            Some(false)
        }
    };

    let mut positions = Vec::with_capacity(scan.ranges.len() * 3);
    let mut rays = Vec::with_capacity(scan.ranges.len());
    for (i, &range) in scan.ranges.iter().enumerate() {
        let r = f64::from(range);
        if !(r.is_finite() && r >= scan.range_min && r <= scan.range_max) {
            continue;
        }
        let angle = scan.angle_min + i as f64 * scan.increment;
        let p = [(r * angle.cos()) as f32, (r * angle.sin()) as f32, 0.0];
        if p.iter().all(|v| v.is_finite()) {
            positions.extend_from_slice(&p);
            rays.push(i);
        }
    }
    let of = rays.len();
    let thinned = thin(&positions, options.budget);
    if let Some(kept) = &thinned.kept {
        positions = kept
            .iter()
            .flat_map(|&k| {
                let k = k as usize * 3;
                [positions[k], positions[k + 1], positions[k + 2]]
            })
            .collect();
        rays = kept.iter().map(|&k| rays[k as usize]).collect();
    }

    let (colours, colour_field) = match by_range {
        None => (PointColours::Flat, String::new()),
        Some(by_range) => {
            let values: Vec<f32> = rays
                .iter()
                .map(|&i| {
                    if by_range {
                        scan.ranges[i]
                    } else {
                        scan.intensities.get(i).copied().unwrap_or(0.0)
                    }
                })
                .collect();
            let (min, max) = finite_range(&values);
            let name = if by_range { "range" } else { "intensity" };
            (PointColours::Values { values, min, max }, name.to_string())
        }
    };

    let mut group = Group::new(scan.frame_id, scan.stamp);
    group.pose = scan.pose;
    group.points.push(Points {
        owner: 0,
        positions,
        colours,
        colour_field,
        fields: FIELDS
            .iter()
            .map(|name| PointField {
                name: (*name).to_string(),
                numeric_type: 7,
            })
            .collect(),
        of,
        not_finite: scan.ranges.iter().filter(|r| !r.is_finite()).count(),
        voxel_m: thinned.voxel_m,
        size: 0.0,
    });
    Ok(Drawing {
        groups: vec![group],
        problems,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{STAMP, captured, sdk};

    fn close(a: &[f32], b: &[f32]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6)
    }

    /// Where the fixture's rays inside the limits land: ranges 1, 2, 8, 3, 7.5 and 4 at
    /// −0.5 + i × 0.25 rad for i = 0, 1, 3, 6, 7, 8.
    fn expected() -> Vec<f32> {
        [(1.0, 0), (2.0, 1), (8.0, 3), (3.0, 6), (7.5, 7), (4.0, 8)]
            .iter()
            .flat_map(|&(r, i): &(f64, i32)| {
                let angle = -0.5 + f64::from(i) * 0.25;
                [(r * angle.cos()) as f32, (r * angle.sin()) as f32, 0.0]
            })
            .collect()
    }

    fn only(drawing: &Drawing) -> &Points {
        &drawing.groups[0].points[0]
    }

    #[test]
    fn laser_scan_should_draw_each_range_inside_its_limits_at_its_angle_ros2() {
        let drawing = laser_scan(&captured("ros2/scan")[0], &PointOptions::default()).unwrap();

        assert!(
            close(&only(&drawing).positions, &expected()),
            "{:?}",
            only(&drawing).positions
        );
    }

    #[test]
    fn laser_scan_should_draw_the_same_scan_from_ros1() {
        let drawing = laser_scan(&captured("ros1/scan")[0], &PointOptions::default()).unwrap();

        assert!(close(&only(&drawing).positions, &expected()));
        assert_eq!(drawing.groups[0].frame_id, "laser");
        assert_eq!(drawing.groups[0].stamp, STAMP);
    }

    #[test]
    fn laser_scan_should_keep_each_rays_intensity() {
        let drawing = laser_scan(&captured("ros2/scan")[0], &PointOptions::default()).unwrap();

        assert_eq!(
            only(&drawing).colours,
            PointColours::Values {
                values: vec![10.0, 20.0, 40.0, 70.0, 80.0, 90.0],
                min: 10.0,
                max: 90.0
            }
        );
        assert_eq!(only(&drawing).colour_field, "intensity");
    }

    #[test]
    fn laser_scan_should_colour_by_range_when_asked() {
        let options = PointOptions {
            colour: ColourBy::Value("range".into()),
            ..PointOptions::default()
        };

        let drawing = laser_scan(&captured("ros2/scan")[0], &options).unwrap();

        assert_eq!(
            only(&drawing).colours,
            PointColours::Values {
                values: vec![1.0, 2.0, 8.0, 3.0, 7.5, 4.0],
                min: 1.0,
                max: 8.0
            }
        );
    }

    #[test]
    fn laser_scan_should_count_ranges_that_are_not_finite() {
        let drawing = laser_scan(&captured("ros2/scan")[0], &PointOptions::default()).unwrap();

        assert_eq!(only(&drawing).not_finite, 2);
        assert_eq!(only(&drawing).of, 6);
    }

    #[test]
    fn laser_scan_should_refuse_intensities_that_do_not_pair_with_ranges() {
        let mut message = captured("ros2/scan").remove(0);
        let Value::Message(fields) = &mut message else {
            panic!()
        };
        fields
            .iter_mut()
            .find(|(n, _)| &**n == "intensities")
            .unwrap()
            .1 = Value::Array(vec![Value::Float(1.0)]);

        let result = laser_scan(&message, &PointOptions::default());

        assert!(matches!(result, Err(SceneError::Invalid(_))), "{result:?}");
    }

    #[test]
    fn laser_scan_should_thin_to_the_budget() {
        let options = PointOptions {
            budget: 3,
            colour: ColourBy::Auto,
        };

        let drawing = laser_scan(&captured("ros2/scan")[0], &options).unwrap();

        assert!(only(&drawing).len() <= 3);
        assert_eq!(only(&drawing).of, 6);
    }

    #[test]
    fn foxglove_laser_scan_should_divide_its_span_evenly_and_keep_its_pose() {
        use ::foxglove::messages as fox;
        let message = sdk(&fox::LaserScan {
            timestamp: Some(fox::Timestamp::new(1, 2)),
            frame_id: "laser".into(),
            pose: Some(fox::Pose {
                position: Some(fox::Vector3 {
                    x: 0.0,
                    y: 0.0,
                    z: 1.0,
                }),
                orientation: None,
            }),
            start_angle: 0.0,
            end_angle: std::f64::consts::FRAC_PI_2,
            ranges: vec![1.0, f64::NAN, 2.0],
            intensities: vec![],
        });

        let drawing = foxglove_laser_scan(&message, &PointOptions::default()).unwrap();

        assert!(close(
            &only(&drawing).positions,
            &[1.0, 0.0, 0.0, 0.0, 2.0, 0.0]
        ));
        assert_eq!(drawing.groups[0].pose.position, [0.0, 0.0, 1.0]);
        assert_eq!(
            only(&drawing).colours,
            PointColours::Values {
                values: vec![0.0, 0.0],
                min: 0.0,
                max: 0.0
            }
        );
    }
}
