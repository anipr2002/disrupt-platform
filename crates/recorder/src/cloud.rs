//! A point cloud as a recording holds it: Foxglove's own `foxglove.PointCloud`, in
//! JSON like every other message, so a recording's clouds show in Foxglove's 3D panel.
//!
//! Each point is 16 bytes, or 12 with no colour: x, y and z as 32-bit floats in metres,
//! then red, green, blue and alpha, a byte each, which Foxglove colours a point by
//! when the fields are named so. The bytes travel as base64, as a picture's do. The
//! frame the points are in is named after the camera, as Viam names a camera's frame.

use base64::Engine as _;
use disrupt_engine::cloud::Points;
use serde::{Deserialize, Serialize};

use crate::format::{Kind, log_time};

/// The topics clouds are written under, one per camera: `/clouds/<camera>`.
pub(crate) const CLOUDS: &str = "/clouds/";

/// Foxglove's point cloud message.
pub(crate) const POINT_CLOUD: Kind = Kind {
    name: "foxglove.PointCloud",
    schema: r#"{"type":"object","properties":{"timestamp":{"type":"object","properties":{"sec":{"type":"integer","minimum":0},"nsec":{"type":"integer","minimum":0,"maximum":999999999}}},"frame_id":{"type":"string"},"pose":{"type":"object","properties":{"position":{"type":"object","properties":{"x":{"type":"number"},"y":{"type":"number"},"z":{"type":"number"}}},"orientation":{"type":"object","properties":{"x":{"type":"number"},"y":{"type":"number"},"z":{"type":"number"},"w":{"type":"number"}}}}},"point_stride":{"type":"integer","minimum":0},"fields":{"type":"array","items":{"type":"object","properties":{"name":{"type":"string"},"offset":{"type":"integer","minimum":0},"type":{"type":"integer","description":"foxglove.NumericType: 1 UINT8, 5 UINT32, 7 FLOAT32"}}}},"data":{"type":"string","contentEncoding":"base64"}}}"#,
};

/// Foxglove's numbers for the kinds of number a field holds.
const UINT8: u8 = 1;
const UINT32: u8 = 5;
const FLOAT32: u8 = 7;

#[derive(Debug, Serialize, Deserialize)]
struct Time {
    sec: u64,
    nsec: u32,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Vector {
    x: f64,
    y: f64,
    z: f64,
}

#[derive(Debug, Serialize, Deserialize)]
struct Quaternion {
    x: f64,
    y: f64,
    z: f64,
    w: f64,
}

#[derive(Debug, Serialize, Deserialize)]
struct Pose {
    position: Vector,
    orientation: Quaternion,
}

#[derive(Debug, Serialize, Deserialize)]
struct Field {
    name: String,
    offset: u32,
    #[serde(rename = "type")]
    kind: u8,
}

/// One cloud, in Foxglove's form.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct CloudMessage {
    timestamp: Time,
    frame_id: String,
    pose: Pose,
    point_stride: u32,
    fields: Vec<Field>,
    data: String,
}

impl CloudMessage {
    /// `points`, taken by `camera` at `t_ns`.
    pub(crate) fn new(t_ns: i64, camera: &str, points: &Points) -> Self {
        Self::with_index(t_ns, camera, points, None)
    }

    /// `points`, in the frame `frame` at `t_ns`, each with a whole number in a field
    /// of its own when `index` gives the field's name and one number a point: which
    /// object a point belongs to, say, which Foxglove can colour points by.
    pub(crate) fn with_index(
        t_ns: i64,
        frame: &str,
        points: &Points,
        index: Option<(&str, &[u32])>,
    ) -> Self {
        let t = log_time(t_ns);
        let field = |name: &str, offset: u32, kind: u8| Field {
            name: name.to_owned(),
            offset,
            kind,
        };
        let mut fields = vec![
            field("x", 0, FLOAT32),
            field("y", 4, FLOAT32),
            field("z", 8, FLOAT32),
        ];
        let mut stride = if points.colours.is_some() {
            fields.extend([
                field("red", 12, UINT8),
                field("green", 13, UINT8),
                field("blue", 14, UINT8),
                field("alpha", 15, UINT8),
            ]);
            16
        } else {
            12
        };
        if let Some((name, _)) = index {
            fields.push(field(name, stride, UINT32));
            stride += 4;
        }
        let mut data = Vec::with_capacity(points.positions.len() * stride as usize);
        for (i, position) in points.positions.iter().enumerate() {
            for v in position {
                data.extend_from_slice(&v.to_le_bytes());
            }
            if let Some(colours) = &points.colours {
                let [r, g, b] = colours.get(i).copied().unwrap_or_default();
                data.extend_from_slice(&[r, g, b, 255]);
            }
            if let Some((_, numbers)) = index {
                let n = numbers.get(i).copied().unwrap_or_default();
                data.extend_from_slice(&n.to_le_bytes());
            }
        }
        Self {
            timestamp: Time {
                sec: t / 1_000_000_000,
                // Below a billion, so it fits.
                nsec: u32::try_from(t % 1_000_000_000).unwrap_or(0),
            },
            frame_id: frame.to_owned(),
            pose: Pose {
                position: Vector::default(),
                orientation: Quaternion {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    w: 1.0,
                },
            },
            point_stride: stride,
            fields,
            data: base64::engine::general_purpose::STANDARD.encode(data),
        }
    }

    /// The points, or `None` when the message is not a cloud this app wrote: x, y and
    /// z as 32-bit floats, and red, green and blue as bytes when it has colour.
    pub(crate) fn points(&self) -> Option<Points> {
        let at = |name: &str, kind: u8| {
            self.fields
                .iter()
                .find(|f| f.name == name && f.kind == kind)
                .map(|f| f.offset as usize)
        };
        let xyz = [at("x", FLOAT32)?, at("y", FLOAT32)?, at("z", FLOAT32)?];
        let rgb = match (at("red", UINT8), at("green", UINT8), at("blue", UINT8)) {
            (Some(r), Some(g), Some(b)) => Some([r, g, b]),
            _ => None,
        };
        let stride = self.point_stride as usize;
        let widest = xyz
            .iter()
            .map(|o| o + 4)
            .chain(rgb.iter().flatten().map(|o| o + 1))
            .max()?;
        if stride < widest {
            return None;
        }
        let data = base64::engine::general_purpose::STANDARD
            .decode(self.data.as_bytes())
            .ok()?;
        let float = |p: &[u8], o: usize| f32::from_le_bytes([p[o], p[o + 1], p[o + 2], p[o + 3]]);
        let mut positions = Vec::with_capacity(data.len() / stride);
        let mut colours = rgb.map(|_| Vec::with_capacity(data.len() / stride));
        for point in data.chunks_exact(stride) {
            positions.push(xyz.map(|o| float(point, o)));
            if let (Some(colours), Some(rgb)) = (colours.as_mut(), rgb) {
                colours.push(rgb.map(|o| point[o]));
            }
        }
        Some(Points { positions, colours })
    }

    /// The whole number each point has in the field called `name`, as
    /// [`CloudMessage::with_index`] writes it, or `None` when it has no such field.
    pub(crate) fn index(&self, name: &str) -> Option<Vec<u32>> {
        let offset = self
            .fields
            .iter()
            .find(|f| f.name == name && f.kind == UINT32)
            .map(|f| f.offset as usize)?;
        let stride = self.point_stride as usize;
        if stride < offset + 4 {
            return None;
        }
        let data = base64::engine::general_purpose::STANDARD
            .decode(self.data.as_bytes())
            .ok()?;
        Some(
            data.chunks_exact(stride)
                .map(|p| {
                    u32::from_le_bytes([p[offset], p[offset + 1], p[offset + 2], p[offset + 3]])
                })
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn coloured() -> Points {
        Points {
            positions: vec![[0.5, -1.25, 2.0], [3.0, 4.0, 5.5]],
            colours: Some(vec![[255, 128, 1], [0, 0, 7]]),
        }
    }

    #[test]
    fn cloud_message_should_give_back_the_points_it_was_made_from() {
        let back = CloudMessage::new(1_500_000_000, "cam1", &coloured()).points();

        assert_eq!(back, Some(coloured()));
    }

    #[test]
    fn cloud_message_should_give_back_a_cloud_with_no_colour() {
        let plain = Points {
            positions: vec![[1.0, 2.0, 3.0]],
            colours: None,
        };

        let back = CloudMessage::new(0, "cam1", &plain).points();

        assert_eq!(back, Some(plain));
    }

    #[test]
    fn cloud_message_should_name_its_fields_as_foxglove_reads_them() {
        let json = serde_json::to_value(CloudMessage::new(1_500_000_000, "cam1", &coloured()))
            .expect("serialises");

        assert_eq!(
            (
                json["timestamp"].clone(),
                json["frame_id"].clone(),
                json["point_stride"].clone(),
                json["fields"].clone()
            ),
            (
                serde_json::json!({"sec": 1, "nsec": 500_000_000}),
                serde_json::json!("cam1"),
                serde_json::json!(16),
                serde_json::json!([
                    {"name": "x", "offset": 0, "type": 7},
                    {"name": "y", "offset": 4, "type": 7},
                    {"name": "z", "offset": 8, "type": 7},
                    {"name": "red", "offset": 12, "type": 1},
                    {"name": "green", "offset": 13, "type": 1},
                    {"name": "blue", "offset": 14, "type": 1},
                    {"name": "alpha", "offset": 15, "type": 1}
                ])
            )
        );
    }

    #[test]
    fn cloud_message_should_place_the_cloud_where_its_frame_is() {
        let json =
            serde_json::to_value(CloudMessage::new(0, "cam1", &coloured())).expect("serialises");

        assert_eq!(
            json["pose"],
            serde_json::json!({
                "position": {"x": 0.0, "y": 0.0, "z": 0.0},
                "orientation": {"x": 0.0, "y": 0.0, "z": 0.0, "w": 1.0}
            })
        );
    }

    #[test]
    fn cloud_message_should_read_only_the_whole_points_in_its_data() {
        let mut message = CloudMessage::new(0, "cam1", &coloured());
        message.data = base64::engine::general_purpose::STANDARD.encode([0u8; 20]);

        assert_eq!(message.points().map(|p| p.positions.len()), Some(1));
    }

    #[test]
    fn cloud_message_should_refuse_a_cloud_without_positions() {
        let mut message = CloudMessage::new(0, "cam1", &coloured());
        message.fields.retain(|f| f.name != "z");

        assert_eq!(message.points(), None);
    }
}
