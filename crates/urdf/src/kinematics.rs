//! Joint positions to each link's transform, as robot_state_publisher computes them
//! through KDL: a moving joint's child sits at the joint's origin, turned about or slid
//! along its unit axis by the position; fixed joints (and planar ones, which KDL takes as
//! fixed) are static; floating joints give nothing. Ready to feed `disrupt-transforms`.

use disrupt_decode::Value;
use disrupt_transforms::{Transform, TransformStamped};

use crate::model::{Joint, JointKind, Robot};

impl Joint {
    /// The child link's place in the parent link's frame with the joint at `position`
    /// (radians, or metres for a prismatic joint). A joint that does not move ignores it.
    pub fn transform(&self, position: f64) -> Transform {
        match self.kind {
            JointKind::Revolute | JointKind::Continuous => {
                let (s, c) = (position / 2.0).sin_cos();
                let [x, y, z] = self.axis;
                self.origin
                    .then(&Transform::new([0.0; 3], [x * s, y * s, z * s, c]))
            }
            JointKind::Prismatic => self.origin.then(&Transform::new(
                self.axis.map(|v| v * position),
                [0.0, 0.0, 0.0, 1.0],
            )),
            JointKind::Fixed | JointKind::Floating | JointKind::Planar => self.origin,
        }
    }
}

impl Robot {
    /// Every link's name, which is its frame's.
    pub fn frames(&self) -> impl Iterator<Item = &str> {
        self.links.iter().map(|l| l.name.as_str())
    }

    /// What robot_state_publisher puts on `/tf_static`: each fixed joint, and each planar
    /// one, at its origin.
    pub fn static_transforms(&self, stamp: i64) -> Vec<TransformStamped> {
        self.joints
            .iter()
            .filter(|j| matches!(j.kind, JointKind::Fixed | JointKind::Planar))
            .map(|j| self.stamped(j, j.origin, stamp))
            .collect()
    }

    /// What robot_state_publisher puts on `/tf` for one joint state: each moving joint
    /// named, at its position, and each joint following one of them (`<mimic>`) that the
    /// state does not name itself. Names the robot does not have are ignored.
    pub fn transforms<'a>(
        &self,
        positions: impl IntoIterator<Item = (&'a str, f64)>,
        stamp: i64,
    ) -> Vec<TransformStamped> {
        let mut at: Vec<Option<f64>> = vec![None; self.joints.len()];
        for (name, position) in positions {
            if let Some(i) = self.joint(name) {
                at[i] = Some(position);
            }
        }
        // Followers of followers too, which robot_state_publisher resolves only one deep.
        for _ in 0..self.joints.len() {
            let mut changed = false;
            for (i, joint) in self.joints.iter().enumerate() {
                if at[i].is_some() {
                    continue;
                }
                let Some(mimic) = &joint.mimic else { continue };
                if let Some(followed) = self.joint(&mimic.joint).and_then(|f| at[f]) {
                    at[i] = Some(followed * mimic.multiplier + mimic.offset);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        self.joints
            .iter()
            .zip(at)
            .filter(|(j, _)| j.kind.moves())
            .filter_map(|(j, q)| q.map(|q| self.stamped(j, j.transform(q), stamp)))
            .collect()
    }

    /// Every joint at zero, floating ones at their origins, as Foxglove places a robot
    /// whose joint states have not arrived, so it can be drawn at once.
    pub fn rest_transforms(&self, stamp: i64) -> Vec<TransformStamped> {
        self.joints
            .iter()
            .map(|j| self.stamped(j, j.transform(0.0), stamp))
            .collect()
    }

    fn stamped(&self, joint: &Joint, transform: Transform, stamp: i64) -> TransformStamped {
        let name = |i: usize| {
            self.links
                .get(i)
                .map(|l| l.name.clone())
                .unwrap_or_default()
        };
        TransformStamped {
            parent: name(joint.parent),
            child: name(joint.child),
            stamp,
            transform,
        }
    }
}

/// A decoded `sensor_msgs/JointState`'s names, positions and stamp (nanoseconds), or `None`
/// if it gives a different count of positions than names, which robot_state_publisher
/// ignores.
pub fn joint_state(message: &Value) -> Option<(Vec<(String, f64)>, i64)> {
    let names = match message.get("name") {
        Some(Value::Array(items)) => items.as_slice(),
        _ => &[],
    };
    let positions: Vec<f64> = match message.get("position") {
        Some(Value::Array(items)) => items.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect(),
        Some(Value::Bytes(_)) | None => Vec::new(),
        Some(_) => return None,
    };
    if names.len() != positions.len() {
        return None;
    }
    let stamp = message.at(&["header", "stamp"]).map_or(0, |t| {
        let part = |n: &str| t.get(n).and_then(Value::as_f64).unwrap_or(0.0) as i64;
        let nsec = if t.get("nsec").is_some() {
            part("nsec")
        } else {
            part("nanosec")
        };
        part("sec")
            .saturating_mul(1_000_000_000)
            .saturating_add(nsec)
    });
    let pairs = names
        .iter()
        .zip(positions)
        .map(|(n, p)| match n {
            Value::String(s) => (s.clone(), p),
            _ => (String::new(), p),
        })
        .collect();
    Some((pairs, stamp))
}
