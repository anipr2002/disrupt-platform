//! What a camera says of its lens: viam-server's `GetProperties`, which gives the
//! intrinsics and distortion the camera's configuration holds (or the driver knows),
//! for the Scene to draw what the camera sees and to calibrate it against.

use crate::MachineError;
use crate::client::Client;
use crate::proto::viam::component::camera;

/// A camera's lens as it reports it. Either part is `None` when it gives none.
#[derive(Debug, Clone, PartialEq)]
pub struct CameraLens {
    /// Focal lengths and principal point, for pictures of the size given.
    pub intrinsics: Option<LensIntrinsics>,
    /// How the lens bends what it sees.
    pub distortion: Option<LensDistortion>,
}

/// Intrinsics in pixels, as Viam's `intrinsic_parameters` names them.
#[derive(Debug, Clone, Copy, PartialEq)]
#[allow(missing_docs)]
pub struct LensIntrinsics {
    pub width_px: u32,
    pub height_px: u32,
    pub fx: f64,
    pub fy: f64,
    pub ppx: f64,
    pub ppy: f64,
}

/// Distortion as viam-server sends it: the model's name and its parameters in order;
/// for `brown_conrady`, rk1, rk2, rk3, tp1, tp2.
#[derive(Debug, Clone, PartialEq)]
pub struct LensDistortion {
    /// The model, such as `brown_conrady`.
    pub model: String,
    /// Its parameters.
    pub parameters: Vec<f64>,
}

impl Client {
    /// What the camera called `name` reports of its lens.
    pub async fn camera_lens(&self, name: &str) -> Result<CameraLens, MachineError> {
        let reply: camera::v1::GetPropertiesResponse = self
            .call(
                "/viam.component.camera.v1.CameraService/GetProperties",
                camera::v1::GetPropertiesRequest {
                    name: name.to_owned(),
                },
            )
            .await?;
        Ok(lens_of(&reply))
    }
}

/// The lens in a `GetProperties` answer. viam-server leaves a part out when the camera
/// has none, and sends zero focal lengths for some drivers that have none either.
fn lens_of(reply: &camera::v1::GetPropertiesResponse) -> CameraLens {
    CameraLens {
        intrinsics: reply
            .intrinsic_parameters
            .as_ref()
            .filter(|i| i.focal_x_px > 0.0 && i.focal_y_px > 0.0)
            .map(|i| LensIntrinsics {
                width_px: i.width_px,
                height_px: i.height_px,
                fx: i.focal_x_px,
                fy: i.focal_y_px,
                ppx: i.center_x_px,
                ppy: i.center_y_px,
            }),
        distortion: reply
            .distortion_parameters
            .as_ref()
            .filter(|d| !d.model.is_empty() || !d.parameters.is_empty())
            .map(|d| LensDistortion {
                model: d.model.clone(),
                parameters: d.parameters.clone(),
            }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lens_of_should_take_zero_focal_lengths_as_no_intrinsics() {
        let reply = camera::v1::GetPropertiesResponse {
            intrinsic_parameters: Some(camera::v1::IntrinsicParameters {
                width_px: 640,
                height_px: 480,
                focal_x_px: 0.0,
                focal_y_px: 0.0,
                center_x_px: 320.0,
                center_y_px: 240.0,
            }),
            ..Default::default()
        };
        assert_eq!(
            lens_of(&reply),
            CameraLens {
                intrinsics: None,
                distortion: None
            }
        );
    }

    #[test]
    fn lens_of_should_name_each_intrinsic_as_viams_configuration_does() {
        let reply = camera::v1::GetPropertiesResponse {
            intrinsic_parameters: Some(camera::v1::IntrinsicParameters {
                width_px: 640,
                height_px: 480,
                focal_x_px: 600.0,
                focal_y_px: 598.0,
                center_x_px: 321.0,
                center_y_px: 239.0,
            }),
            distortion_parameters: Some(camera::v1::DistortionParameters {
                model: "brown_conrady".to_owned(),
                parameters: vec![-0.2, 0.05, 0.0, 0.001, -0.001],
            }),
            ..Default::default()
        };
        let lens = lens_of(&reply);
        assert_eq!(
            lens.intrinsics,
            Some(LensIntrinsics {
                width_px: 640,
                height_px: 480,
                fx: 600.0,
                fy: 598.0,
                ppx: 321.0,
                ppy: 239.0
            })
        );
        assert_eq!(lens.distortion.map(|d| d.parameters.len()), Some(5));
    }
}
