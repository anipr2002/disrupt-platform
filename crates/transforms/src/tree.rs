//! The frames as a 3D panel lists them: a tree by newest parent, and the frame a view
//! should follow when nobody has chosen one, both as Foxglove's 3D panel makes them.

use std::collections::HashMap;

use crate::buffer::{Buffer, FrameId};

/// Frames REP 105 names, in the order Foxglove prefers to follow them.
const PREFERRED: [&str; 4] = ["base_link", "odom", "map", "earth"];

impl Buffer {
    /// Every frame once, each after its parent and indented by its depth: roots first,
    /// then each frame's children, both in order of name, as Foxglove's frame list shows
    /// them. Frames whose newest parents run in a loop, which have no root, come last.
    pub fn frame_tree(&self) -> Vec<(FrameId, usize)> {
        let mut children: HashMap<u32, Vec<FrameId>> = HashMap::new();
        let mut roots = Vec::new();
        for info in self.frames() {
            match info.parent {
                Some(parent) => children.entry(parent.0).or_default().push(info.id),
                None => roots.push(info.id),
            }
        }
        let by_name = |ids: &mut Vec<FrameId>| {
            ids.sort_by(|a, b| self.name(*a).cmp(&self.name(*b)));
        };
        by_name(&mut roots);
        for list in children.values_mut() {
            by_name(list);
        }

        let mut out = Vec::with_capacity(self.len());
        let mut seen = vec![false; self.len()];
        for &root in &roots {
            visit(root, &children, &mut seen, &mut out);
        }
        let mut stranded: Vec<FrameId> = (0..self.len() as u32)
            .map(FrameId)
            .filter(|f| !seen[f.index()])
            .collect();
        by_name(&mut stranded);
        for frame in stranded {
            visit(frame, &children, &mut seen, &mut out);
        }
        out
    }

    /// The top of the tree a frame is in, by newest parents; the frame itself for a root,
    /// and `None` for a frame in a loop or not known.
    pub fn root(&self, frame: FrameId) -> Option<FrameId> {
        let mut at = frame;
        for _ in 0..=self.len() {
            match self.parent(at) {
                Some(parent) => at = parent,
                None => return self.name(at).map(|_| at),
            }
        }
        None
    }

    /// The frame to follow when nobody has chosen one, as Foxglove chooses it: the first
    /// of `base_link`, `odom`, `map` and `earth` that is known, or else the root with the
    /// most frames below it.
    pub fn default_display_frame(&self) -> Option<FrameId> {
        if let Some(frame) = PREFERRED.iter().find_map(|name| self.frame(name)) {
            return Some(frame);
        }
        let mut counts: HashMap<FrameId, usize> = HashMap::new();
        for info in self.frames() {
            if let Some(root) = self.root(info.id) {
                *counts.entry(root).or_default() += 1;
            }
        }
        // Ties go to the root first named, so the choice does not change between frames.
        counts
            .into_iter()
            .max_by(|(a, n), (b, m)| n.cmp(m).then(b.cmp(a)))
            .map(|(root, _)| root)
    }
}

/// Depth first from `start`, each frame once, children in the order given.
fn visit(
    start: FrameId,
    children: &HashMap<u32, Vec<FrameId>>,
    seen: &mut [bool],
    out: &mut Vec<(FrameId, usize)>,
) {
    let mut stack = vec![(start, 0)];
    while let Some((frame, depth)) = stack.pop() {
        if seen.get(frame.index()).copied().unwrap_or(true) {
            continue;
        }
        seen[frame.index()] = true;
        out.push((frame, depth));
        if let Some(list) = children.get(&frame.0) {
            stack.extend(list.iter().rev().map(|&c| (c, depth + 1)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::{Kind, TransformStamped};
    use crate::transform::Transform;

    fn buffer(links: &[(&str, &str)]) -> Buffer {
        let mut b = Buffer::new();
        for (parent, child) in links {
            let t = TransformStamped {
                parent: (*parent).into(),
                child: (*child).into(),
                stamp: 1,
                transform: Transform::IDENTITY,
            };
            b.insert(&t, Kind::Dynamic).unwrap_or_default();
        }
        b
    }

    fn listed(b: &Buffer) -> Vec<String> {
        b.frame_tree()
            .into_iter()
            .map(|(f, depth)| {
                let name = b.name(f).map(|n| n.to_string()).unwrap_or_default();
                format!("{}{name}", "  ".repeat(depth))
            })
            .collect()
    }

    #[test]
    fn frame_tree_should_list_roots_then_children_in_order_of_name() {
        let b = buffer(&[
            ("odom", "base"),
            ("map", "odom"),
            ("base", "laser"),
            ("base", "arm"),
            ("world", "z"),
        ]);

        assert_eq!(
            listed(&b),
            [
                "map",
                "  odom",
                "    base",
                "      arm",
                "      laser",
                "world",
                "  z"
            ]
        );
    }

    #[test]
    fn frame_tree_should_list_frames_in_a_loop_last() {
        let b = buffer(&[("map", "base"), ("b", "a"), ("a", "b")]);

        assert_eq!(listed(&b), ["map", "  base", "a", "  b"]);
    }

    #[test]
    fn root_should_be_the_top_of_the_tree() {
        let b = buffer(&[("map", "odom"), ("odom", "base")]);

        assert_eq!(b.frame("base").and_then(|f| b.root(f)), b.frame("map"));
    }

    #[test]
    fn root_should_be_none_in_a_loop() {
        let b = buffer(&[("b", "a"), ("a", "b")]);

        assert_eq!(b.frame("a").and_then(|f| b.root(f)), None);
    }

    #[test]
    fn default_display_frame_should_prefer_base_link() {
        let b = buffer(&[("map", "odom"), ("odom", "base_link")]);

        assert_eq!(b.default_display_frame(), b.frame("base_link"));
    }

    #[test]
    fn default_display_frame_should_prefer_odom_to_map() {
        let b = buffer(&[("map", "odom"), ("odom", "chassis")]);

        assert_eq!(b.default_display_frame(), b.frame("odom"));
    }

    #[test]
    fn default_display_frame_should_take_the_root_with_most_frames() {
        let b = buffer(&[("small", "a"), ("big", "b"), ("big", "c")]);

        assert_eq!(b.default_display_frame(), b.frame("big"));
    }

    #[test]
    fn default_display_frame_should_be_none_with_no_frames() {
        assert_eq!(Buffer::new().default_display_frame(), None);
    }
}
