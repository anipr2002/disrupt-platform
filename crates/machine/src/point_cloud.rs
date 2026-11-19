//! A camera's point cloud: asking viam-server for one, and reading what it sends.
//!
//! viam-server answers `GetPointCloud` with a PCD file in its binary form, written by
//! its own `pointcloud.ToBytes` whatever the camera; the engine reads it
//! ([`disrupt_engine::pcd`]), since Viam's visualizer client sends drawn clouds the same
//! way.

use disrupt_engine::cloud::Points;

use crate::MachineError;
use crate::client::Client;
use crate::proto::viam::component::camera;

/// The MIME type viam-server gives its point clouds.
pub const PCD: &str = "pointcloud/pcd";

impl Client {
    /// The newest point cloud from the camera called `name`, as the PCD file it sent.
    /// Read it with [`decode_pcd`].
    pub async fn point_cloud(&self, name: &str) -> Result<Vec<u8>, MachineError> {
        let reply: camera::v1::GetPointCloudResponse = self
            .call(
                "/viam.component.camera.v1.CameraService/GetPointCloud",
                camera::v1::GetPointCloudRequest {
                    name: name.to_owned(),
                    mime_type: PCD.to_owned(),
                    extra: None,
                },
            )
            .await?;
        if reply.mime_type != PCD {
            return Err(MachineError::Protocol {
                what: format!(
                    "a point cloud as {}, which this app does not read",
                    reply.mime_type
                ),
            });
        }
        Ok(reply.point_cloud)
    }

    /// Whether the camera called `name` says it can give point clouds.
    pub async fn gives_point_clouds(&self, name: &str) -> Result<bool, MachineError> {
        let reply: camera::v1::GetPropertiesResponse = self
            .call(
                "/viam.component.camera.v1.CameraService/GetProperties",
                camera::v1::GetPropertiesRequest {
                    name: name.to_owned(),
                },
            )
            .await?;
        Ok(reply.supports_pcd)
    }
}

/// The points in a PCD file as viam-server writes it (see [`disrupt_engine::pcd`]).
///
/// # Errors
///
/// [`MachineError::Protocol`], saying what is wrong, for anything else.
pub fn decode_pcd(bytes: &[u8]) -> Result<Points, MachineError> {
    disrupt_engine::pcd::decode_pcd(bytes).map_err(|e| MachineError::Protocol { what: e.what })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_pcd_should_say_what_was_sent_as_a_protocol_error() {
        match decode_pcd(b"\x00\x01\x02") {
            Err(MachineError::Protocol { what }) => {
                assert_eq!(what, "a point cloud with no DATA line");
            }
            other => panic!("expected a protocol error, got {other:?}"),
        }
    }
}
