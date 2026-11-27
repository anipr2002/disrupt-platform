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

/// `lens`, with the intrinsics and distortion the configuration `config` holds for the
/// camera called `camera` where the camera reported none. viam-server's own cameras
/// report what their configuration holds; a module's camera, such as the Unitree G1's
/// head camera under erh/viam-unitree, may report nothing while its configuration
/// holds a lens, as Disrupt's calibration saves it there. A distortion is taken only
/// with intrinsics from the same place, so a reported lens is never mixed with a
/// configured one. A configuration that cannot be read changes nothing.
pub(crate) fn with_configured(lens: CameraLens, config: &str, camera: &str) -> CameraLens {
    if lens.intrinsics.is_some() {
        return lens;
    }
    let Ok(config) = serde_json::from_str::<serde_json::Value>(config) else {
        return lens;
    };
    let attributes = config["components"]
        .as_array()
        .and_then(|components| components.iter().find(|c| c["name"] == camera))
        .map(|component| &component["attributes"]);
    let Some(attributes) = attributes else {
        return lens;
    };
    let intrinsics = &attributes["intrinsic_parameters"];
    let number = |key: &str| intrinsics[key].as_f64();
    let size = |key: &str| intrinsics[key].as_u64().and_then(|v| u32::try_from(v).ok());
    let configured = match (
        size("width_px"),
        size("height_px"),
        number("fx"),
        number("fy"),
        number("ppx"),
        number("ppy"),
    ) {
        (Some(width_px), Some(height_px), Some(fx), Some(fy), Some(ppx), Some(ppy))
            if fx > 0.0 && fy > 0.0 =>
        {
            LensIntrinsics {
                width_px,
                height_px,
                fx,
                fy,
                ppx,
                ppy,
            }
        }
        _ => return lens,
    };
    let distortion = attributes["distortion_parameters"]
        .as_object()
        .map(|terms| LensDistortion {
            model: "brown_conrady".to_owned(),
            parameters: ["rk1", "rk2", "rk3", "tp1", "tp2"]
                .iter()
                .map(|term| terms.get(*term).and_then(|v| v.as_f64()).unwrap_or(0.0))
                .collect(),
        });
    CameraLens {
        intrinsics: Some(configured),
        distortion: lens.distortion.or(distortion),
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
    const CONFIG: &str = r#"{"components": [
        {"name": "head", "api": "rdk:component:camera", "model": "erh:viam-unitree:g1-camera",
         "attributes": {"source": "videohub",
            "intrinsic_parameters": {"width_px": 640, "height_px": 360, "fx": 468.9, "fy": 468.9, "ppx": 319.5, "ppy": 179.5},
            "distortion_parameters": {"rk1": -0.1, "tp2": 0.002}}},
        {"name": "other", "api": "rdk:component:camera", "model": "rdk:builtin:fake", "attributes": {}}
    ]}"#;

    #[test]
    fn with_configured_should_take_intrinsics_from_the_configuration_when_the_camera_gives_none() {
        let lens = with_configured(
            CameraLens {
                intrinsics: None,
                distortion: None,
            },
            CONFIG,
            "head",
        );
        assert_eq!(
            lens.intrinsics,
            Some(LensIntrinsics {
                width_px: 640,
                height_px: 360,
                fx: 468.9,
                fy: 468.9,
                ppx: 319.5,
                ppy: 179.5
            })
        );
    }

    #[test]
    fn with_configured_should_take_distortion_terms_left_out_as_zero() {
        let lens = with_configured(
            CameraLens {
                intrinsics: None,
                distortion: None,
            },
            CONFIG,
            "head",
        );
        assert_eq!(
            lens.distortion,
            Some(LensDistortion {
                model: "brown_conrady".to_owned(),
                parameters: vec![-0.1, 0.0, 0.0, 0.0, 0.002]
            })
        );
    }

    #[test]
    fn with_configured_should_keep_what_the_camera_reports() {
        let reported = CameraLens {
            intrinsics: Some(LensIntrinsics {
                width_px: 1280,
                height_px: 720,
                fx: 900.0,
                fy: 900.0,
                ppx: 640.0,
                ppy: 360.0,
            }),
            distortion: None,
        };
        assert_eq!(
            with_configured(reported.clone(), CONFIG, "head").intrinsics,
            reported.intrinsics
        );
    }

    #[test]
    fn with_configured_should_add_no_distortion_to_a_lens_the_camera_reports() {
        let reported = CameraLens {
            intrinsics: Some(LensIntrinsics {
                width_px: 1280,
                height_px: 720,
                fx: 900.0,
                fy: 900.0,
                ppx: 640.0,
                ppy: 360.0,
            }),
            distortion: None,
        };
        assert_eq!(with_configured(reported, CONFIG, "head").distortion, None);
    }

    #[test]
    fn with_configured_should_leave_a_camera_the_configuration_gives_no_lens() {
        let none = CameraLens {
            intrinsics: None,
            distortion: None,
        };
        assert_eq!(with_configured(none.clone(), CONFIG, "other"), none);
        assert_eq!(with_configured(none.clone(), CONFIG, "missing"), none);
        assert_eq!(with_configured(none.clone(), "not json", "head"), none);
    }

    #[test]
    fn with_configured_should_refuse_focal_lengths_of_zero() {
        let config = r#"{"components": [{"name": "head", "attributes": {"intrinsic_parameters":
            {"width_px": 640, "height_px": 360, "fx": 0, "fy": 0, "ppx": 319.5, "ppy": 179.5}}}]}"#;
        let none = CameraLens {
            intrinsics: None,
            distortion: None,
        };
        assert_eq!(
            with_configured(none.clone(), config, "head").intrinsics,
            None
        );
    }
}
