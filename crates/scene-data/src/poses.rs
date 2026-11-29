//! Poses and paths: `geometry_msgs/PoseStamped` and `foxglove.PoseInFrame` as an arrow,
//! `geometry_msgs/PoseArray` and `foxglove.PosesInFrame` as an arrow for each pose, and
//! `nav_msgs/Path` as a line through its poses' positions.
//!
//! As Foxglove draws them: an arrow points along its pose's x axis, a metre long by
//! default (`arrowScale` 1, 0.15, 0.15: the shaft 0.77 of the length, the head 0.23 and
//! twice the shaft's width); a path is drawn in its header's frame, each pose's own
//! frame ignored, as Foxglove ignores it.

use disrupt_clouds::{Pose, Time};
use disrupt_decode::Value;

use crate::drawing::{LineKind, Lines, Rgba, VertexColours};
use crate::geometry::{apply, from_z};
use crate::markers::arrow;
use crate::read::{field, header, items, pose, text, time};
use crate::{Drawing, Group, SceneError};

/// The colour Foxglove draws poses and paths in when the settings give none, here the
/// app's first signal colour.
const COLOUR: Rgba = Rgba([0x6d, 0x74, 0xf2, 255]);

fn arrows(frame_id: &str, stamp: Time, poses: &[Pose], length: f64) -> Drawing {
    let mut group = Group::new(frame_id, stamp);
    let width = length * 0.15;
    let turn = from_z([1.0, 0.0, 0.0]);
    for p in poses {
        arrow(
            &mut group,
            p,
            [0.0; 3],
            [1.0, 0.0, 0.0],
            turn,
            (length * 0.77, [width / 2.0, width / 2.0]),
            (length * 0.23, [width, width]),
            COLOUR,
            0,
        );
    }
    Drawing::of(group)
}

/// Draws a `geometry_msgs/PoseStamped` as an arrow.
pub fn pose_stamped(message: &Value) -> Result<Drawing, SceneError> {
    let (frame_id, stamp) = header(message)?;
    Ok(arrows(frame_id, stamp, &[pose(message.get("pose"))?], 1.0))
}

/// Draws a `foxglove.PoseInFrame` as an arrow.
pub fn foxglove_pose(message: &Value) -> Result<Drawing, SceneError> {
    let frame_id = text(message, "frame_id")?;
    let stamp = time(message.get("timestamp"), "timestamp")?;
    Ok(arrows(frame_id, stamp, &[pose(message.get("pose"))?], 1.0))
}

/// Draws a `geometry_msgs/PoseArray` as an arrow for each pose.
pub fn pose_array(message: &Value) -> Result<Drawing, SceneError> {
    let (frame_id, stamp) = header(message)?;
    let poses = items(message, "poses")?
        .iter()
        .map(|p| pose(Some(p)))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(arrows(frame_id, stamp, &poses, 0.5))
}

/// Draws a `foxglove.PosesInFrame` as an arrow for each pose.
pub fn foxglove_poses(message: &Value) -> Result<Drawing, SceneError> {
    let frame_id = text(message, "frame_id")?;
    let stamp = time(message.get("timestamp"), "timestamp")?;
    let poses = items(message, "poses")?
        .iter()
        .map(|p| pose(Some(p)))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(arrows(frame_id, stamp, &poses, 0.5))
}

/// Draws a `nav_msgs/Path` as a line through its poses.
pub fn path(message: &Value) -> Result<Drawing, SceneError> {
    let (frame_id, stamp) = header(message)?;
    let mut positions = Vec::new();
    for stamped in items(message, "poses")? {
        let p = pose(field(stamped, "pose"))?;
        let at = apply(&Pose::default(), p.position);
        if at.iter().all(|v| v.is_finite()) {
            positions.extend(at.map(|v| v as f32));
        }
    }
    let mut group = Group::new(frame_id, stamp);
    let mut drawing = Drawing::default();
    if positions.len() >= 6 {
        group.lines.push(Lines {
            kind: LineKind::Strip,
            owner: 0,
            width: 2.0,
            scale_invariant: true,
            positions,
            colours: VertexColours::One(COLOUR),
        });
    } else {
        drawing
            .problems
            .push("the path has fewer than two poses".to_string());
    }
    drawing.groups.push(group);
    Ok(drawing)
}
