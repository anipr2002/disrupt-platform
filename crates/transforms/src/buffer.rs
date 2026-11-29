//! The buffer: every frame by name, with its history of transforms to its parent, and
//! lookups between any two frames as tf2's `BufferCore` makes them (geometry2 0.36, ROS 2
//! Jazzy): `setTransformImpl`, `walkToTopParent` and `getLatestCommonTime`, step for step,
//! so that an answer or an error here is the one tf2 gives.

use std::collections::HashMap;
use std::sync::Arc;

use crate::cache::{Entry, Gap, History};
use crate::error::{LookupError, Refused, Role, Stamp};
use crate::transform::{Transform, normalize};

/// How long a frame's transforms are kept before its newest, in nanoseconds: tf2's
/// `BUFFER_CORE_DEFAULT_CACHE_TIME`, ten seconds.
pub const DEFAULT_CACHE_NS: i64 = 10_000_000_000;

/// The most transforms one frame keeps, whatever their age: Foxglove's 3D panel keeps
/// 10,000 (`DEFAULT_MAX_CAPACITY_PER_FRAME`), which at 1 kHz is ten seconds, tf2's window.
pub const MAX_PER_FRAME: usize = 10_000;

/// tf2's `MAX_GRAPH_DEPTH`: a walk from a frame through more parents than this is taken to
/// be going round a loop.
pub(crate) const MAX_DEPTH: u32 = 1000;

/// tf2 refuses a quaternion whose squared length is this far or further from one
/// (`QUATERNION_NORMALIZATION_TOLERANCE`, written `10e-3` in tf2).
const QUATERNION_TOLERANCE: f64 = 10e-3;

/// A frame of one [`Buffer`], cheaper to pass around than its name. Valid only for the
/// buffer that gave it, until that buffer is cleared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FrameId(pub(crate) u32);

impl FrameId {
    /// Its place in [`Buffer::frames`] and in a [`Placement`](crate::Placement).
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// Whether a transform holds only until newer ones push it out, or forever.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Kept for the buffer's window behind its frame's newest transform, as `/tf` is.
    Dynamic,
    /// Holds at every time until replaced, as `/tf_static` is. A frame given a static
    /// transform loses the history it had, and the other way round, as in tf2.
    Static,
}

/// One transform from a child frame to its parent at a time, as `/tf` and the Foxglove
/// schemas carry it.
#[derive(Debug, Clone, PartialEq)]
pub struct TransformStamped {
    /// The frame the child is placed in.
    pub parent: String,
    /// The frame being placed.
    pub child: String,
    /// When, in nanoseconds since the epoch (or since the robot's clock started).
    pub stamp: i64,
    /// Where the child is in the parent.
    pub transform: Transform,
}

/// What putting a transform in changed, for a view to say or to redraw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Inserted {
    /// A frame no transform had named before: the frame list grew.
    pub new_frame: bool,
    /// The child's newest transform now names a different parent than it did.
    pub reparented: bool,
    /// The rotation's squared length was 0.01 or more away from one, which tf2 refuses
    /// (`TF_DENORMALIZED_QUATERNION`); it was kept scaled to unit length, as Foxglove keeps
    /// it.
    pub normalized: bool,
    /// The child is now its own ancestor through the newest parents. tf2 keeps such a
    /// transform and fails lookups through the loop, as here; Foxglove drops it.
    pub closes_loop: bool,
}

/// One frame as a frame list shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameInfo {
    /// The frame.
    pub id: FrameId,
    /// Its name, without a leading `/`.
    pub name: Arc<str>,
    /// The parent its newest transform names; `None` for a root, named only as a parent.
    pub parent: Option<FrameId>,
    /// Whether its transform is static.
    pub is_static: bool,
    /// How many transforms it holds: one if static, none if a root.
    pub transforms: usize,
    /// Its oldest and newest stamps, for a dynamic frame.
    pub span: Option<(i64, i64)>,
}

/// A transform found by a lookup, and the time it holds for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Located {
    /// The source frame's place in the target frame: a point in the source frame, applied,
    /// gives the same point in the target frame.
    pub transform: Transform,
    /// The time it holds for, in nanoseconds; for a lookup at zero, the latest time every
    /// frame on the way is known at, or zero if every one is static.
    pub stamp: i64,
}

#[derive(Debug, Clone)]
enum Cache {
    /// Named only as a parent: the top of a tree.
    Root,
    Dynamic(History),
    Static(Entry),
}

impl Cache {
    /// tf2's `getData`: a static transform holds at every time, stamped with the time asked.
    fn get(&self, time: i64, hold_ns: i64) -> Gathered {
        match self {
            Cache::Root => Gathered::Root,
            Cache::Static(entry) => Gathered::Data(Entry {
                stamp: time,
                ..*entry
            }),
            Cache::Dynamic(history) => match history.get(time, hold_ns) {
                Ok(entry) => Gathered::Data(entry),
                Err(gap) => Gathered::Gap(gap),
            },
        }
    }

    /// tf2's `getLatestTimeAndParent`: zero for a static transform.
    fn latest(&self) -> Option<(i64, u32)> {
        match self {
            Cache::Root => None,
            Cache::Static(entry) => Some((0, entry.parent)),
            Cache::Dynamic(history) => history.latest(),
        }
    }

    /// tf2's `getLatestTimestamp`: zero for a static transform or none.
    fn latest_stamp(&self) -> i64 {
        match self {
            Cache::Dynamic(history) => history.latest_stamp(),
            Cache::Root | Cache::Static(_) => 0,
        }
    }
}

pub(crate) enum Gathered {
    Root,
    Data(Entry),
    Gap(Gap),
}

#[derive(Debug, Clone)]
struct Frame {
    name: Arc<str>,
    cache: Cache,
}

/// Why a walk between two frames failed, before names are put to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WalkError {
    NotConnected,
    Loop,
    Gap { frame: u32, gap: Gap, time: i64 },
}

/// Frames, their parents and their transforms over time, as tf2 keeps them. See the
/// crate's documentation.
#[derive(Debug, Clone)]
pub struct Buffer {
    frames: Vec<Frame>,
    ids: HashMap<Arc<str>, u32>,
    cache_ns: i64,
    max_per_frame: usize,
}

impl Default for Buffer {
    fn default() -> Self {
        Self::new()
    }
}

impl Buffer {
    /// A buffer keeping ten seconds behind each frame's newest transform, as tf2 does by
    /// default, and at most 10,000 transforms a frame, as Foxglove does.
    pub fn new() -> Self {
        Self::with_window(DEFAULT_CACHE_NS, MAX_PER_FRAME)
    }

    /// A buffer keeping `cache_ns` nanoseconds behind each frame's newest transform, and at
    /// most `max_per_frame` transforms a frame (at least one).
    pub fn with_window(cache_ns: i64, max_per_frame: usize) -> Self {
        Self {
            frames: Vec::new(),
            ids: HashMap::new(),
            cache_ns: cache_ns.max(0),
            max_per_frame: max_per_frame.max(1),
        }
    }

    /// How long each frame's transforms are kept behind its newest, in nanoseconds.
    pub fn window(&self) -> i64 {
        self.cache_ns
    }

    /// Forgets every frame and transform, as a seek in a recording needs. Every
    /// [`FrameId`] given before is then meaningless.
    pub fn clear(&mut self) {
        self.frames.clear();
        self.ids.clear();
    }

    /// How many frames are known, roots included.
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    /// Whether no frame is known.
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// Keeps a transform, by tf2's rules: names lose one leading `/`; a transform with no
    /// child or parent, from a frame to itself, or holding a number that is not finite or
    /// a rotation of no length, is refused; one older than its frame's newest by more than
    /// the window is refused; one at a stamp the frame already holds is kept beside it
    /// unless identical, and the later one wins between stamps. A frame may be given a new
    /// parent at any time: lookups before the change go through the old one.
    pub fn insert(&mut self, t: &TransformStamped, kind: Kind) -> Result<Inserted, Refused> {
        let child = strip_slash(&t.child);
        let parent = strip_slash(&t.parent);
        if child.is_empty() {
            return Err(Refused::NoChildFrame);
        }
        if parent.is_empty() {
            return Err(Refused::NoParentFrame(child.to_owned()));
        }
        if child == parent {
            return Err(Refused::SelfTransform(child.to_owned()));
        }
        let q = t.transform.rotation;
        let finite = t.transform.translation.iter().all(|v| v.is_finite());
        let Some(unit) = normalize(q).filter(|_| finite) else {
            return Err(Refused::NotFinite(child.to_owned()));
        };
        let length2: f64 = q.iter().map(|v| v * v).sum();
        let normalized = (length2 - 1.0).abs() >= QUATERNION_TOLERANCE;
        // Within tf2's tolerance the rotation is kept as given, as tf2 keeps it, so that
        // lookups agree with tf2's to the last bits.
        let rotation = if normalized { unit } else { q };

        let new_frame = !self.ids.contains_key(child) || !self.ids.contains_key(parent);
        let child_id = self.intern(child);
        let parent_id = self.intern(parent);
        let before = self.latest_parent(child_id);
        let entry = Entry {
            stamp: t.stamp,
            parent: parent_id,
            transform: Transform::new(t.transform.translation, rotation),
        };
        let (cache_ns, max) = (self.cache_ns, self.max_per_frame);
        let Some(frame) = self.frames.get_mut(child_id as usize) else {
            return Err(Refused::NoChildFrame);
        };
        match (kind, &mut frame.cache) {
            (Kind::Static, cache) => *cache = Cache::Static(entry),
            (Kind::Dynamic, Cache::Dynamic(history)) => {
                if !history.insert(entry, cache_ns, max) {
                    return Err(Refused::TooOld {
                        child: child.to_owned(),
                        stamp: Stamp(t.stamp),
                        latest: Stamp(history.latest_stamp()),
                        kept: Stamp(cache_ns),
                    });
                }
            }
            (Kind::Dynamic, cache) => {
                let mut history = History::default();
                history.insert(entry, cache_ns, max);
                *cache = Cache::Dynamic(history);
            }
        }
        let after = self.latest_parent(child_id);
        let changed = before != after;
        Ok(Inserted {
            new_frame,
            reparented: changed && before.is_some(),
            normalized,
            closes_loop: changed && self.is_own_ancestor(child_id),
        })
    }

    /// The frame with this name, a leading `/` ignored as [`insert`](Self::insert) ignores
    /// it, so that a message's `frame_id` finds its frame however it was written.
    pub fn frame(&self, name: &str) -> Option<FrameId> {
        self.ids.get(strip_slash(name)).map(|&id| FrameId(id))
    }

    /// A frame's name.
    pub fn name(&self, frame: FrameId) -> Option<&Arc<str>> {
        self.frames.get(frame.index()).map(|f| &f.name)
    }

    /// The parent a frame's newest transform names; `None` for a root or a frame not known.
    pub fn parent(&self, frame: FrameId) -> Option<FrameId> {
        self.latest_parent(frame.0).map(FrameId)
    }

    /// Every frame, in the order they were first named.
    pub fn frames(&self) -> impl ExactSizeIterator<Item = FrameInfo> + '_ {
        self.frames.iter().enumerate().map(|(i, frame)| {
            let (is_static, transforms, span) = match &frame.cache {
                Cache::Root => (false, 0, None),
                Cache::Static(_) => (true, 1, None),
                Cache::Dynamic(h) => (false, h.len(), Some((h.oldest_stamp(), h.latest_stamp()))),
            };
            FrameInfo {
                id: FrameId(i as u32),
                name: frame.name.clone(),
                parent: frame.cache.latest().map(|(_, p)| FrameId(p)),
                is_static,
                transforms,
                span,
            }
        })
    }

    /// The source frame's place in the target frame at `time` (nanoseconds; zero for the
    /// latest time both are known at), as tf2's `lookupTransform(target, source, time)`:
    /// through their common ancestor, interpolating each transform between the stamps
    /// either side of the time, and never beyond the stamps a frame holds.
    pub fn lookup(&self, target: &str, source: &str, time: i64) -> Result<Located, LookupError> {
        self.lookup_holding(target, source, time, 0)
    }

    /// [`lookup`](Self::lookup), except that a time up to `hold_ns` past the newest of a
    /// frame's transforms, or before its oldest, takes that transform, as Foxglove's 3D
    /// panel does (`maxDelta`; it holds forever, `i64::MAX`). Zero holds nothing, as tf2.
    pub fn lookup_holding(
        &self,
        target: &str,
        source: &str,
        time: i64,
        hold_ns: i64,
    ) -> Result<Located, LookupError> {
        if target == source {
            // tf2 answers this before looking at either name, even for a frame not known.
            let stamp = match (time, self.ids.get(target)) {
                (0, Some(&id)) => self.cache(id).map_or(0, Cache::latest_stamp),
                _ => time,
            };
            return Ok(Located {
                transform: Transform::IDENTITY,
                stamp,
            });
        }
        let target_id = self.validate(target, Role::Target)?;
        let source_id = self.validate(source, Role::Source)?;
        self.walk(target_id, source_id, time, hold_ns)
            .map_err(|e| self.name_error(e, target, source))
    }

    /// The source frame at `source_time` placed in the target frame at `target_time`,
    /// through a frame that holds still between the two times, as tf2's advanced
    /// `lookupTransform(target, target_time, source, source_time, fixed)`. The stamp is
    /// `target_time`'s, as tf2 gives it.
    pub fn lookup_through(
        &self,
        target: &str,
        target_time: i64,
        source: &str,
        source_time: i64,
        fixed: &str,
    ) -> Result<Located, LookupError> {
        self.validate(target, Role::Target)?;
        self.validate(source, Role::Source)?;
        self.validate(fixed, Role::Fixed)?;
        let fixed_from_source = self.lookup(fixed, source, source_time)?;
        let target_from_fixed = self.lookup(target, fixed, target_time)?;
        Ok(Located {
            transform: target_from_fixed
                .transform
                .then(&fixed_from_source.transform),
            stamp: target_from_fixed.stamp,
        })
    }

    /// Whether [`lookup`](Self::lookup) would find an answer, as tf2's `canTransform`.
    pub fn can_lookup(&self, target: &str, source: &str, time: i64) -> bool {
        self.lookup(target, source, time).is_ok()
    }

    /// The latest time at which every transform between the two frames is known, as tf2's
    /// `getLatestCommonTime`; zero when every one is static.
    pub fn latest_common_time(&self, target: &str, source: &str) -> Result<i64, LookupError> {
        let target_id = self.validate(target, Role::Target)?;
        let source_id = self.validate(source, Role::Source)?;
        self.common_time(target_id, source_id)
            .map_err(|e| self.name_error(e, target, source))
    }

    fn intern(&mut self, name: &str) -> u32 {
        if let Some(&id) = self.ids.get(name) {
            return id;
        }
        let id = self.frames.len() as u32;
        let name: Arc<str> = Arc::from(name);
        self.ids.insert(name.clone(), id);
        self.frames.push(Frame {
            name,
            cache: Cache::Root,
        });
        id
    }

    fn cache(&self, id: u32) -> Option<&Cache> {
        self.frames.get(id as usize).map(|f| &f.cache)
    }

    pub(crate) fn gather(&self, id: u32, time: i64, hold_ns: i64) -> Gathered {
        self.cache(id)
            .map_or(Gathered::Root, |cache| cache.get(time, hold_ns))
    }

    /// tf2's `getLatestTimestamp` of a frame: zero for a static transform or a root.
    pub(crate) fn latest_stamp(&self, id: u32) -> i64 {
        self.cache(id).map_or(0, Cache::latest_stamp)
    }

    fn latest_parent(&self, id: u32) -> Option<u32> {
        self.cache(id).and_then(Cache::latest).map(|(_, p)| p)
    }

    /// Whether walking up the newest parents from `id` comes back to it.
    fn is_own_ancestor(&self, id: u32) -> bool {
        let mut frame = id;
        for _ in 0..=self.frames.len() {
            match self.latest_parent(frame) {
                Some(parent) if parent == id => return true,
                Some(parent) => frame = parent,
                None => return false,
            }
        }
        false
    }

    /// tf2's `validateFrameId`, which refuses a name a transform could never have given.
    fn validate(&self, name: &str, role: Role) -> Result<u32, LookupError> {
        if name.is_empty() {
            return Err(LookupError::EmptyName(role));
        }
        if name.starts_with('/') {
            return Err(LookupError::LeadingSlash {
                role,
                name: Arc::from(name),
            });
        }
        self.ids
            .get(name)
            .copied()
            .ok_or_else(|| LookupError::UnknownFrame(Arc::from(name)))
    }

    fn name_error(&self, error: WalkError, target: &str, source: &str) -> LookupError {
        let (target, source_frame): (Arc<str>, Arc<str>) = (Arc::from(target), Arc::from(source));
        match error {
            WalkError::NotConnected => LookupError::NotConnected {
                target,
                source_frame,
            },
            WalkError::Loop => LookupError::Loop {
                target,
                source_frame,
            },
            WalkError::Gap { frame, gap, time } => {
                let frame = self
                    .frames
                    .get(frame as usize)
                    .map_or_else(|| Arc::from(""), |f| f.name.clone());
                let requested = Stamp(time);
                match gap {
                    Gap::Empty => LookupError::NoData {
                        frame,
                        requested,
                        target,
                        source_frame,
                    },
                    Gap::OnlyOne { only } => LookupError::OnlyOneStamp {
                        frame,
                        requested,
                        only: Stamp(only),
                        target,
                        source_frame,
                    },
                    Gap::After { latest } => LookupError::AfterHistory {
                        frame,
                        requested,
                        latest: Stamp(latest),
                        target,
                        source_frame,
                    },
                    Gap::Before { earliest } => LookupError::BeforeHistory {
                        frame,
                        requested,
                        earliest: Stamp(earliest),
                        target,
                        source_frame,
                    },
                }
            }
        }
    }

    /// tf2's `walkToTopParent` with its `TransformAccum`: up from the source to the top of
    /// its tree, or to the first frame with nothing at the time; then up from the target
    /// to the same frame; and which failure to report when both walks fail, as tf2 chooses.
    pub(crate) fn walk(
        &self,
        target: u32,
        source: u32,
        time: i64,
        hold_ns: i64,
    ) -> Result<Located, WalkError> {
        if source == target {
            return Ok(Located {
                transform: Transform::IDENTITY,
                stamp: time,
            });
        }
        let time = if time == 0 {
            self.common_time(target, source)?
        } else {
            time
        };

        let mut source_to_top = Transform::IDENTITY;
        let mut frame = source;
        // The first walk's failure, and the newest stamp of the frame it failed at.
        let mut first_gap: Option<(u32, Gap, i64)> = None;
        let mut depth = 0;
        let top = loop {
            match self.gather(frame, time, hold_ns) {
                Gathered::Root => break frame,
                Gathered::Gap(gap) => {
                    // There may still be a way from the target to here.
                    first_gap = Some((frame, gap, self.latest_stamp(frame)));
                    break frame;
                }
                Gathered::Data(entry) => {
                    if frame == target {
                        return Ok(Located {
                            transform: source_to_top,
                            stamp: time,
                        });
                    }
                    source_to_top = entry.transform.then(&source_to_top);
                    frame = entry.parent;
                    depth += 1;
                    if depth > MAX_DEPTH {
                        return Err(WalkError::Loop);
                    }
                }
            }
        };

        let mut target_to_top = Transform::IDENTITY;
        frame = target;
        depth = 0;
        while frame != top {
            match self.gather(frame, time, hold_ns) {
                Gathered::Root => break,
                Gathered::Gap(gap) => {
                    if let Some((at, first, latest)) = first_gap {
                        // tf2 reports the source side's failure unless this frame's data
                        // is newer, so that an old source frame is blamed over a new one.
                        if latest >= self.latest_stamp(frame) {
                            return Err(WalkError::Gap {
                                frame: at,
                                gap: first,
                                time,
                            });
                        }
                    }
                    return Err(WalkError::Gap { frame, gap, time });
                }
                Gathered::Data(entry) => {
                    if frame == source {
                        return Ok(Located {
                            transform: target_to_top.inverse(),
                            stamp: time,
                        });
                    }
                    target_to_top = entry.transform.then(&target_to_top);
                    frame = entry.parent;
                    depth += 1;
                    if depth > MAX_DEPTH {
                        return Err(WalkError::Loop);
                    }
                }
            }
        }
        if frame != top {
            if let Some((at, gap, _)) = first_gap {
                return Err(WalkError::Gap {
                    frame: at,
                    gap,
                    time,
                });
            }
            return Err(WalkError::NotConnected);
        }
        Ok(Located {
            transform: target_to_top.inverse().then(&source_to_top),
            stamp: time,
        })
    }

    /// tf2's `getLatestCommonTime`, step for step.
    pub(crate) fn common_time(&self, target: u32, source: u32) -> Result<i64, WalkError> {
        if source == target {
            return Ok(self.cache(source).map_or(0, Cache::latest_stamp));
        }
        let finish = |common: i64| if common == i64::MAX { 0 } else { common };

        let mut source_chain: Vec<(i64, u32)> = Vec::new();
        let mut frame = source;
        let mut common = i64::MAX;
        let mut depth = 0;
        while let Some((stamp, parent)) = self.cache(frame).and_then(Cache::latest) {
            if stamp != 0 {
                common = common.min(stamp);
            }
            source_chain.push((stamp, parent));
            frame = parent;
            if frame == target {
                return Ok(finish(common));
            }
            depth += 1;
            if depth > MAX_DEPTH {
                return Err(WalkError::Loop);
            }
        }

        frame = target;
        depth = 0;
        common = i64::MAX;
        let mut common_parent = None;
        while let Some((stamp, parent)) = self.cache(frame).and_then(Cache::latest) {
            if stamp != 0 {
                common = common.min(stamp);
            }
            if source_chain.iter().any(|&(_, p)| p == parent) {
                common_parent = Some(parent);
                break;
            }
            frame = parent;
            if frame == source {
                return Ok(finish(common));
            }
            depth += 1;
            if depth > MAX_DEPTH {
                return Err(WalkError::Loop);
            }
        }
        let Some(common_parent) = common_parent else {
            return Err(WalkError::NotConnected);
        };
        for &(stamp, parent) in &source_chain {
            if stamp != 0 {
                common = common.min(stamp);
            }
            if parent == common_parent {
                break;
            }
        }
        Ok(finish(common))
    }
}

/// tf2's `stripSlash`: one leading `/` goes.
fn strip_slash(name: &str) -> &str {
    name.strip_prefix('/').unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use std::f64::consts::FRAC_PI_2;

    use super::*;
    use crate::transform::quaternion_from_rpy;

    const S: i64 = 1_000_000_000;

    fn tf(parent: &str, child: &str, stamp: i64, x: f64) -> TransformStamped {
        TransformStamped {
            parent: parent.into(),
            child: child.into(),
            stamp,
            transform: Transform::new([x, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]),
        }
    }

    fn turned(parent: &str, child: &str, stamp: i64, t: [f64; 3], yaw: f64) -> TransformStamped {
        TransformStamped {
            parent: parent.into(),
            child: child.into(),
            stamp,
            transform: Transform::new(t, quaternion_from_rpy([0.0, 0.0, yaw])),
        }
    }

    fn buffer(transforms: &[TransformStamped]) -> Buffer {
        let mut b = Buffer::new();
        for t in transforms {
            assert!(b.insert(t, Kind::Dynamic).is_ok(), "{t:?}");
        }
        b
    }

    fn x(result: &Result<Located, LookupError>) -> f64 {
        result
            .as_ref()
            .map_or(f64::NAN, |l| l.transform.translation[0])
    }

    fn close(a: [f64; 3], b: [f64; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-12)
    }

    #[test]
    fn lookup_should_place_a_child_in_its_parent() {
        let b = buffer(&[tf("map", "base", S, 2.0)]);

        assert_eq!(x(&b.lookup("map", "base", S)), 2.0);
    }

    #[test]
    fn lookup_should_invert_when_the_source_is_the_parent() {
        let b = buffer(&[tf("map", "base", S, 2.0)]);

        assert_eq!(x(&b.lookup("base", "map", S)), -2.0);
    }

    #[test]
    fn lookup_should_go_through_the_common_ancestor() {
        let b = buffer(&[
            turned("map", "a", S, [1.0, 0.0, 0.0], FRAC_PI_2),
            tf("a", "b", S, 1.0),
            tf("map", "c", S, 5.0),
        ]);

        let found = b.lookup("c", "b", S).map(|l| l.transform.translation);

        // b is at (1, 1, 0) in map (a is turned a quarter, so its x is map's y); c at (5, 0).
        assert!(
            found.as_ref().is_ok_and(|t| close(*t, [-4.0, 1.0, 0.0])),
            "{found:?}"
        );
    }

    #[test]
    fn lookup_should_interpolate_between_stamps() {
        let b = buffer(&[tf("map", "base", S, 0.0), tf("map", "base", 3 * S, 4.0)]);

        assert_eq!(x(&b.lookup("map", "base", 2 * S)), 2.0);
    }

    #[test]
    fn lookup_should_give_the_identity_for_one_frame_even_unknown() {
        let b = Buffer::new();

        let found = b.lookup("nowhere", "nowhere", 5);

        assert_eq!(
            found,
            Ok(Located {
                transform: Transform::IDENTITY,
                stamp: 5
            })
        );
    }

    #[test]
    fn lookup_should_stamp_one_frame_at_zero_with_its_newest() {
        let b = buffer(&[tf("map", "base", S, 0.0), tf("map", "base", 3 * S, 3.0)]);

        assert_eq!(b.lookup("base", "base", 0).map(|l| l.stamp), Ok(3 * S));
    }

    #[test]
    fn lookup_should_refuse_an_unknown_frame() {
        let b = buffer(&[tf("map", "base", S, 0.0)]);

        assert_eq!(
            b.lookup("map", "arm", S),
            Err(LookupError::UnknownFrame(Arc::from("arm")))
        );
    }

    #[test]
    fn lookup_should_check_the_target_before_the_source() {
        let b = Buffer::new();

        assert_eq!(
            b.lookup("one", "two", S),
            Err(LookupError::UnknownFrame(Arc::from("one")))
        );
    }

    #[test]
    fn lookup_should_refuse_an_empty_name() {
        let b = buffer(&[tf("map", "base", S, 0.0)]);

        assert_eq!(
            b.lookup("map", "", S),
            Err(LookupError::EmptyName(Role::Source))
        );
    }

    #[test]
    fn lookup_should_refuse_a_leading_slash() {
        let b = buffer(&[tf("map", "base", S, 0.0)]);

        assert!(matches!(
            b.lookup("/map", "base", S),
            Err(LookupError::LeadingSlash {
                role: Role::Target,
                ..
            })
        ));
    }

    #[test]
    fn lookup_should_refuse_frames_in_trees_not_joined() {
        let b = buffer(&[tf("map", "base", S, 0.0), tf("odom", "wheel", S, 0.0)]);

        assert!(matches!(
            b.lookup("map", "wheel", S),
            Err(LookupError::NotConnected { .. })
        ));
    }

    #[test]
    fn lookup_should_refuse_a_time_after_the_newest() {
        let b = buffer(&[tf("map", "base", S, 0.0), tf("map", "base", 2 * S, 0.0)]);

        assert!(matches!(
            b.lookup("map", "base", 3 * S),
            Err(LookupError::AfterHistory { .. })
        ));
    }

    #[test]
    fn lookup_should_name_the_frame_whose_history_ends_too_soon() {
        let b = buffer(&[
            tf("map", "base", S, 0.0),
            tf("map", "base", 5 * S, 0.0),
            tf("base", "arm", S, 0.0),
            tf("base", "arm", 2 * S, 0.0),
        ]);

        let error = b.lookup("map", "arm", 3 * S);

        assert!(
            matches!(&error, Err(LookupError::AfterHistory { frame, .. }) if &**frame == "arm"),
            "{error:?}"
        );
    }

    #[test]
    fn lookup_should_hold_the_newest_within_the_hold() {
        let b = buffer(&[tf("map", "base", S, 0.0), tf("map", "base", 2 * S, 7.0)]);

        assert_eq!(x(&b.lookup_holding("map", "base", 3 * S, S)), 7.0);
        assert!(b.lookup_holding("map", "base", 4 * S, S).is_err());
    }

    #[test]
    fn lookup_should_report_a_loop() {
        let mut b = buffer(&[tf("a", "b", S, 1.0), tf("b", "c", S, 1.0)]);
        b.insert(&tf("c", "a", S, 1.0), Kind::Dynamic)
            .unwrap_or_default();
        b.insert(&tf("x", "y", S, 1.0), Kind::Dynamic)
            .unwrap_or_default();

        let error = b.lookup("y", "a", S);

        assert!(matches!(error, Err(LookupError::Loop { .. })), "{error:?}");
    }

    #[test]
    fn lookup_at_zero_should_use_the_latest_common_time() {
        let b = buffer(&[
            tf("map", "base", S, 0.0),
            tf("map", "base", 3 * S, 4.0),
            tf("base", "arm", S, 0.0),
            tf("base", "arm", 2 * S, 0.0),
        ]);

        let found = b.lookup("map", "arm", 0);

        assert_eq!(found.as_ref().map(|l| l.stamp), Ok(2 * S));
        assert_eq!(x(&found), 2.0);
    }

    #[test]
    fn lookup_should_go_through_the_old_parent_before_a_reparenting() {
        let b = buffer(&[
            tf("left", "tool", S, 1.0),
            tf("left", "tool", 2 * S, 1.0),
            tf("right", "tool", 3 * S, 5.0),
            tf("world", "left", S, 10.0),
            tf("world", "left", 4 * S, 10.0),
            tf("world", "right", S, 20.0),
            tf("world", "right", 4 * S, 20.0),
        ]);

        // Between 2 s and 3 s tf2 takes the older transform, to the left hand, whole.
        assert_eq!(x(&b.lookup("world", "tool", 2 * S + S / 2)), 11.0);
        assert_eq!(x(&b.lookup("world", "tool", 3 * S)), 25.0);
    }

    #[test]
    fn lookup_should_take_a_static_transform_at_any_time() {
        let mut b = buffer(&[tf("map", "base", S, 0.0), tf("map", "base", 2 * S, 0.0)]);
        b.insert(&tf("base", "laser", 0, 0.5), Kind::Static)
            .unwrap_or_default();

        let found = b.lookup("map", "laser", S + S / 2);

        assert_eq!(x(&found), 0.5);
        assert_eq!(found.as_ref().map(|l| l.stamp), Ok(S + S / 2));
    }

    #[test]
    fn lookup_through_should_place_the_source_at_its_time_in_the_target_at_its_own() {
        // A robot drives from x = 0 to x = 10; where it was at 1 s, seen from where it is
        // at 3 s, is 20 behind.
        let b = buffer(&[tf("odom", "base", S, 0.0), tf("odom", "base", 3 * S, 30.0)]);

        let found = b.lookup_through("base", 3 * S, "base", S, "odom");

        assert_eq!(x(&found), -30.0);
        assert_eq!(found.as_ref().map(|l| l.stamp), Ok(3 * S));
    }

    #[test]
    fn latest_common_time_should_be_the_oldest_newest_on_the_way() {
        let b = buffer(&[
            tf("map", "base", S, 0.0),
            tf("map", "base", 4 * S, 0.0),
            tf("base", "arm", 3 * S, 0.0),
            tf("map", "other", 5 * S, 0.0),
        ]);

        assert_eq!(b.latest_common_time("other", "arm"), Ok(3 * S));
    }

    #[test]
    fn latest_common_time_should_be_zero_when_every_transform_is_static() {
        let mut b = Buffer::new();
        b.insert(&tf("map", "base", 5 * S, 0.0), Kind::Static)
            .unwrap_or_default();

        assert_eq!(b.latest_common_time("map", "base"), Ok(0));
    }

    #[test]
    fn insert_should_refuse_a_transform_with_no_child() {
        let mut b = Buffer::new();

        assert_eq!(
            b.insert(&tf("map", "", S, 0.0), Kind::Dynamic),
            Err(Refused::NoChildFrame)
        );
    }

    #[test]
    fn insert_should_refuse_a_transform_with_no_parent() {
        let mut b = Buffer::new();

        assert_eq!(
            b.insert(&tf("/", "base", S, 0.0), Kind::Dynamic),
            Err(Refused::NoParentFrame("base".into()))
        );
    }

    #[test]
    fn insert_should_refuse_a_frame_placed_in_itself() {
        let mut b = Buffer::new();

        assert_eq!(
            b.insert(&tf("/base", "base", S, 0.0), Kind::Dynamic),
            Err(Refused::SelfTransform("base".into()))
        );
    }

    #[test]
    fn insert_should_refuse_nan() {
        let mut b = Buffer::new();

        assert_eq!(
            b.insert(&tf("map", "base", S, f64::NAN), Kind::Dynamic),
            Err(Refused::NotFinite("base".into()))
        );
    }

    #[test]
    fn insert_should_refuse_a_rotation_of_no_length() {
        let mut b = Buffer::new();
        let mut t = tf("map", "base", S, 0.0);
        t.transform.rotation = [0.0; 4];

        assert_eq!(
            b.insert(&t, Kind::Dynamic),
            Err(Refused::NotFinite("base".into()))
        );
    }

    #[test]
    fn insert_should_refuse_a_transform_older_than_the_window() {
        let mut b = buffer(&[tf("map", "base", 20 * S, 0.0)]);

        let refused = b.insert(&tf("map", "base", 9 * S, 0.0), Kind::Dynamic);

        assert!(
            matches!(refused, Err(Refused::TooOld { .. })),
            "{refused:?}"
        );
    }

    #[test]
    fn insert_should_strip_one_leading_slash() {
        let b = buffer(&[tf("/map", "/base", S, 1.0)]);

        assert_eq!(x(&b.lookup("map", "base", S)), 1.0);
        assert_eq!(b.frame("/base"), b.frame("base"));
    }

    #[test]
    fn insert_should_scale_a_long_rotation_and_say_so() {
        let mut b = Buffer::new();
        let mut t = tf("map", "base", S, 0.0);
        t.transform.rotation = [0.0, 0.0, 0.0, 2.0];

        let inserted = b.insert(&t, Kind::Dynamic);

        assert_eq!(inserted.map(|i| i.normalized), Ok(true));
        let found = b.lookup("map", "base", S).map(|l| l.transform.rotation);
        assert_eq!(found, Ok([0.0, 0.0, 0.0, 1.0]));
    }

    #[test]
    fn insert_should_keep_a_rotation_within_tf2s_tolerance_as_given() {
        let mut b = Buffer::new();
        let mut t = tf("map", "base", S, 0.0);
        t.transform.rotation = [0.0, 0.0, 0.0, 1.001];

        let inserted = b.insert(&t, Kind::Dynamic);

        assert_eq!(inserted.map(|i| i.normalized), Ok(false));
        let found = b.lookup("map", "base", S).map(|l| l.transform.rotation[3]);
        assert_eq!(found, Ok(1.001));
    }

    #[test]
    fn insert_should_say_when_a_frame_is_new() {
        let mut b = buffer(&[tf("map", "base", S, 0.0)]);

        assert_eq!(
            b.insert(&tf("map", "base", 2 * S, 0.0), Kind::Dynamic)
                .map(|i| i.new_frame),
            Ok(false)
        );
        assert_eq!(
            b.insert(&tf("base", "arm", 2 * S, 0.0), Kind::Dynamic)
                .map(|i| i.new_frame),
            Ok(true)
        );
    }

    #[test]
    fn insert_should_say_when_a_frame_is_given_a_new_parent() {
        let mut b = buffer(&[tf("left", "tool", S, 0.0)]);

        let inserted = b.insert(&tf("right", "tool", 2 * S, 0.0), Kind::Dynamic);

        assert_eq!(inserted.map(|i| i.reparented), Ok(true));
        assert_eq!(b.frame("tool").and_then(|f| b.parent(f)), b.frame("right"));
    }

    #[test]
    fn insert_should_say_when_a_transform_closes_a_loop() {
        let mut b = buffer(&[tf("a", "b", S, 0.0), tf("b", "c", S, 0.0)]);

        let inserted = b.insert(&tf("c", "a", S, 0.0), Kind::Dynamic);

        assert_eq!(inserted.map(|i| i.closes_loop), Ok(true));
    }

    #[test]
    fn insert_should_replace_a_history_with_a_static_transform() {
        let mut b = buffer(&[tf("map", "base", S, 1.0), tf("map", "base", 2 * S, 2.0)]);

        b.insert(&tf("map", "base", 0, 9.0), Kind::Static)
            .unwrap_or_default();

        assert_eq!(x(&b.lookup("map", "base", 100 * S)), 9.0);
        let info = b.frames().find(|f| &*f.name == "base");
        assert_eq!(info.map(|f| (f.is_static, f.transforms)), Some((true, 1)));
    }

    #[test]
    fn insert_should_replace_a_static_transform_with_a_history() {
        let mut b = Buffer::new();
        b.insert(&tf("map", "base", 0, 9.0), Kind::Static)
            .unwrap_or_default();

        b.insert(&tf("map", "base", S, 1.0), Kind::Dynamic)
            .unwrap_or_default();

        assert!(matches!(
            b.lookup("map", "base", 2 * S),
            Err(LookupError::OnlyOneStamp { .. })
        ));
    }

    #[test]
    fn frames_should_list_each_frame_with_its_parent_and_history() {
        let b = buffer(&[tf("map", "base", S, 0.0), tf("map", "base", 2 * S, 0.0)]);

        let frames: Vec<FrameInfo> = b.frames().collect();

        assert_eq!(frames.len(), 2);
        assert_eq!(&*frames[0].name, "base");
        assert_eq!(frames[0].parent, b.frame("map"));
        assert_eq!(frames[0].span, Some((S, 2 * S)));
        assert_eq!(frames[1].parent, None);
    }

    #[test]
    fn clear_should_forget_every_frame() {
        let mut b = buffer(&[tf("map", "base", S, 0.0)]);

        b.clear();

        assert!(b.is_empty());
        assert_eq!(b.frame("map"), None);
    }
}
