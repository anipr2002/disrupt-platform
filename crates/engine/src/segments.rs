//! A vision service's 3D segments: kept by time, and thinned to what a view can show.
//!
//! A 3D segmenter (`GetObjectPointClouds` on a vision service) looks at a camera's
//! point cloud and answers with the objects it found in it, each its own small cloud
//! with shapes around it, such as a labelled box. One answer is a [`Segmented`]: the
//! objects, in the order the service gave them.
//!
//! The rule for clouds holds for segments too: **a view gets at most as many points as
//! it asks for.** The view's budget is shared between the objects in proportion to
//! their sizes, and each is thinned on its own voxel grid ([`Cloud::thin`]), so a small
//! object near a large one keeps its shape, and all of them together never pass the
//! budget.
//!
//! [`SegmentStore`] keeps answers by time, oldest first, within a set amount of memory,
//! as [`Clouds`](crate::cloud::Clouds) keeps clouds: at most one every
//! [`KEEP_EVERY_NS`] a camera, each thinned to [`KEPT_POINTS`] in all.
//!
//! What a service says of each object besides its points, its shapes, is the caller's
//! type `G`, so the engine stays free of any one machine's idea of a shape.

use std::collections::VecDeque;
use std::sync::Arc;

use crate::cloud::{Cloud, CloudError, KEEP_EVERY_NS, KEPT_POINTS, Thinned};

/// How much memory the segments kept may take: at least half a minute of a camera
/// whose objects fill the [`KEPT_POINTS`] kept twice a second.
pub const SEGMENT_MEMORY: usize = 64 * 1024 * 1024;

/// One object a segmenter found.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment<G> {
    /// What the service calls it, or empty when it gave no label.
    pub label: String,
    /// The frame its points and shapes are in, as the service named it.
    pub frame: String,
    /// The shapes the service put around it, in that frame.
    pub geometries: Vec<G>,
    /// Its points, in metres in that frame.
    pub cloud: Arc<Cloud>,
}

/// Everything one vision service found in one camera's view at one moment.
#[derive(Debug, Clone, PartialEq)]
pub struct Segmented<G> {
    /// The vision service's name in the machine's configuration.
    pub service: String,
    /// The objects, in the order the service gave them.
    pub objects: Vec<Segment<G>>,
}

impl<G> Segmented<G> {
    /// How many points the objects have in all.
    pub fn points(&self) -> usize {
        self.objects.iter().map(|o| o.cloud.len()).sum()
    }

    /// Roughly how much memory it takes, in bytes.
    pub fn bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.service.len()
            + self
                .objects
                .iter()
                .map(|o| {
                    std::mem::size_of::<Segment<G>>()
                        + o.label.len()
                        + o.frame.len()
                        + o.geometries.len() * std::mem::size_of::<G>()
                        + o.cloud.bytes()
                })
                .sum::<usize>()
    }

    /// Each object's points, at most `budget` of them in all, as the module explains.
    /// In the order of the objects.
    pub fn thin(&self, budget: usize) -> Vec<Thinned> {
        let sizes: Vec<usize> = self.objects.iter().map(|o| o.cloud.len()).collect();
        share(budget, &sizes)
            .into_iter()
            .zip(&self.objects)
            .map(|(each, object)| object.cloud.thin(each))
            .collect()
    }

    /// A copy whose objects have at most [`KEPT_POINTS`] points in all, to keep for
    /// looking back and to record.
    ///
    /// # Errors
    ///
    /// None in practice: a thinned cloud pairs its colours as the cloud it came from did.
    pub fn kept(&self) -> Result<Self, CloudError>
    where
        G: Clone,
    {
        let objects = self
            .thin(KEPT_POINTS)
            .into_iter()
            .zip(&self.objects)
            .map(|(thinned, object)| {
                Ok(Segment {
                    label: object.label.clone(),
                    frame: object.frame.clone(),
                    geometries: object.geometries.clone(),
                    cloud: Arc::new(Cloud::new(thinned.points)?),
                })
            })
            .collect::<Result<_, CloudError>>()?;
        Ok(Self {
            service: self.service.clone(),
            objects,
        })
    }
}

/// `budget` points shared between objects of `sizes` points, in proportion to their
/// sizes, rounded down, so the shares never add up to more than the budget. An object
/// that fits whole within its share is given exactly its size.
pub fn share(budget: usize, sizes: &[usize]) -> Vec<usize> {
    let total: usize = sizes.iter().sum();
    if total <= budget {
        return sizes.to_vec();
    }
    sizes
        .iter()
        // In u128, since a million points times a million cannot overflow it.
        .map(|&size| (budget as u128 * size as u128 / total as u128) as usize)
        .collect()
}

/// One answer kept.
#[derive(Debug)]
struct Kept<G> {
    t_ns: i64,
    camera: String,
    segmented: Arc<Segmented<G>>,
}

/// What vision services found in a machine's cameras, by time, within a set amount of
/// memory.
#[derive(Debug)]
pub struct SegmentStore<G> {
    limit: usize,
    bytes: usize,
    kept: VecDeque<Kept<G>>,
}

impl<G> Default for SegmentStore<G> {
    fn default() -> Self {
        Self::with_limit(SEGMENT_MEMORY)
    }
}

impl<G> SegmentStore<G> {
    /// Keeps at most `limit` bytes of segments.
    pub fn with_limit(limit: usize) -> Self {
        Self {
            limit,
            bytes: 0,
            kept: VecDeque::new(),
        }
    }

    /// Whether what a service found in `camera` at `t_ns` should be kept: nothing of
    /// that camera is kept from less than [`KEEP_EVERY_NS`] before then.
    pub fn due(&self, camera: &str, t_ns: i64) -> bool {
        self.kept
            .iter()
            .rev()
            .find(|k| k.camera == camera)
            .is_none_or(|newest| t_ns - newest.t_ns >= KEEP_EVERY_NS)
    }

    /// Keeps `segmented`, found in `camera` at `t_ns`, and lets the oldest go until
    /// they fit. One larger than the whole limit is not kept.
    pub fn add(&mut self, camera: &str, t_ns: i64, segmented: Arc<Segmented<G>>) {
        let bytes = segmented.bytes();
        if bytes > self.limit {
            return;
        }
        while self.bytes + bytes > self.limit {
            let Some(oldest) = self.kept.pop_front() else {
                break;
            };
            self.bytes -= oldest.segmented.bytes();
        }
        // Answers to requests made at once may arrive out of order; kept in time order.
        let at = self
            .kept
            .iter()
            .rposition(|k| k.t_ns <= t_ns)
            .map_or(0, |i| i + 1);
        self.kept.insert(
            at,
            Kept {
                t_ns,
                camera: camera.to_owned(),
                segmented,
            },
        );
        self.bytes += bytes;
    }

    /// The newest answer kept for `camera` at or before `at_ns`, and when it was had.
    pub fn at(&self, camera: &str, at_ns: i64) -> Option<(i64, Arc<Segmented<G>>)> {
        self.kept
            .iter()
            .rev()
            .find(|k| k.camera == camera && k.t_ns <= at_ns)
            .map(|k| (k.t_ns, Arc::clone(&k.segmented)))
    }

    /// How much memory the segments kept take, in bytes.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Forgets everything, as a new machine is connected to.
    pub fn clear(&mut self) {
        self.kept.clear();
        self.bytes = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cloud::Points;

    /// A cube of `n` × `n` × `n` points, `step` metres apart, starting at `at`.
    fn cube(n: usize, step: f32, at: [f32; 3]) -> Arc<Cloud> {
        let mut positions = Vec::new();
        for x in 0..n {
            for y in 0..n {
                for z in 0..n {
                    positions.push([
                        at[0] + x as f32 * step,
                        at[1] + y as f32 * step,
                        at[2] + z as f32 * step,
                    ]);
                }
            }
        }
        Arc::new(
            Cloud::new(Points {
                positions,
                colours: None,
            })
            .expect("no colours to pair"),
        )
    }

    fn object(label: &str, cloud: Arc<Cloud>) -> Segment<&'static str> {
        Segment {
            label: label.to_owned(),
            frame: "cam".to_owned(),
            geometries: vec!["box"],
            cloud,
        }
    }

    /// A large object of 8,000 points and a small one of 125.
    fn two_objects() -> Segmented<&'static str> {
        Segmented {
            service: "finder".to_owned(),
            objects: vec![
                object("crate", cube(20, 0.01, [0.0, 0.0, 1.0])),
                object("cup", cube(5, 0.01, [0.5, 0.0, 1.0])),
            ],
        }
    }

    #[test]
    fn share_should_give_every_object_whole_when_the_budget_holds_them() {
        assert_eq!(share(1_000, &[300, 200]), [300, 200]);
    }

    #[test]
    fn share_should_split_the_budget_in_proportion_to_size() {
        assert_eq!(share(100, &[300, 100]), [75, 25]);
    }

    #[test]
    fn share_should_never_add_up_to_more_than_the_budget() {
        let shares = share(10, &[3, 3, 3, 3]);

        assert!(shares.iter().sum::<usize>() <= 10, "{shares:?}");
    }

    #[test]
    fn share_should_give_nothing_when_there_are_no_objects() {
        assert_eq!(share(10, &[]), Vec::<usize>::new());
    }

    #[test]
    fn thin_should_send_no_more_points_than_the_budget_in_all() {
        let segmented = two_objects();

        let thinned = segmented.thin(1_000);

        let sent: usize = thinned.iter().map(|t| t.points.positions.len()).sum();
        assert!(sent <= 1_000 && sent > 500, "{sent} sent");
    }

    #[test]
    fn thin_should_keep_a_small_object_beside_a_large_one() {
        let segmented = two_objects();

        let thinned = segmented.thin(1_000);

        assert!(
            !thinned[1].points.positions.is_empty(),
            "the cup kept no points"
        );
        assert_eq!(
            thinned.iter().map(|t| t.of).collect::<Vec<_>>(),
            [8_000, 125]
        );
    }

    #[test]
    fn thin_should_give_each_object_whole_when_the_budget_holds_them() {
        let segmented = two_objects();

        let thinned = segmented.thin(10_000);

        assert_eq!(
            thinned
                .iter()
                .map(|t| t.points.positions.len())
                .collect::<Vec<_>>(),
            [8_000, 125]
        );
    }

    #[test]
    fn kept_should_hold_at_most_the_kept_points_and_say_the_same_of_each_object() {
        let big = cube(40, 0.005, [0.0, 0.0, 0.0]);
        let segmented = Segmented {
            service: "finder".to_owned(),
            objects: vec![object("crate", big), object("cup", cube(5, 0.01, [1.0; 3]))],
        };

        let kept = segmented.kept().expect("pairs");

        assert!(kept.points() <= KEPT_POINTS, "{} kept", kept.points());
        assert_eq!(
            kept.objects
                .iter()
                .map(|o| (o.label.as_str(), o.geometries.clone()))
                .collect::<Vec<_>>(),
            [("crate", vec!["box"]), ("cup", vec!["box"])]
        );
    }

    fn store_of(limit: usize) -> SegmentStore<&'static str> {
        SegmentStore::with_limit(limit)
    }

    #[test]
    fn due_should_wait_for_the_keeping_interval_per_camera() {
        let mut store = store_of(SEGMENT_MEMORY);
        store.add("cam1", 1_000, Arc::new(two_objects()));

        assert_eq!(
            (
                store.due("cam1", 1_000 + KEEP_EVERY_NS - 1),
                store.due("cam1", 1_000 + KEEP_EVERY_NS),
                store.due("cam2", 1_001),
            ),
            (false, true, true)
        );
    }

    #[test]
    fn at_should_give_the_newest_kept_at_or_before_the_moment() {
        let mut store = store_of(SEGMENT_MEMORY);
        let first = Arc::new(two_objects());
        let second = Arc::new(Segmented {
            service: "other".to_owned(),
            objects: Vec::new(),
        });
        store.add("cam1", 10, Arc::clone(&first));
        store.add("cam1", 20, Arc::clone(&second));

        assert_eq!(
            (
                store.at("cam1", 15).map(|(t, s)| (t, s.service.clone())),
                store.at("cam1", 20).map(|(t, s)| (t, s.service.clone())),
                store.at("cam1", 5).map(|(t, _)| t),
                store.at("cam2", 20).map(|(t, _)| t),
            ),
            (
                Some((10, "finder".to_owned())),
                Some((20, "other".to_owned())),
                None,
                None
            )
        );
    }

    #[test]
    fn add_should_keep_answers_in_time_order_when_they_arrive_out_of_it() {
        let mut store = store_of(SEGMENT_MEMORY);
        store.add("cam1", 20, Arc::new(two_objects()));
        store.add(
            "cam1",
            10,
            Arc::new(Segmented {
                service: "late".to_owned(),
                objects: Vec::new(),
            }),
        );

        assert_eq!(
            store.at("cam1", 15).map(|(t, s)| (t, s.service.clone())),
            Some((10, "late".to_owned()))
        );
    }

    #[test]
    fn add_should_let_the_oldest_go_to_stay_within_its_memory() {
        let one = Arc::new(two_objects());
        let mut store = store_of(one.bytes() * 2);
        store.add("cam1", 10, Arc::clone(&one));
        store.add("cam1", 20, Arc::clone(&one));
        store.add("cam1", 30, Arc::clone(&one));

        assert_eq!(
            (
                store.at("cam1", 10).map(|(t, _)| t),
                store.bytes() <= one.bytes() * 2
            ),
            (None, true)
        );
    }

    #[test]
    fn add_should_not_keep_one_larger_than_the_whole_limit() {
        let one = Arc::new(two_objects());
        let mut store = store_of(one.bytes() - 1);

        store.add("cam1", 10, one);

        assert_eq!(
            (store.at("cam1", 10).map(|(t, _)| t), store.bytes()),
            (None, 0)
        );
    }

    #[test]
    fn clear_should_forget_everything() {
        let mut store = store_of(SEGMENT_MEMORY);
        store.add("cam1", 10, Arc::new(two_objects()));

        store.clear();

        assert_eq!(
            (store.at("cam1", 10).map(|(t, _)| t), store.bytes()),
            (None, 0)
        );
    }
}
