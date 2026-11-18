//! Answers about a machine's vision services: which are for a camera, and a picture
//! taken through one, with what it found.

use disrupt_machine::{Look, MachineError, VisionService};
use serde::Serialize;
use serde_json::json;

use crate::picture::encode_seen_picture;
use crate::protocol::{Link, Reply};

/// A vision service, as a `vision` reply lists it.
#[derive(Debug, Serialize, PartialEq, Eq)]
struct WireService<'a> {
    name: &'a str,
    detections: bool,
    classifications: bool,
    segments: bool,
}

fn error(id: u32, message: impl std::fmt::Display) -> Reply {
    Reply::Text(json!({ "type": "error", "id": id, "message": message.to_string() }).to_string())
}

/// The `vision` reply: the services whose own camera is `camera`, by name. A service
/// that names no camera, or another, is not listed, though it could be asked.
pub(crate) fn services_reply(
    id: u32,
    camera: &str,
    services: Result<Vec<VisionService>, MachineError>,
) -> Reply {
    match services {
        Ok(services) => {
            let listed: Vec<WireService<'_>> = services
                .iter()
                .filter(|s| s.camera.as_deref() == Some(camera))
                .map(|s| WireService {
                    name: &s.name,
                    detections: s.detections,
                    classifications: s.classifications,
                    segments: s.segments,
                })
                .collect();
            Reply::Text(json!({ "type": "vision", "id": id, "services": listed }).to_string())
        }
        Err(e) => error(id, e),
    }
}

/// The `vision` reply of a recording played back, whose cameras cannot be asked.
pub(crate) fn no_services(id: u32) -> Reply {
    Reply::Text(json!({ "type": "vision", "id": id, "services": [] }).to_string())
}

/// A picture a vision service took, with what it found, noted for the recording
/// because the operator is being shown it.
pub(crate) fn seen_shown(
    link: &Link,
    id: u32,
    camera: &str,
    look: Result<Look, MachineError>,
) -> Reply {
    let look = match look {
        Ok(look) => look,
        Err(e) => return error(id, e),
    };
    let Some(image) = look.snapshot.images.first() else {
        return error(id, "the camera sent no pictures");
    };
    link.recordings
        .seen_picture(camera, look.snapshot.t_ns, image, &look.seen);
    let sources = look
        .snapshot
        .images
        .iter()
        .map(|i| i.source.as_str())
        .collect();
    Reply::Binary(encode_seen_picture(
        id,
        look.snapshot.t_ns,
        image,
        sources,
        Some(&look.seen),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service(name: &str, camera: Option<&str>) -> VisionService {
        VisionService {
            name: name.to_owned(),
            detections: true,
            classifications: false,
            segments: false,
            camera: camera.map(str::to_owned),
        }
    }

    fn json(reply: Reply) -> serde_json::Value {
        match reply {
            Reply::Text(text) => serde_json::from_str(&text).expect("JSON"),
            Reply::Binary(_) => panic!("a text reply"),
        }
    }

    #[test]
    fn services_reply_should_list_only_the_services_for_the_camera() {
        let services = vec![
            service("finder", Some("cam1")),
            service("other", Some("cam2")),
            service("anywhere", None),
        ];

        let reply = services_reply(4, "cam1", Ok(services));

        assert_eq!(
            json(reply),
            json!({ "type": "vision", "id": 4, "services": [
                { "name": "finder", "detections": true, "classifications": false, "segments": false }
            ] })
        );
    }

    #[test]
    fn services_reply_should_say_why_it_cannot_list_them() {
        let reply = services_reply(4, "cam1", Err(MachineError::NotConnected));

        assert_eq!(
            json(reply),
            json!({ "type": "error", "id": 4, "message": "not connected to a machine" })
        );
    }
}
