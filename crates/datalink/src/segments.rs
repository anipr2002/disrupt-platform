//! What a vision service found in 3D, thinned for a view, and which cameras have such a
//! service.
//!
//! One binary message carries one answer: the objects as JSON, which a renderer reads
//! once, then every object's points in one run, so a renderer can view them as one
//! `Float32Array` on the message itself and hand each object's stretch of it to the GPU
//! without copying. Decoded by `apps/desktop/src/lib/datalink/segments.ts`; change both
//! together, and change the magic number when the layout changes. Everything is little
//! endian:
//!
//! | Offset | Size | What |
//! |---|---|---|
//! | 0 | 4 | magic, `DSG1` |
//! | 4 | 4 | the request's id |
//! | 8 | 8 | when they were taken, nanoseconds since 1970, signed |
//! | 16 | 4 | J, the length of the JSON |
//! | 20 | J | JSON, UTF-8: `{"service","objects":[{"label","frame","geometries":[…],"points","of","voxel_m"}]}`; `points` is how many of the object's points follow, `of` how many it had, and `geometries` are as the frame system gives them, in millimetres |
//! | 20 + J | 0 to 3 | zeros, so the points start on a four-byte boundary |
//! | after them | 12 N | x, y and z of each point, metres, `f32`: the first object's, then the next's |
//!
//! Points are sent without their colours: the Scene colours each object as one, so its
//! points stand out from the camera's own cloud, which they are part of.

use std::sync::Arc;

use disrupt_engine::cloud::Thinned;
use disrupt_machine::{Connector, Geometry, MachineError, Segments};
use disrupt_recorder::Replay;
use serde::Serialize;
use serde_json::json;

use crate::cloud::budget;
use crate::protocol::{Link, Reply};

/// The first four bytes of a segments message: `DSG1`.
pub(crate) const SEGMENTS_MAGIC: u32 = u32::from_le_bytes(*b"DSG1");

/// The size of the header before the JSON.
const HEADER_LEN: usize = 20;

/// One object, as the message's JSON lists it.
#[derive(Debug, Serialize)]
struct WireObject<'a> {
    label: &'a str,
    frame: &'a str,
    geometries: &'a [Geometry],
    points: usize,
    of: usize,
    voxel_m: f32,
}

#[derive(Debug, Serialize)]
struct WireSegments<'a> {
    service: &'a str,
    objects: Vec<WireObject<'a>>,
}

/// One segments message, answering request `id`, for `segments` taken at `t_ns` whose
/// objects' points were thinned to `thinned`, one for each object in order.
pub(crate) fn encode_segments(
    id: u32,
    t_ns: i64,
    segments: &Segments,
    thinned: &[Thinned],
) -> Vec<u8> {
    let wire = WireSegments {
        service: &segments.service,
        objects: segments
            .objects
            .iter()
            .zip(thinned)
            .map(|(object, thinned)| WireObject {
                label: &object.label,
                frame: &object.frame,
                geometries: &object.geometries,
                points: thinned.points.positions.len(),
                of: thinned.of,
                voxel_m: thinned.voxel_m,
            })
            .collect(),
    };
    // Plain strings and numbers, which always serialise.
    let header = serde_json::to_vec(&wire).unwrap_or_default();
    let padding = (4 - (HEADER_LEN + header.len()) % 4) % 4;
    let points: usize = thinned.iter().map(|t| t.points.positions.len()).sum();
    let mut out = Vec::with_capacity(HEADER_LEN + header.len() + padding + points * 12);
    out.extend_from_slice(&SEGMENTS_MAGIC.to_le_bytes());
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&t_ns.to_le_bytes());
    // A header of more than four gigabytes would be a bug far upstream.
    out.extend_from_slice(
        &u32::try_from(header.len())
            .unwrap_or(u32::MAX)
            .to_le_bytes(),
    );
    out.extend_from_slice(&header);
    out.extend(std::iter::repeat_n(0, padding));
    for thinned in thinned {
        for position in &thinned.points.positions {
            for v in position {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
    }
    out
}

/// `segments`, taken at `t_ns`, thinned to `points` in all and encoded on a blocking
/// thread, since objects can hold a million points between them.
async fn thinned(
    id: u32,
    t_ns: i64,
    segments: Arc<Segments>,
    points: usize,
) -> Result<Vec<u8>, String> {
    tokio::task::spawn_blocking(move || {
        let thinned = segments.thin(budget(points));
        encode_segments(id, t_ns, &segments, &thinned)
    })
    .await
    .map_err(|_| "thinning the objects' points failed".to_owned())
}

/// What `service` finds in the live machine's `camera` now. The copy the machine
/// connection keeps of it, when it keeps one, is recorded.
pub(crate) async fn taken(
    link: &Link,
    id: u32,
    camera: &str,
    service: &str,
    points: usize,
) -> Result<Vec<u8>, String> {
    let taken = link
        .connector
        .segments(camera, service)
        .await
        .map_err(|e| e.to_string())?;
    if let Some(kept) = &taken.kept {
        link.recordings.segments(camera, taken.t_ns, kept);
    }
    thinned(id, taken.t_ns, taken.segments, points).await
}

/// The newest segments of `camera` kept by `at_ns`.
pub(crate) async fn kept(
    connector: &Connector,
    id: u32,
    camera: &str,
    at_ns: &str,
    points: usize,
) -> Result<Vec<u8>, String> {
    let at_ns: i64 = at_ns
        .parse()
        .map_err(|_| "at_ns must be an integer in a string".to_owned())?;
    let (t_ns, segments) = connector.segments_at(camera, at_ns).ok_or_else(|| {
        format!(
            "no objects found in {camera} by then are kept: they are kept while the Scene shows them"
        )
    })?;
    thinned(id, t_ns, segments, points).await
}

/// The newest segments of `camera` by `at_ns` in a recording, or by its end.
pub(crate) async fn replayed(
    replay: Arc<Replay>,
    id: u32,
    camera: String,
    at_ns: Option<String>,
    points: usize,
) -> Result<Vec<u8>, String> {
    let at_ns = match at_ns {
        None => replay.span().map_or(0, |(_, end)| end),
        Some(raw) => raw
            .parse()
            .map_err(|_| "at_ns must be an integer in a string".to_owned())?,
    };
    let name = camera.clone();
    let found = tokio::task::spawn_blocking(move || replay.segments(&camera, at_ns))
        .await
        .map_err(|_| "reading the objects failed".to_owned())?
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("no objects had been found in {name} by then"))?;
    thinned(id, found.t_ns, Arc::new(found.segments), points).await
}

/// One camera and the services that segment its view, as a `segmenters` reply lists
/// them.
#[derive(Debug, Serialize, PartialEq, Eq)]
struct WireSegmenter {
    camera: String,
    services: Vec<String>,
}

fn error(id: u32, message: impl std::fmt::Display) -> Reply {
    Reply::Text(json!({ "type": "error", "id": id, "message": message.to_string() }).to_string())
}

/// The `segmenters` reply of the live machine: each camera that a service segmenting
/// in 3D names as its own, with those services.
pub(crate) fn segmenters_reply(
    id: u32,
    found: Result<Vec<(String, Vec<String>)>, MachineError>,
) -> Reply {
    match found {
        Ok(found) => {
            let cameras: Vec<WireSegmenter> = found
                .into_iter()
                .map(|(camera, services)| WireSegmenter { camera, services })
                .collect();
            Reply::Text(json!({ "type": "segmenters", "id": id, "cameras": cameras }).to_string())
        }
        Err(e) => error(id, e),
    }
}

/// The `segmenters` reply of a recording played back: each camera it holds segments
/// of, with no services, since none can be asked.
pub(crate) fn recorded_segmenters(id: u32, cameras: Vec<String>) -> Reply {
    let cameras: Vec<WireSegmenter> = cameras
        .into_iter()
        .map(|camera| WireSegmenter {
            camera,
            services: Vec::new(),
        })
        .collect();
    Reply::Text(json!({ "type": "segmenters", "id": id, "cameras": cameras }).to_string())
}

#[cfg(test)]
mod tests {
    use disrupt_engine::cloud::{Cloud, Points};
    use disrupt_engine::segments::Segment;
    use disrupt_machine::{Placement, Rotation, Shape};

    use super::*;

    fn segments() -> Segments {
        let cloud = |positions: Vec<[f32; 3]>| {
            Arc::new(
                Cloud::new(Points {
                    positions,
                    colours: None,
                })
                .expect("no colours"),
            )
        };
        Segments {
            service: "segmenter".to_owned(),
            objects: vec![
                Segment {
                    label: "crate".to_owned(),
                    frame: "cam".to_owned(),
                    geometries: vec![Geometry {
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
                            z: 40.0,
                        },
                    }],
                    cloud: cloud(vec![[0.5, -1.0, 2.0], [3.0, 4.0, 5.0]]),
                },
                Segment {
                    label: String::new(),
                    frame: "cam".to_owned(),
                    geometries: Vec::new(),
                    cloud: cloud(vec![[6.0, 7.0, 8.0]]),
                },
            ],
        }
    }

    fn whole(segments: &Segments) -> Vec<Thinned> {
        segments.thin(usize::MAX)
    }

    fn u32_at(bytes: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4 bytes"))
    }

    fn header(bytes: &[u8]) -> serde_json::Value {
        let length = u32_at(bytes, 16) as usize;
        serde_json::from_slice(&bytes[HEADER_LEN..HEADER_LEN + length]).expect("JSON")
    }

    fn points_at(bytes: &[u8]) -> usize {
        let length = u32_at(bytes, 16) as usize;
        (HEADER_LEN + length).div_ceil(4) * 4
    }

    #[test]
    fn encode_segments_should_start_with_its_magic_id_and_time() {
        let found = segments();

        let bytes = encode_segments(3, 77, &found, &whole(&found));

        assert_eq!(
            (
                u32_at(&bytes, 0),
                u32_at(&bytes, 4),
                i64::from_le_bytes(bytes[8..16].try_into().expect("8 bytes"))
            ),
            (SEGMENTS_MAGIC, 3, 77)
        );
    }

    #[test]
    fn encode_segments_should_describe_each_object_in_its_json() {
        let found = segments();

        let bytes = encode_segments(3, 77, &found, &whole(&found));

        assert_eq!(
            header(&bytes),
            json!({ "service": "segmenter", "objects": [
                { "label": "crate", "frame": "cam", "points": 2, "of": 2, "voxel_m": 0.0,
                  "geometries": [{ "label": "crate",
                    "center": { "x": 10.0, "y": 20.0, "z": 600.0,
                                "rotation": { "w": 1.0, "x": 0.0, "y": 0.0, "z": 0.0 } },
                    "shape": { "kind": "box", "x": 200.0, "y": 100.0, "z": 40.0 } }] },
                { "label": "", "frame": "cam", "points": 1, "of": 1, "voxel_m": 0.0,
                  "geometries": [] }
            ] })
        );
    }

    #[test]
    fn encode_segments_should_put_every_objects_points_after_the_json_on_a_four_byte_boundary() {
        let found = segments();

        let bytes = encode_segments(3, 77, &found, &whole(&found));

        let at = points_at(&bytes);
        assert_eq!(at % 4, 0);
        let floats: Vec<f32> = bytes[at..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        // The crate's two points in Z order, then the other's one.
        assert_eq!(floats.len(), 9);
        assert_eq!(&floats[6..], [6.0, 7.0, 8.0]);
    }

    #[tokio::test]
    async fn thinned_should_send_at_most_the_points_asked_for_in_all() {
        let positions: Vec<[f32; 3]> = (0..1_000)
            .map(|i| [(i % 10) as f32, (i / 10 % 10) as f32, (i / 100) as f32])
            .collect();
        let mut found = segments();
        found.objects[0].cloud = Arc::new(
            Cloud::new(Points {
                positions,
                colours: None,
            })
            .expect("no colours"),
        );

        let bytes = thinned(4, 5, Arc::new(found), 100).await.expect("thins");

        let objects = header(&bytes)["objects"].clone();
        let sent = objects[0]["points"].as_u64().expect("a count")
            + objects[1]["points"].as_u64().expect("a count");
        assert!(sent <= 100 && sent > 50, "{sent} sent");
        assert_eq!(objects[0]["of"], 1_000);
        assert_eq!(bytes.len(), points_at(&bytes) + sent as usize * 12);
    }

    fn text(reply: Reply) -> serde_json::Value {
        match reply {
            Reply::Text(text) => serde_json::from_str(&text).expect("JSON"),
            Reply::Binary(_) => panic!("a text reply"),
        }
    }

    #[test]
    fn segmenters_reply_should_list_each_camera_with_its_services() {
        let reply = segmenters_reply(
            9,
            Ok(vec![("cam".to_owned(), vec!["segmenter".to_owned()])]),
        );

        assert_eq!(
            text(reply),
            json!({ "type": "segmenters", "id": 9,
                    "cameras": [{ "camera": "cam", "services": ["segmenter"] }] })
        );
    }

    #[test]
    fn segmenters_reply_should_say_why_it_cannot_list_them() {
        let reply = segmenters_reply(9, Err(MachineError::NotConnected));

        assert_eq!(
            text(reply),
            json!({ "type": "error", "id": 9, "message": "not connected to a machine" })
        );
    }

    #[test]
    fn recorded_segmenters_should_list_the_cameras_with_no_services() {
        let reply = recorded_segmenters(9, vec!["cam".to_owned()]);

        assert_eq!(
            text(reply),
            json!({ "type": "segmenters", "id": 9,
                    "cameras": [{ "camera": "cam", "services": [] }] })
        );
    }

    /// The bytes in `fixtures/segments.bin` are what the renderer's decoder is tested
    /// against. After a deliberate change to the layout, regenerate them with
    /// `UPDATE_FIXTURES=1 cargo test -p disrupt-datalink fixture`, and update the
    /// decoder and its expectations in the same change.
    #[test]
    fn encode_segments_should_match_the_fixture_shared_with_the_decoder() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/segments.bin");
        let found = segments();
        let bytes = encode_segments(7, 1_763_000_000_123_456_789, &found, &whole(&found));
        if std::env::var_os("UPDATE_FIXTURES").is_some() {
            std::fs::write(path, &bytes).expect("the fixture can be written");
        }

        let stored = std::fs::read(path).expect("the fixture exists");

        assert_eq!(bytes, stored);
    }
}
