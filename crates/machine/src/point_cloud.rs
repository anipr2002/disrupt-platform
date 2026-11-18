//! A camera's point cloud: asking viam-server for one, and reading what it sends.
//!
//! viam-server answers `GetPointCloud` with a PCD file in its binary form, written by
//! its own `pointcloud.ToBytes` whatever the camera: x, y and z as 32-bit floats in
//! metres, then, for a cloud with colour, the colour packed into 32 bits as
//! `0x00RRGGBB` (see `docs/learnings.md`). That is all this reads; ASCII and compressed
//! PCD, which viam-server never sends, are refused with a reason.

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

/// The points in a PCD file as viam-server writes it.
///
/// # Errors
///
/// [`MachineError::Protocol`], saying what is wrong, for anything else.
pub fn decode_pcd(bytes: &[u8]) -> Result<Points, MachineError> {
    let unexpected = |what: String| MachineError::Protocol { what };
    let mut fields = "";
    let mut count: usize = 0;
    let mut data = None;
    let mut at = 0;
    while data.is_none() {
        let Some(end) = bytes[at..].iter().position(|&b| b == b'\n') else {
            return Err(unexpected("a point cloud with no DATA line".to_owned()));
        };
        let line = std::str::from_utf8(&bytes[at..at + end])
            .map_err(|_| unexpected("a point cloud whose header is not text".to_owned()))?
            .trim();
        at += end + 1;
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        match key {
            "FIELDS" => fields = value.trim(),
            "POINTS" => {
                count = value
                    .trim()
                    .parse()
                    .map_err(|_| unexpected(format!("a point cloud of {value} points")))?;
            }
            "DATA" => data = Some(value.trim()),
            _ => {}
        }
    }
    if data != Some("binary") {
        return Err(unexpected(format!(
            "a point cloud in {} PCD, which this app does not read",
            data.unwrap_or_default()
        )));
    }
    let coloured = match fields {
        "x y z" => false,
        "x y z rgb" => true,
        other => {
            return Err(unexpected(format!(
                "a point cloud with the fields {other}, where x y z or x y z rgb was expected"
            )));
        }
    };
    let stride = if coloured { 16 } else { 12 };
    let body = &bytes[at..];
    if count
        .checked_mul(stride)
        .is_none_or(|needed| body.len() < needed)
    {
        return Err(unexpected(format!(
            "a point cloud of {count} points in {} bytes",
            body.len()
        )));
    }
    let float = |b: &[u8], i: usize| f32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let mut positions = Vec::with_capacity(count);
    let mut colours = coloured.then(|| Vec::with_capacity(count));
    for point in body.chunks_exact(stride).take(count) {
        positions.push([float(point, 0), float(point, 4), float(point, 8)]);
        if let Some(colours) = colours.as_mut() {
            // 0x00RRGGBB, little endian: blue first.
            colours.push([point[14], point[13], point[12]]);
        }
    }
    Ok(Points { positions, colours })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PCD file as viam-server writes it, with `fields` and the points' bytes.
    fn pcd(fields: &str, points: usize, data: &str, body: &[u8]) -> Vec<u8> {
        let count = fields.split(' ').count();
        let header = format!(
            "VERSION .7\nFIELDS {fields}\nSIZE{}\nTYPE F F F{}\nCOUNT{}\nWIDTH {points}\n\
             HEIGHT 1\nVIEWPOINT 0 0 0 1 0 0 0\nPOINTS {points}\nDATA {data}\n",
            " 4".repeat(count),
            if count == 4 { " I" } else { "" },
            " 1".repeat(count),
        );
        let mut bytes = header.into_bytes();
        bytes.extend_from_slice(body);
        bytes
    }

    fn point(x: f32, y: f32, z: f32, rgb: Option<u32>) -> Vec<u8> {
        let mut bytes = Vec::new();
        for v in [x, y, z] {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        if let Some(rgb) = rgb {
            bytes.extend_from_slice(&rgb.to_le_bytes());
        }
        bytes
    }

    fn problem(result: Result<Points, MachineError>) -> String {
        match result {
            Err(MachineError::Protocol { what }) => what,
            other => panic!("expected a protocol error, got {other:?}"),
        }
    }

    #[test]
    fn decode_pcd_should_read_positions_and_colours() {
        let mut body = point(0.5, -1.0, 2.25, Some(0x00ff_8001));
        body.extend(point(1.0, 2.0, 3.0, Some(0x0000_00ff)));

        let points = decode_pcd(&pcd("x y z rgb", 2, "binary", &body)).expect("reads");

        assert_eq!(
            points,
            Points {
                positions: vec![[0.5, -1.0, 2.25], [1.0, 2.0, 3.0]],
                colours: Some(vec![[0xff, 0x80, 0x01], [0, 0, 0xff]]),
            }
        );
    }

    #[test]
    fn decode_pcd_should_read_a_cloud_with_no_colour() {
        let body = point(1.0, 2.0, 3.0, None);

        let points = decode_pcd(&pcd("x y z", 1, "binary", &body)).expect("reads");

        assert_eq!(
            points,
            Points {
                positions: vec![[1.0, 2.0, 3.0]],
                colours: None,
            }
        );
    }

    #[test]
    fn decode_pcd_should_read_a_cloud_of_no_points() {
        let points = decode_pcd(&pcd("x y z rgb", 0, "binary", &[])).expect("reads");

        assert_eq!(points.positions.len(), 0);
    }

    #[test]
    fn decode_pcd_should_refuse_a_cloud_that_is_not_binary() {
        let text = pcd("x y z", 1, "ascii", b"1 2 3\n");

        assert_eq!(
            problem(decode_pcd(&text)),
            "a point cloud in ascii PCD, which this app does not read"
        );
    }

    #[test]
    fn decode_pcd_should_refuse_fields_it_does_not_know() {
        let body = point(1.0, 2.0, 3.0, Some(0));

        assert_eq!(
            problem(decode_pcd(&pcd("x y z intensity", 1, "binary", &body))),
            "a point cloud with the fields x y z intensity, where x y z or x y z rgb was expected"
        );
    }

    #[test]
    fn decode_pcd_should_refuse_a_cloud_cut_short() {
        let body = point(1.0, 2.0, 3.0, Some(0));

        assert_eq!(
            problem(decode_pcd(&pcd("x y z rgb", 2, "binary", &body))),
            "a point cloud of 2 points in 16 bytes"
        );
    }

    #[test]
    fn decode_pcd_should_refuse_bytes_with_no_header() {
        assert_eq!(
            problem(decode_pcd(b"\x00\x01\x02")),
            "a point cloud with no DATA line"
        );
    }
}
