//! Every frame placed in one fixed frame at one time, together: what a 3D panel needs each
//! frame it draws. Each frame's transform to its parent is read once and shared by every
//! frame below it, so placing all of them costs about what placing the deepest one does by
//! [`Buffer::lookup`], not that times the number of frames.

use crate::buffer::{Buffer, FrameId, Gathered, MAX_DEPTH};
use crate::cache::Gap;
use crate::transform::Transform;

/// Why a frame has no place in the fixed frame at the time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unplaced {
    /// The frame is in a tree the fixed frame is not in.
    NotConnected,
    /// Its parents, or the fixed frame's, run in a loop, or through more than 1,000
    /// frames. A loop has no consistent place to give anything below it.
    Loop,
    /// A frame on the way has no transform at the time; `frame` says which, and `gap`
    /// what it holds instead. A lookup would report the same frame, as tf2 chooses it.
    Gap {
        /// The frame with nothing at the time.
        frame: FrameId,
        /// What it holds instead.
        gap: Gap,
    },
    /// The frame is not one of this buffer's.
    NotKnown,
}

#[derive(Debug, Clone, Copy)]
enum State {
    Unvisited,
    Visiting,
    /// Its place in the fixed frame, and how many parents up it meets the fixed frame's.
    Placed(Transform, u32),
    Failed(Unplaced),
}

/// Where every frame of a [`Buffer`] is in one fixed frame at one time, from
/// [`Buffer::place`]. Kept between frames of a view, so that placing again allocates
/// nothing once it has grown to the number of frames.
#[derive(Debug, Clone, Default)]
pub struct Placement {
    fixed: Option<FrameId>,
    time: i64,
    states: Vec<State>,
    walk: Vec<(u32, Transform)>,
}

impl Placement {
    /// An empty placement, to be filled by [`Buffer::place`].
    pub fn new() -> Self {
        Self::default()
    }

    /// The frame everything was placed in.
    pub fn fixed(&self) -> Option<FrameId> {
        self.fixed
    }

    /// The time everything was placed at.
    pub fn time(&self) -> i64 {
        self.time
    }

    /// How many frames it holds a place or a reason for: every frame of the buffer.
    pub fn len(&self) -> usize {
        self.states.len()
    }

    /// Whether it holds nothing.
    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
    }

    /// The frame's place in the fixed frame: a point in the frame, applied, gives the same
    /// point in the fixed frame.
    pub fn get(&self, frame: FrameId) -> Result<Transform, Unplaced> {
        match self.states.get(frame.index()) {
            Some(State::Placed(t, _)) => Ok(*t),
            Some(State::Failed(why)) => Err(*why),
            Some(State::Unvisited | State::Visiting) | None => Err(Unplaced::NotKnown),
        }
    }

    /// Every frame's place, by [`FrameId`].
    pub fn iter(&self) -> impl Iterator<Item = (FrameId, Result<Transform, Unplaced>)> + '_ {
        (0..self.states.len()).map(|i| {
            let id = FrameId(i as u32);
            (id, self.get(id))
        })
    }
}

impl Buffer {
    /// Places every frame in `fixed` at `time`, into `out`, as [`lookup_holding`] would
    /// place each one, with `hold_ns` as there: zero for tf2's rule, `i64::MAX` for
    /// Foxglove's 3D panel's. A time of zero takes each frame's newest transform.
    ///
    /// A frame is placed where its parents meet the fixed frame's, so a frame below the
    /// fixed frame is placed even when the fixed frame's own transform has a gap, as tf2
    /// places it.
    ///
    /// [`lookup_holding`]: Buffer::lookup_holding
    pub fn place(&self, fixed: FrameId, time: i64, hold_ns: i64, out: &mut Placement) {
        out.fixed = Some(fixed);
        out.time = time;
        out.states.clear();
        out.states.resize(self.len(), State::Unvisited);
        if fixed.index() >= self.len() {
            out.states.fill(State::Failed(Unplaced::NotKnown));
            return;
        }

        // Up the fixed frame's parents first, as tf2's second walk goes, accumulating each
        // ancestor's place of the fixed frame and inverting once per ancestor.
        let mut ancestor_from_fixed = Transform::IDENTITY;
        let mut frame = fixed.0;
        let mut depth = 0;
        let mut chain_gap = None;
        loop {
            // Depth counts from where a frame meets this chain, as tf2 counts each walk.
            out.states[frame as usize] = State::Placed(ancestor_from_fixed.inverse(), 0);
            match self.gather(frame, time, hold_ns) {
                Gathered::Root => break,
                Gathered::Gap(gap) => {
                    chain_gap = Some((frame, gap, self.latest_stamp(frame)));
                    break;
                }
                Gathered::Data(entry) => {
                    ancestor_from_fixed = entry.transform.then(&ancestor_from_fixed);
                    frame = entry.parent;
                    depth += 1;
                    if depth > MAX_DEPTH
                        || matches!(out.states.get(frame as usize), Some(State::Placed(..)))
                    {
                        out.states.fill(State::Failed(Unplaced::Loop));
                        out.states[fixed.index()] = State::Placed(Transform::IDENTITY, 0);
                        return;
                    }
                }
            }
        }

        for start in 0..self.len() as u32 {
            self.place_one(start, time, hold_ns, chain_gap, out);
        }
    }

    /// Walks up from `start` to a frame already placed or failed, then places each frame
    /// passed on the way back down.
    fn place_one(
        &self,
        start: u32,
        time: i64,
        hold_ns: i64,
        chain_gap: Option<(u32, Gap, i64)>,
        out: &mut Placement,
    ) {
        out.walk.clear();
        let mut frame = start;
        let mut found = loop {
            match out.states[frame as usize] {
                State::Placed(t, depth) => break Ok((t, depth)),
                State::Failed(why) => break Err(why),
                State::Visiting => break Err(Unplaced::Loop),
                State::Unvisited => {}
            }
            let why = match self.gather(frame, time, hold_ns) {
                Gathered::Data(entry) => {
                    out.states[frame as usize] = State::Visiting;
                    out.walk.push((frame, entry.transform));
                    frame = entry.parent;
                    continue;
                }
                // The top of a tree the fixed frame's parents never reached: tf2 blames the
                // fixed frame's gap if it had one, else the trees are not joined.
                Gathered::Root => {
                    chain_gap.map_or(Unplaced::NotConnected, |(at, gap, _)| Unplaced::Gap {
                        frame: FrameId(at),
                        gap,
                    })
                }
                // Both walks failed: tf2 blames this side unless the fixed frame's side
                // failed at a frame with newer data.
                Gathered::Gap(gap) => match chain_gap {
                    Some((at, other, latest)) if latest > self.latest_stamp(frame) => {
                        Unplaced::Gap {
                            frame: FrameId(at),
                            gap: other,
                        }
                    }
                    _ => Unplaced::Gap {
                        frame: FrameId(frame),
                        gap,
                    },
                },
            };
            out.states[frame as usize] = State::Failed(why);
            break Err(why);
        };
        while let Some((child, parent_from_child)) = out.walk.pop() {
            found = found.and_then(|(fixed_from_parent, depth)| {
                if depth >= MAX_DEPTH {
                    return Err(Unplaced::Loop);
                }
                Ok((fixed_from_parent.then(&parent_from_child), depth + 1))
            });
            out.states[child as usize] = match found {
                Ok((t, depth)) => State::Placed(t, depth),
                Err(why) => State::Failed(why),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::FRAC_PI_2;

    use proptest::prelude::*;

    use super::*;
    use crate::buffer::{Kind, TransformStamped};
    use crate::error::LookupError;
    use crate::transform::{normalize, quaternion_from_rpy};

    const S: i64 = 1_000_000_000;

    fn tf(parent: &str, child: &str, stamp: i64, x: f64) -> TransformStamped {
        TransformStamped {
            parent: parent.into(),
            child: child.into(),
            stamp,
            transform: Transform::new([x, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]),
        }
    }

    fn buffer(transforms: &[TransformStamped]) -> Buffer {
        let mut b = Buffer::new();
        for t in transforms {
            b.insert(t, Kind::Dynamic).unwrap_or_default();
        }
        b
    }

    fn placed(b: &Buffer, fixed: &str, time: i64) -> Placement {
        let mut p = Placement::new();
        if let Some(fixed) = b.frame(fixed) {
            b.place(fixed, time, 0, &mut p);
        }
        p
    }

    fn x_of(b: &Buffer, p: &Placement, frame: &str) -> f64 {
        b.frame(frame)
            .map_or(Err(Unplaced::NotKnown), |f| p.get(f))
            .map_or(f64::NAN, |t| t.translation[0])
    }

    fn id(b: &Buffer, name: &str) -> FrameId {
        b.frame(name).unwrap_or(FrameId(u32::MAX))
    }

    #[test]
    fn place_should_place_every_frame_of_the_tree_in_the_fixed_frame() {
        let b = buffer(&[
            tf("map", "base", S, 1.0),
            tf("base", "arm", S, 2.0),
            tf("base", "laser", S, 3.0),
        ]);

        let p = placed(&b, "map", S);

        assert_eq!(x_of(&b, &p, "map"), 0.0);
        assert_eq!(x_of(&b, &p, "arm"), 3.0);
        assert_eq!(x_of(&b, &p, "laser"), 4.0);
    }

    #[test]
    fn place_should_place_ancestors_of_the_fixed_frame_too() {
        let b = buffer(&[tf("map", "base", S, 1.0), tf("base", "arm", S, 2.0)]);

        let p = placed(&b, "arm", S);

        assert_eq!(x_of(&b, &p, "map"), -3.0);
        assert_eq!(x_of(&b, &p, "base"), -2.0);
    }

    #[test]
    fn place_should_refuse_a_frame_in_another_tree() {
        let b = buffer(&[tf("map", "base", S, 1.0), tf("odom", "wheel", S, 1.0)]);

        let p = placed(&b, "map", S);

        assert_eq!(p.get(id(&b, "wheel")), Err(Unplaced::NotConnected));
    }

    #[test]
    fn place_should_name_the_frame_with_no_transform_at_the_time() {
        let b = buffer(&[
            tf("map", "base", S, 1.0),
            tf("map", "base", 3 * S, 1.0),
            tf("base", "arm", S, 2.0),
            tf("base", "arm", 2 * S, 2.0),
            tf("arm", "hand", S, 2.0),
            tf("arm", "hand", 3 * S, 2.0),
        ]);

        let p = placed(&b, "map", 2 * S + S / 2);

        let expected = Err(Unplaced::Gap {
            frame: id(&b, "arm"),
            gap: Gap::After { latest: 2 * S },
        });
        assert_eq!(p.get(id(&b, "hand")), expected);
        assert_eq!(p.get(id(&b, "arm")), expected);
        assert!(p.get(id(&b, "base")).is_ok());
    }

    #[test]
    fn place_should_place_below_the_fixed_frame_when_its_own_transform_has_a_gap() {
        let b = buffer(&[
            tf("map", "base", S, 1.0),
            tf("base", "laser", 5 * S, 3.0),
            tf("base", "laser", 7 * S, 3.0),
        ]);

        let p = placed(&b, "base", 6 * S);

        assert_eq!(x_of(&b, &p, "laser"), 3.0);
        assert!(matches!(p.get(id(&b, "map")), Err(Unplaced::Gap { .. })));
    }

    #[test]
    fn place_should_hold_the_newest_within_the_hold() {
        let b = buffer(&[tf("map", "base", S, 1.0), tf("map", "base", 2 * S, 5.0)]);
        let mut p = Placement::new();

        b.place(id(&b, "map"), 9 * S, i64::MAX, &mut p);

        assert_eq!(x_of(&b, &p, "base"), 5.0);
    }

    #[test]
    fn place_should_refuse_frames_below_a_loop() {
        let mut b = buffer(&[tf("map", "base", S, 1.0), tf("a", "b", S, 1.0)]);
        b.insert(&tf("b", "a", S, 1.0), Kind::Dynamic)
            .unwrap_or_default();
        b.insert(&tf("a", "tool", S, 1.0), Kind::Dynamic)
            .unwrap_or_default();

        let p = placed(&b, "map", S);

        assert_eq!(p.get(id(&b, "tool")), Err(Unplaced::Loop));
        assert_eq!(p.get(id(&b, "a")), Err(Unplaced::Loop));
        assert_eq!(x_of(&b, &p, "base"), 1.0);
    }

    #[test]
    fn place_should_refuse_everything_but_the_fixed_frame_when_its_parents_loop() {
        let mut b = buffer(&[tf("a", "b", S, 1.0), tf("b", "c", S, 1.0)]);
        b.insert(&tf("c", "a", S, 1.0), Kind::Dynamic)
            .unwrap_or_default();

        let p = placed(&b, "b", S);

        assert_eq!(x_of(&b, &p, "b"), 0.0);
        assert_eq!(p.get(id(&b, "a")), Err(Unplaced::Loop));
    }

    #[test]
    fn place_should_refuse_a_chain_deeper_than_tf2_walks() {
        let mut transforms = Vec::new();
        for i in 0..1100 {
            transforms.push(tf(&format!("f{i}"), &format!("f{}", i + 1), S, 1.0));
        }
        let b = buffer(&transforms);

        let p = placed(&b, "f0", S);

        assert_eq!(x_of(&b, &p, "f1000"), 1000.0);
        assert_eq!(p.get(id(&b, "f1001")), Err(Unplaced::Loop));
    }

    #[test]
    fn place_should_refuse_every_frame_for_a_fixed_frame_not_known() {
        let b = buffer(&[tf("map", "base", S, 1.0)]);
        let mut p = Placement::new();

        b.place(FrameId(99), S, 0, &mut p);

        assert_eq!(p.get(id(&b, "base")), Err(Unplaced::NotKnown));
    }

    #[test]
    fn place_should_reuse_its_room_for_a_smaller_buffer() {
        let big = buffer(&[tf("map", "a", S, 1.0), tf("map", "b", S, 1.0)]);
        let small = buffer(&[tf("map", "a", S, 1.0)]);
        let mut p = Placement::new();
        big.place(id(&big, "map"), S, 0, &mut p);

        small.place(id(&small, "map"), S, 0, &mut p);

        assert_eq!(p.len(), 2);
        assert_eq!(p.iter().filter(|(_, r)| r.is_ok()).count(), 2);
    }

    #[test]
    fn place_should_turn_children_with_their_parents() {
        let mut b = Buffer::new();
        let mut turned = tf("map", "base", S, 1.0);
        turned.transform.rotation = quaternion_from_rpy([0.0, 0.0, FRAC_PI_2]);
        b.insert(&turned, Kind::Dynamic).unwrap_or_default();
        b.insert(&tf("base", "arm", S, 2.0), Kind::Dynamic)
            .unwrap_or_default();

        let p = placed(&b, "map", S);

        let arm = p.get(id(&b, "arm")).map(|t| t.translation);
        assert!(arm.is_ok_and(|t| (t[0] - 1.0).abs() < 1e-12 && (t[1] - 2.0).abs() < 1e-12));
    }

    /// A random forest: frame `i` names a parent among frames before it (or none, making
    /// it a root), with a transform at a few stamps, some static.
    fn forest() -> impl Strategy<Value = Vec<TransformStamped>> {
        let link = (
            0usize..1000,
            prop::bool::weighted(0.15),
            prop::collection::vec(
                (
                    1i64..6,
                    prop::array::uniform3(-5.0f64..5.0),
                    prop::array::uniform4(-1.0f64..1.0),
                ),
                1..4,
            ),
        );
        prop::collection::vec(link, 1..25).prop_map(|links| {
            let mut out = Vec::new();
            for (i, (parent, is_root, stamps)) in links.into_iter().enumerate() {
                if is_root {
                    continue;
                }
                let parent = if i == 0 { 1000 } else { parent % i };
                for (stamp, t, q) in stamps {
                    out.push(TransformStamped {
                        parent: format!("f{parent}"),
                        child: format!("f{}", i + 1),
                        stamp: stamp * S,
                        transform: Transform::new(t, normalize(q).unwrap_or([0.0, 0.0, 0.0, 1.0])),
                    });
                }
            }
            out
        })
    }

    proptest! {
        #[test]
        fn place_should_agree_with_looking_up_each_frame(
            transforms in forest(), fixed in 0usize..30, time in 1i64..6_000,
            hold in prop::sample::select(vec![0i64, S / 2, i64::MAX]),
        ) {
            let mut b = Buffer::new();
            for t in &transforms {
                b.insert(t, Kind::Dynamic).unwrap_or_default();
            }
            prop_assume!(!b.is_empty());
            let fixed = FrameId((fixed % b.len()) as u32);
            let time = time * S / 1000;
            let mut p = Placement::new();
            b.place(fixed, time, hold, &mut p);

            let fixed_name = b.name(fixed).cloned().unwrap_or_default();
            for info in b.frames() {
                let looked = b.lookup_holding(&fixed_name, &info.name, time, hold);
                match (p.get(info.id), looked) {
                    (Ok(a), Ok(l)) => {
                        let probe = [0.3, -0.7, 1.1];
                        let (pa, pl) = (a.apply(probe), l.transform.apply(probe));
                        prop_assert!(
                            pa.iter().zip(pl).all(|(x, y)| (x - y).abs() < 1e-9),
                            "{} {pa:?} {pl:?}", info.name
                        );
                    }
                    (Err(Unplaced::NotConnected), Err(LookupError::NotConnected { .. })) => {}
                    (Err(Unplaced::Gap { frame, .. }), Err(e)) => {
                        let named = match &e {
                            LookupError::BeforeHistory { frame, .. }
                            | LookupError::AfterHistory { frame, .. }
                            | LookupError::OnlyOneStamp { frame, .. } => Some(frame.clone()),
                            _ => None,
                        };
                        prop_assert_eq!(named, b.name(frame).cloned(), "{}", info.name);
                    }
                    (placed, looked) => {
                        prop_assert!(false, "{}: placed {placed:?}, looked up {looked:?}", info.name);
                    }
                }
            }
        }
    }
}
