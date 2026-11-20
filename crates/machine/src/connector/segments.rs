//! A vision service's 3D segments through the connector: taken when asked for, paced,
//! read off the async threads, and kept for looking back.
//!
//! Like a camera's cloud, segments are taken only when something asks: the operator
//! looking at the Scene. A segmenter reads the camera's whole cloud each time, which
//! costs the robot's computer, so asking is paced to at most
//! [`SEGMENTS_PER_SECOND`] a camera however many views ask, and never faster than the
//! service answers, since each view asks again only once answered. One answer every
//! [`KEEP_EVERY_NS`](disrupt_engine::cloud::KEEP_EVERY_NS) a camera is kept, thinned
//! to [`KEPT_POINTS`](disrupt_engine::cloud::KEPT_POINTS) in all, within
//! [`SEGMENT_MEMORY`](disrupt_engine::segments::SEGMENT_MEMORY), and forgotten when
//! another machine is connected to.

use std::collections::HashMap;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use disrupt_engine::segments::SegmentStore;
use tokio::time::Instant;

use super::{Connector, now_ns};
use crate::frames::Geometry;
use crate::segments::{Segments, segments_of};
use crate::vision::check_look;
use crate::{MachineError, VisionService};

/// The most times a second a camera's segments are asked for, whoever asks.
pub const SEGMENTS_PER_SECOND: u32 = 10;

/// The segments kept, and when each camera may next be asked.
#[derive(Default)]
pub(super) struct SegmentBook {
    store: SegmentStore<Geometry>,
    next: HashMap<String, Instant>,
}

impl SegmentBook {
    /// How long to wait before asking `camera` at `now`, and books that turn, so asks
    /// for one camera are at least a pace apart.
    fn turn(&mut self, camera: &str, now: Instant) -> Duration {
        let gap = Duration::from_secs(1) / SEGMENTS_PER_SECOND;
        let at = self.next.get(camera).map_or(now, |&next| next.max(now));
        self.next.insert(camera.to_owned(), at + gap);
        at - now
    }

    pub(super) fn clear(&mut self) {
        self.store.clear();
        self.next.clear();
    }
}

/// What a vision service found in a camera's view, as taken.
#[derive(Debug, Clone)]
pub struct TakenSegments {
    /// When it was taken, in nanoseconds since 1970 by this computer's clock: halfway
    /// between asking and hearing back, as for clouds.
    pub t_ns: i64,
    /// Every object, its points whole, ready to thin for a view.
    pub segments: Arc<Segments>,
    /// The copy kept to look back at, thinned, when this answer was one to keep; the
    /// one to record.
    pub kept: Option<Arc<Segments>>,
}

impl Connector {
    /// The objects the vision service called `service` finds in the view of the camera
    /// called `camera` now, waiting for the camera's turn first (see the module). Not
    /// placed among stops, since looking moves nothing.
    pub fn segments(
        &self,
        camera: &str,
        service: &str,
    ) -> impl Future<Output = Result<TakenSegments, MachineError>> + Send + 'static {
        let checked = self
            .current()
            .and_then(|current| check_look(&current.resources, camera, service).map(|()| current));
        let camera = camera.to_owned();
        let service = service.to_owned();
        async move {
            let current = checked?;
            let shared = Arc::clone(&current.shared);
            let wait = shared
                .segments
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .turn(&camera, Instant::now());
            tokio::time::sleep(wait).await;
            let asked = now_ns();
            let objects = current
                .client
                .object_point_clouds(&service, &camera)
                .await?;
            let answered = now_ns();
            let t_ns = asked + (answered - asked) / 2;
            let due = shared
                .segments
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .store
                .due(&camera, t_ns);
            let read_for = camera.clone();
            let (segments, kept) = tokio::task::spawn_blocking(move || {
                let segments = segments_of(&service, &read_for, objects)?;
                let kept = if due {
                    Some(Arc::new(segments.kept().map_err(|e| {
                        MachineError::Protocol {
                            what: format!("an object's points with {e}"),
                        }
                    })?))
                } else {
                    None
                };
                Ok::<_, MachineError>((Arc::new(segments), kept))
            })
            .await
            .map_err(|_| MachineError::Protocol {
                what: "objects whose points could not be read".to_owned(),
            })??;
            // Kept for looking back, unless another was kept meanwhile or the machine
            // changed while they were taken.
            let kept = kept.filter(|kept| {
                let mut book = shared
                    .segments
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                let keep =
                    shared.lock().generation == current.generation && book.store.due(&camera, t_ns);
                if keep {
                    book.store.add(&camera, t_ns, Arc::clone(kept));
                }
                keep
            });
            Ok(TakenSegments {
                t_ns,
                segments,
                kept,
            })
        }
    }

    /// The newest segments of `camera` kept at or before `at_ns`, and when they were
    /// taken.
    pub fn segments_at(&self, camera: &str, at_ns: i64) -> Option<(i64, Arc<Segments>)> {
        self.shared
            .segments
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .store
            .at(camera, at_ns)
    }

    /// Each camera that a vision service able to segment in 3D names as its own, with
    /// those services by name, cameras and services in name order. A service that
    /// names no camera is left out, though it could be asked about any.
    pub fn segmenters(
        &self,
    ) -> impl Future<Output = Result<Vec<(String, Vec<String>)>, MachineError>> + Send + 'static
    {
        let services = self.vision_services();
        async move { Ok(segmenters_of(services.await?)) }
    }
}

/// The cameras of `services` that segment in 3D, as [`Connector::segmenters`] gives them.
fn segmenters_of(services: Vec<VisionService>) -> Vec<(String, Vec<String>)> {
    let mut by_camera: Vec<(String, Vec<String>)> = Vec::new();
    for service in services.into_iter().filter(|s| s.segments) {
        let Some(camera) = service.camera else {
            continue;
        };
        match by_camera.iter_mut().find(|(c, _)| *c == camera) {
            Some((_, names)) => names.push(service.name),
            None => by_camera.push((camera, vec![service.name])),
        }
    }
    by_camera.sort_by(|a, b| a.0.cmp(&b.0));
    for (_, names) in &mut by_camera {
        names.sort();
    }
    by_camera
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service(name: &str, segments: bool, camera: Option<&str>) -> VisionService {
        VisionService {
            name: name.to_owned(),
            detections: !segments,
            classifications: false,
            segments,
            camera: camera.map(str::to_owned),
        }
    }

    #[test]
    fn segmenters_should_list_each_camera_with_the_services_that_segment_it() {
        let services = vec![
            service("zeta", true, Some("cam1")),
            service("detector", false, Some("cam1")),
            service("alpha", true, Some("cam1")),
            service("other", true, Some("cam0")),
            service("anywhere", true, None),
        ];

        assert_eq!(
            segmenters_of(services),
            [
                ("cam0".to_owned(), vec!["other".to_owned()]),
                (
                    "cam1".to_owned(),
                    vec!["alpha".to_owned(), "zeta".to_owned()]
                ),
            ]
        );
    }

    #[test]
    fn turn_should_not_wait_for_a_camera_asked_for_the_first_time() {
        let mut book = SegmentBook::default();

        assert_eq!(book.turn("cam1", Instant::now()), Duration::ZERO);
    }

    #[test]
    fn turn_should_space_asks_for_one_camera_a_pace_apart() {
        let mut book = SegmentBook::default();
        let now = Instant::now();
        let gap = Duration::from_secs(1) / SEGMENTS_PER_SECOND;

        let waits = [
            book.turn("cam1", now),
            book.turn("cam1", now),
            book.turn("cam1", now),
        ];

        assert_eq!(waits, [Duration::ZERO, gap, gap * 2]);
    }

    #[test]
    fn turn_should_not_wait_once_a_pace_has_passed() {
        let mut book = SegmentBook::default();
        let now = Instant::now();
        let gap = Duration::from_secs(1) / SEGMENTS_PER_SECOND;
        book.turn("cam1", now);

        assert_eq!(book.turn("cam1", now + gap * 3), Duration::ZERO);
    }

    #[test]
    fn turn_should_pace_each_camera_on_its_own() {
        let mut book = SegmentBook::default();
        let now = Instant::now();
        book.turn("cam1", now);

        assert_eq!(book.turn("cam2", now), Duration::ZERO);
    }

    #[test]
    fn clear_should_forget_when_cameras_were_asked() {
        let mut book = SegmentBook::default();
        let now = Instant::now();
        book.turn("cam1", now);

        book.clear();

        assert_eq!(book.turn("cam1", now), Duration::ZERO);
    }
}
