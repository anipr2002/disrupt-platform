//! What a vision service finds in 3D: the objects in a camera's point cloud.
//!
//! A vision service that segments in 3D answers `GetObjectPointClouds` with the
//! objects it found in a camera's view, each a point cloud of its own (PCD, in metres,
//! as every cloud viam-server sends) and the shapes it put around it, usually one box
//! with the object's label (in millimetres, as every pose viam-server sends), both in
//! a frame it names: the camera's, as viam-server names it after the camera asked
//! about. viam-server 1.16 has no such service built in (see `docs/learnings.md`);
//! Disrupt's module has a simulated one, `disrupt:sim:segments`.
//!
//! [`Connector::segments`](crate::Connector::segments) takes them, paced, and keeps
//! some to look back at.

use std::sync::Arc;

use disrupt_engine::cloud::Cloud;
use disrupt_engine::segments::{Segment, Segmented};

use crate::MachineError;
use crate::client::Client;
use crate::frames::Geometry;
use crate::proto::viam::common::v1 as common;
use crate::proto::viam::service::vision::v1 as vision;
use crate::{PCD, decode_pcd};

/// What one vision service found in 3D in one camera's view: each object's points and
/// the shapes around them, as the machine's frames describe shapes.
pub type Segments = Segmented<Geometry>;

/// How long a service may take to segment a camera's cloud. A segmenter reads the
/// whole cloud and clusters it, which on a robot's CPU can take a second or more.
const SEGMENTING_PATIENCE: std::time::Duration = std::time::Duration::from_secs(10);

impl Client {
    /// The objects the vision service called `service` finds in `camera`'s view now,
    /// as viam-server sends them. Read them with [`segments_of`].
    pub async fn object_point_clouds(
        &self,
        service: &str,
        camera: &str,
    ) -> Result<Vec<common::PointCloudObject>, MachineError> {
        let reply: vision::GetObjectPointCloudsResponse = self
            .clone()
            .with_timeout(SEGMENTING_PATIENCE)
            .call(
                "/viam.service.vision.v1.VisionService/GetObjectPointClouds",
                vision::GetObjectPointCloudsRequest {
                    name: service.to_owned(),
                    camera_name: camera.to_owned(),
                    mime_type: PCD.to_owned(),
                    extra: None,
                },
            )
            .await?;
        // A service with no objects may leave the type empty.
        if !reply.mime_type.is_empty() && reply.mime_type != PCD {
            return Err(MachineError::Protocol {
                what: format!(
                    "objects' points as {}, which this app does not read",
                    reply.mime_type
                ),
            });
        }
        Ok(reply.objects)
    }
}

/// The objects `service` sent, read: each one's points made ready to thin, its shapes,
/// and its label, which viam-server puts on its shapes. Blocks for as long as reading
/// the points takes, so call it off the async threads.
///
/// # Errors
///
/// [`MachineError::Protocol`] when an object's points cannot be read.
pub fn segments_of(
    service: &str,
    camera: &str,
    objects: Vec<common::PointCloudObject>,
) -> Result<Segments, MachineError> {
    let objects = objects
        .into_iter()
        .map(|object| {
            let points = if object.point_cloud.is_empty() {
                disrupt_engine::cloud::Points {
                    positions: Vec::new(),
                    colours: None,
                }
            } else {
                decode_pcd(&object.point_cloud)?
            };
            let cloud = Cloud::new(points).map_err(|e| MachineError::Protocol {
                what: format!("an object's points with {e}"),
            })?;
            let in_frame = object.geometries.unwrap_or_default();
            let geometries: Vec<Geometry> = in_frame
                .geometries
                .iter()
                .filter_map(Geometry::of)
                .collect();
            let label = geometries
                .iter()
                .map(|g| g.label.as_str())
                .find(|label| !label.is_empty())
                .unwrap_or_default()
                .to_owned();
            // viam-server names the camera's frame; an older one, or another service,
            // may leave it empty, and the points are then the camera's.
            let frame = if in_frame.reference_frame.is_empty() {
                camera.to_owned()
            } else {
                in_frame.reference_frame
            };
            Ok(Segment {
                label,
                frame,
                geometries,
                cloud: Arc::new(cloud),
            })
        })
        .collect::<Result<_, MachineError>>()?;
    Ok(Segments {
        service: service.to_owned(),
        objects,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frames::{Placement, Rotation, Shape};

    /// A binary PCD file of `points`, in metres, as viam-server writes one.
    fn pcd(points: &[[f32; 3]]) -> Vec<u8> {
        let mut bytes = format!(
            "VERSION .7\nFIELDS x y z\nSIZE 4 4 4\nTYPE F F F\nCOUNT 1 1 1\nWIDTH {n}\nHEIGHT 1\nVIEWPOINT 0 0 0 1 0 0 0\nPOINTS {n}\nDATA binary\n",
            n = points.len()
        )
        .into_bytes();
        for point in points {
            for v in point {
                bytes.extend_from_slice(&v.to_le_bytes());
            }
        }
        bytes
    }

    fn boxed(label: &str, z: f64) -> common::Geometry {
        common::Geometry {
            center: Some(common::Pose {
                x: 10.0,
                y: 20.0,
                z,
                o_x: 0.0,
                o_y: 0.0,
                o_z: 1.0,
                theta: 0.0,
            }),
            label: label.to_owned(),
            geometry_type: Some(common::geometry::GeometryType::Box(
                common::RectangularPrism {
                    dims_mm: Some(common::Vector3 {
                        x: 200.0,
                        y: 100.0,
                        z: 40.0,
                    }),
                },
            )),
        }
    }

    fn object(
        points: &[[f32; 3]],
        frame: &str,
        geometries: Vec<common::Geometry>,
    ) -> common::PointCloudObject {
        common::PointCloudObject {
            point_cloud: pcd(points),
            geometries: Some(common::GeometriesInFrame {
                reference_frame: frame.to_owned(),
                geometries,
            }),
        }
    }

    #[test]
    fn segments_of_should_keep_each_objects_points_box_label_and_frame() {
        let sent = vec![object(
            &[[0.1, 0.2, 0.6], [0.11, 0.2, 0.6]],
            "cam",
            vec![boxed("crate", 600.0)],
        )];

        let read = segments_of("finder", "cam", sent).expect("reads");

        let crate_ = &read.objects[0];
        assert_eq!(
            (
                read.service.as_str(),
                crate_.label.as_str(),
                crate_.frame.as_str(),
                crate_.cloud.len()
            ),
            ("finder", "crate", "cam", 2)
        );
        assert_eq!(
            crate_.geometries,
            [Geometry {
                label: "crate".to_owned(),
                center: Placement {
                    x: 10.0,
                    y: 20.0,
                    z: 600.0,
                    rotation: Rotation::NONE,
                },
                shape: Shape::Box {
                    x: 200.0,
                    y: 100.0,
                    z: 40.0
                },
            }]
        );
    }

    #[test]
    fn segments_of_should_keep_the_objects_in_the_order_sent() {
        let sent = vec![
            object(&[[0.0; 3]], "cam", vec![boxed("cup", 300.0)]),
            object(&[[1.0; 3]], "cam", vec![boxed("can", 400.0)]),
        ];

        let read = segments_of("finder", "cam", sent).expect("reads");

        assert_eq!(
            read.objects
                .iter()
                .map(|o| o.label.as_str())
                .collect::<Vec<_>>(),
            ["cup", "can"]
        );
    }

    #[test]
    fn segments_of_should_put_an_object_in_no_frame_in_the_cameras() {
        let sent = vec![object(&[[0.0; 3]], "", vec![boxed("cup", 300.0)])];

        let read = segments_of("finder", "cam2", sent).expect("reads");

        assert_eq!(read.objects[0].frame, "cam2");
    }

    #[test]
    fn segments_of_should_leave_an_object_with_no_labelled_shape_unlabelled() {
        let sent = vec![object(&[[0.0; 3]], "cam", vec![boxed("", 300.0)])];

        let read = segments_of("finder", "cam", sent).expect("reads");

        assert_eq!(read.objects[0].label, "");
    }

    #[test]
    fn segments_of_should_take_an_object_with_no_points() {
        let sent = vec![common::PointCloudObject {
            point_cloud: Vec::new(),
            geometries: None,
        }];

        let read = segments_of("finder", "cam", sent).expect("reads");

        assert_eq!(
            (
                read.objects[0].cloud.len(),
                read.objects[0].geometries.len()
            ),
            (0, 0)
        );
    }

    #[test]
    fn segments_of_should_say_when_an_objects_points_cannot_be_read() {
        let sent = vec![common::PointCloudObject {
            point_cloud: b"\x00\x01".to_vec(),
            geometries: None,
        }];

        match segments_of("finder", "cam", sent) {
            Err(MachineError::Protocol { what }) => {
                assert_eq!(what, "a point cloud with no DATA line");
            }
            other => panic!("expected a protocol error, got {other:?}"),
        }
    }
}
