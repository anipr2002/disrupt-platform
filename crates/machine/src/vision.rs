//! What a machine's vision services find in its cameras' pictures.
//!
//! A vision service (`rdk:service:vision`) looks at a camera's pictures and says what
//! is in them: detections, each a box around something with a label and how sure the
//! service is, and classifications, labels for the whole picture with the same. A
//! stock viam-server 1.16 runs three kinds by itself: `fake`, which always finds the
//! same thing, `color_detector`, and `mlmodel`, which needs an ML model service that
//! none of viam-server's own provide (see `docs/learnings.md`).
//!
//! [`Connector::look`] asks a service for a camera's picture and what it found in it
//! in one call (`CaptureAllFromCamera`), so every result is shown, kept and recorded
//! with the very picture it was computed from. Asked for separately, the picture and
//! the results are of different moments: on a camera whose view slid fifty pixels a
//! second, a box asked for 100 ms after the picture was 6 to 8 pixels out.
//!
//! A service belongs to a camera when its configuration names that camera, which
//! viam-server reports as the service's default camera.

use std::future::Future;

use crate::MachineError;
use crate::client::{Client, Image};
use crate::connector::{Connector, Current, Resource, Snapshot};
use crate::proto::viam::service::vision::v1 as vision;

/// The kind of resource a vision service is.
pub const VISION: &str = "rdk:service:vision";

/// The kind of resource a camera is.
const CAMERA: &str = "rdk:component:camera";

/// How long a vision service may take over one picture. A model run on a robot's CPU
/// can take a second or more, and a camera shown through it goes at its pace.
const VISION_PATIENCE: std::time::Duration = std::time::Duration::from_secs(10);

/// Something a vision service found in a picture, with a box around it.
#[derive(Debug, Clone, PartialEq)]
pub struct Detection {
    /// What the service says it is.
    pub label: String,
    /// How sure the service is, from 0 to 1.
    pub confidence: f64,
    /// The box's left, top, right and bottom edges in the picture's pixels, when the
    /// service gave all four.
    pub pixels: Option<[i64; 4]>,
    /// The same edges as fractions of the picture's width and height, when the service
    /// gave all four.
    pub fractions: Option<[f64; 4]>,
}

/// A label a vision service gave a whole picture.
#[derive(Debug, Clone, PartialEq)]
pub struct Classification {
    /// The label.
    pub label: String,
    /// How sure the service is, from 0 to 1.
    pub confidence: f64,
}

/// What one vision service found in one picture.
#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    /// The service's name in the machine's configuration.
    pub service: String,
    /// The things it found, each in a box, in the order it gave them.
    pub detections: Vec<Detection>,
    /// The labels it gave the whole picture, in the order it gave them.
    pub classifications: Vec<Classification>,
    /// Why it found nothing, when it failed. The picture was then taken without it.
    pub problem: Option<String>,
}

/// A vision service on the machine, and what it can do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisionService {
    /// Its name in the machine's configuration.
    pub name: String,
    /// Whether it finds things and puts boxes around them.
    pub detections: bool,
    /// Whether it labels whole pictures.
    pub classifications: bool,
    /// Whether it finds objects in a point cloud, as 3D segments.
    pub segments: bool,
    /// The camera it is for, when its configuration names one. It can still be asked
    /// about any camera.
    pub camera: Option<String>,
}

/// A picture, with what a vision service found in it.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    /// The picture, as [`Connector::images`] gives one: a single image, from the
    /// camera's first sensor.
    pub snapshot: Snapshot,
    /// What the service found in it, or why it could not say.
    pub seen: Seen,
}

impl Seen {
    fn failed(service: &str, problem: String) -> Self {
        Self {
            service: service.to_owned(),
            detections: Vec::new(),
            classifications: Vec::new(),
            problem: Some(problem),
        }
    }
}

impl From<vision::Detection> for Detection {
    fn from(d: vision::Detection) -> Self {
        let pixels = match (d.x_min, d.y_min, d.x_max, d.y_max) {
            (Some(left), Some(top), Some(right), Some(bottom)) => Some([left, top, right, bottom]),
            _ => None,
        };
        let fractions = match (
            d.x_min_normalized,
            d.y_min_normalized,
            d.x_max_normalized,
            d.y_max_normalized,
        ) {
            (Some(left), Some(top), Some(right), Some(bottom)) => Some([left, top, right, bottom]),
            _ => None,
        };
        Self {
            label: d.class_name,
            confidence: d.confidence,
            pixels,
            fractions,
        }
    }
}

impl From<vision::Classification> for Classification {
    fn from(c: vision::Classification) -> Self {
        Self {
            label: c.class_name,
            confidence: c.confidence,
        }
    }
}

impl Client {
    /// What the vision service called `name` can do, and the camera it is for.
    pub async fn vision_service(&self, name: &str) -> Result<VisionService, MachineError> {
        let reply: vision::GetPropertiesResponse = self
            .call(
                "/viam.service.vision.v1.VisionService/GetProperties",
                vision::GetPropertiesRequest {
                    name: name.to_owned(),
                    extra: None,
                },
            )
            .await?;
        Ok(VisionService {
            name: name.to_owned(),
            detections: reply.detections_supported,
            classifications: reply.classifications_supported,
            segments: reply.object_point_clouds_supported,
            camera: reply.default_camera.filter(|camera| !camera.is_empty()),
        })
    }

    /// A picture from `camera`, taken by the vision service called `service`, and what
    /// the service found in it. The picture is the camera's first sensor's; the
    /// service does not say which sensor that is, so `source` is left empty.
    pub async fn capture_all(
        &self,
        service: &str,
        camera: &str,
    ) -> Result<(Image, Seen), MachineError> {
        let reply: vision::CaptureAllFromCameraResponse = self
            .clone()
            .with_timeout(VISION_PATIENCE)
            .call(
                "/viam.service.vision.v1.VisionService/CaptureAllFromCamera",
                vision::CaptureAllFromCameraRequest {
                    name: service.to_owned(),
                    camera_name: camera.to_owned(),
                    return_image: true,
                    // A service that does only one of these gives none of the other.
                    return_classifications: true,
                    return_detections: true,
                    return_object_point_clouds: false,
                    return_detections_3d: false,
                    extra: None,
                },
            )
            .await?;
        let image = reply
            .image
            .filter(|image| !image.image.is_empty())
            .ok_or_else(|| MachineError::Protocol {
                what: format!("{service} sent no picture of {camera}"),
            })?;
        Ok((
            Image {
                source: String::new(),
                mime: image.mime_type,
                bytes: image.image,
            },
            Seen {
                service: service.to_owned(),
                detections: reply.detections.into_iter().map(Detection::from).collect(),
                classifications: reply
                    .classifications
                    .into_iter()
                    .map(Classification::from)
                    .collect(),
                problem: None,
            },
        ))
    }
}

impl Connector {
    /// Every vision service on the machine connected, by name, with what it can do and
    /// the camera it is for.
    pub fn vision_services(
        &self,
    ) -> impl Future<Output = Result<Vec<VisionService>, MachineError>> + Send + 'static {
        let current = self.current();
        async move {
            let current = current?;
            let mut asking = tokio::task::JoinSet::new();
            for resource in current.resources.iter().filter(|r| r.api == VISION) {
                let client = current.client.clone();
                let name = resource.name.clone();
                asking.spawn(async move { client.vision_service(&name).await });
            }
            let mut services = Vec::new();
            while let Some(answer) = asking.join_next().await {
                // A service that cannot say what it does is left out, not the rest.
                if let Ok(Ok(service)) = answer {
                    services.push(service);
                }
            }
            services.sort_by(|a, b| a.name.cmp(&b.name));
            Ok(services)
        }
    }

    /// A picture from the camera called `camera`, taken by the vision service called
    /// `service`, with what the service found in it, kept like those
    /// [`Connector::images`] takes. The picture is timed when it was asked for, since
    /// the service takes it first and then looks at it.
    ///
    /// When the service fails, the picture is taken from the camera without it, and
    /// [`Seen::problem`] says why; it is kept with that.
    pub fn look(
        &self,
        camera: &str,
        service: &str,
    ) -> impl Future<Output = Result<Look, MachineError>> + Send + 'static {
        let checked = self
            .current()
            .and_then(|current| check_look(&current.resources, camera, service).map(|()| current));
        let camera = camera.to_owned();
        let service = service.to_owned();
        async move { look_now(&checked?, &camera, &service).await }
    }
}

/// Whether `camera` is a camera and `service` a vision service among `resources`.
pub(crate) fn check_look(
    resources: &[Resource],
    camera: &str,
    service: &str,
) -> Result<(), MachineError> {
    let api_of = |name: &str| {
        resources
            .iter()
            .find(|r| r.name == name)
            .map(|r| r.api.as_str())
    };
    match (api_of(camera), api_of(service)) {
        (Some(api), _) if api != CAMERA => Err(MachineError::InvalidCommand {
            reason: format!("{camera} is a {api}, which has no pictures"),
        }),
        (None, _) => Err(MachineError::InvalidCommand {
            reason: format!("{camera} is not on the machine"),
        }),
        (_, Some(api)) if api != VISION => Err(MachineError::InvalidCommand {
            reason: format!("{service} is a {api}, not a vision service"),
        }),
        (_, None) => Err(MachineError::InvalidCommand {
            reason: format!("{service} is not on the machine"),
        }),
        _ => Ok(()),
    }
}

/// Has `service` take `camera`'s picture and say what it found, and keeps both, as
/// [`Connector::look`] does once it has checked what it was given.
pub(crate) async fn look_now(
    current: &Current,
    camera: &str,
    service: &str,
) -> Result<Look, MachineError> {
    let sensors = match current.sensors(camera) {
        Some(sensors) => sensors,
        // The service's picture does not say which sensor took it.
        None => current
            .take(camera, None)
            .await?
            .images
            .into_iter()
            .map(|i| i.source)
            .collect(),
    };
    let asked = now_ns();
    let captured = current.client.capture_all(service, camera).await;
    let without = current.ask(camera, None);
    let look = seen_or_why(captured, service, without, |mut image, seen| {
        image.source = sensors.first().cloned().unwrap_or_default();
        Look {
            snapshot: Snapshot {
                t_ns: asked,
                images: vec![image],
            },
            seen,
        }
    })
    .await?;
    // Kept once, with what was found or why nothing was, which is what is shown.
    if let Some(image) = look.snapshot.images.first() {
        current.keep_seen(camera, look.snapshot.t_ns, image, &look.seen);
    }
    Ok(look)
}

/// What a look gives: the service's picture and results when it answered, else the
/// camera's own picture and why the service did not.
async fn seen_or_why(
    captured: Result<(Image, Seen), MachineError>,
    service: &str,
    without: impl Future<Output = Result<Snapshot, MachineError>>,
    taken: impl FnOnce(Image, Seen) -> Look,
) -> Result<Look, MachineError> {
    match captured {
        Ok((image, seen)) => Ok(taken(image, seen)),
        Err(problem) => {
            let snapshot = without.await?;
            Ok(Look {
                snapshot,
                seen: Seen::failed(service, problem.to_string()),
            })
        }
    }
}

fn now_ns() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_nanos()).ok())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detection() -> vision::Detection {
        vision::Detection {
            x_min: Some(80),
            y_min: Some(120),
            x_max: Some(239),
            y_max: Some(279),
            confidence: 0.92,
            class_name: "cup".to_owned(),
            x_min_normalized: Some(0.125),
            y_min_normalized: Some(0.25),
            x_max_normalized: Some(0.375),
            y_max_normalized: Some(0.5),
        }
    }

    fn picture(source: &str) -> Image {
        Image {
            source: source.to_owned(),
            mime: "image/jpeg".to_owned(),
            bytes: vec![0xff, 0xd8, 0xff],
        }
    }

    #[test]
    fn a_detection_should_keep_its_box_in_pixels_and_in_fractions() {
        let d = Detection::from(detection());

        assert_eq!(d.label, "cup");
        assert_eq!(d.confidence, 0.92);
        assert_eq!(d.pixels, Some([80, 120, 239, 279]));
        assert_eq!(d.fractions, Some([0.125, 0.25, 0.375, 0.5]));
    }

    #[test]
    fn a_box_missing_an_edge_should_not_be_given() {
        let d = Detection::from(vision::Detection {
            y_max: None,
            x_min_normalized: None,
            ..detection()
        });

        assert_eq!((d.pixels, d.fractions), (None, None));
    }

    #[tokio::test]
    async fn a_look_should_give_what_the_service_found_with_its_picture() {
        let found = Seen {
            service: "finder".to_owned(),
            detections: vec![Detection::from(detection())],
            classifications: Vec::new(),
            problem: None,
        };
        let without = async { Err(MachineError::NotConnected) };

        let look = seen_or_why(
            Ok((picture(""), found.clone())),
            "finder",
            without,
            |image, seen| Look {
                snapshot: Snapshot {
                    t_ns: 5,
                    images: vec![image],
                },
                seen,
            },
        )
        .await
        .expect("looks");

        assert_eq!(look.seen, found);
        assert_eq!(look.snapshot.t_ns, 5);
    }

    #[tokio::test]
    async fn a_look_should_show_the_camera_and_say_why_when_the_service_fails() {
        let without = async {
            Ok(Snapshot {
                t_ns: 7,
                images: vec![picture("color")],
            })
        };

        let look = seen_or_why(
            Err(MachineError::Call {
                method: "CaptureAllFromCamera".to_owned(),
                reason: "model not loaded".to_owned(),
            }),
            "finder",
            without,
            |_, _| unreachable!("the service failed"),
        )
        .await
        .expect("still looks");

        assert_eq!(look.snapshot.images, [picture("color")]);
        assert_eq!(
            look.seen,
            Seen {
                service: "finder".to_owned(),
                detections: Vec::new(),
                classifications: Vec::new(),
                problem: Some("CaptureAllFromCamera failed: model not loaded".to_owned()),
            }
        );
    }

    #[tokio::test]
    async fn a_look_should_fail_when_neither_the_service_nor_the_camera_answers() {
        let without = async { Err(MachineError::NotConnected) };

        let look = seen_or_why(
            Err(MachineError::NotConnected),
            "finder",
            without,
            |_, _| unreachable!("the service failed"),
        )
        .await;

        assert_eq!(look, Err(MachineError::NotConnected));
    }
}
