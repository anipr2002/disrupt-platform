//! Where a machine's software spends its time: sampled call stacks, summed into a call
//! tree for any stretch of time.
//!
//! A profiler looks at each program many times a second and writes down what it was
//! running, as a stack of function names from the outermost call inwards. This keeps
//! those samples in time order and answers one question: over this stretch of time,
//! how many samples were in each call? That is what a flame graph draws.
//!
//! Function names and whole stacks repeat endlessly, so each is stored once and a
//! sample is a time and a number.

use std::collections::{HashMap, VecDeque};

use crate::EngineError;

/// One call in a call tree, with how many samples were taken in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallNode {
    /// The function's name; the root is called `all`.
    pub name: String,
    /// Samples taken while this call itself was running, not something it called.
    pub self_samples: u64,
    /// What it called, the most sampled first.
    pub children: Vec<CallNode>,
}

impl CallNode {
    fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            self_samples: 0,
            children: Vec::new(),
        }
    }

    /// Samples in this call and everything it called.
    pub fn total(&self) -> u64 {
        self.self_samples + self.children.iter().map(CallNode::total).sum::<u64>()
    }

    /// Adds `count` samples taken in the stack `path`, outermost call first.
    fn add(&mut self, path: &[&str], count: u64) {
        let Some((first, rest)) = path.split_first() else {
            self.self_samples += count;
            return;
        };
        let child = match self.children.iter().position(|c| c.name == *first) {
            Some(at) => &mut self.children[at],
            None => {
                self.children.push(CallNode::new(first));
                let last = self.children.len() - 1;
                &mut self.children[last]
            }
        };
        child.add(rest, count);
    }

    /// Orders every level by samples, the most first, and by name between equals, so
    /// the same samples always give the same picture.
    fn sort(&mut self) {
        for child in &mut self.children {
            child.sort();
        }
        self.children
            .sort_by(|a, b| b.total().cmp(&a.total()).then_with(|| a.name.cmp(&b.name)));
    }
}

/// Sampled call stacks, the newest `capacity` kept.
pub(crate) struct Stacks {
    capacity: usize,
    frames: Vec<String>,
    frame_ids: HashMap<String, u32>,
    stacks: Vec<Vec<u32>>,
    stack_ids: HashMap<Vec<u32>, u32>,
    /// (time, stack) in time order.
    samples: VecDeque<(i64, u32)>,
}

impl Stacks {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            frames: Vec::new(),
            frame_ids: HashMap::new(),
            stacks: Vec::new(),
            stack_ids: HashMap::new(),
            samples: VecDeque::new(),
        }
    }

    fn frame_id(&mut self, name: &str) -> u32 {
        if let Some(&id) = self.frame_ids.get(name) {
            return id;
        }
        let id = u32::try_from(self.frames.len()).unwrap_or(u32::MAX);
        self.frames.push(name.to_owned());
        self.frame_ids.insert(name.to_owned(), id);
        id
    }

    /// Stores one sample: at `t_ns` the program was running `stack`, outermost first.
    pub(crate) fn append(&mut self, t_ns: i64, stack: &[&str]) -> Result<(), EngineError> {
        if let Some(&(newest_ns, _)) = self.samples.back()
            && t_ns < newest_ns
        {
            return Err(EngineError::OutOfOrder {
                got_ns: t_ns,
                newest_ns,
            });
        }
        let frames: Vec<u32> = stack.iter().map(|name| self.frame_id(name)).collect();
        let id = match self.stack_ids.get(&frames) {
            Some(&id) => id,
            None => {
                let id = u32::try_from(self.stacks.len()).unwrap_or(u32::MAX);
                self.stacks.push(frames.clone());
                self.stack_ids.insert(frames, id);
                id
            }
        };
        if self.samples.len() == self.capacity {
            self.samples.pop_front();
        }
        self.samples.push_back((t_ns, id));
        Ok(())
    }

    /// The call tree of every sample taken from `t0_ns` up to but not including `t1_ns`.
    pub(crate) fn tree(&self, t0_ns: i64, t1_ns: i64) -> CallNode {
        let from = self.samples.partition_point(|&(t, _)| t < t0_ns);
        let to = self.samples.partition_point(|&(t, _)| t < t1_ns);
        let mut counts: HashMap<u32, u64> = HashMap::new();
        for &(_, stack) in self.samples.range(from..to.max(from)) {
            *counts.entry(stack).or_default() += 1;
        }

        let mut root = CallNode::new("all");
        for (stack, count) in counts {
            let path: Vec<&str> = self.stacks[stack as usize]
                .iter()
                .map(|&frame| self.frames[frame as usize].as_str())
                .collect();
            root.add(&path, count);
        }
        root.sort();
        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stacks_with(samples: &[(i64, &[&str])]) -> Stacks {
        let mut stacks = Stacks::new(100);
        for (t, stack) in samples {
            stacks.append(*t, stack).expect("samples are in time order");
        }
        stacks
    }

    /// A tree written compactly: `name(self)[children]`, for comparing whole trees.
    fn written(node: &CallNode) -> String {
        let children: Vec<String> = node.children.iter().map(written).collect();
        if children.is_empty() {
            format!("{}({})", node.name, node.self_samples)
        } else {
            format!(
                "{}({})[{}]",
                node.name,
                node.self_samples,
                children.join(" ")
            )
        }
    }

    #[test]
    fn tree_should_count_each_call_under_its_caller() {
        let stacks = stacks_with(&[
            (0, &["server", "move", "plan"]),
            (1, &["server", "move", "plan"]),
            (2, &["server", "move"]),
            (3, &["camera", "encode"]),
        ]);

        assert_eq!(
            written(&stacks.tree(0, 10)),
            "all(0)[server(0)[move(1)[plan(2)]] camera(0)[encode(1)]]"
        );
    }

    #[test]
    fn tree_should_put_the_most_sampled_call_first() {
        let stacks = stacks_with(&[(0, &["a"]), (1, &["b"]), (2, &["b"])]);

        let names: Vec<String> = stacks
            .tree(0, 10)
            .children
            .into_iter()
            .map(|c| c.name)
            .collect();

        assert_eq!(names, ["b", "a"]);
    }

    #[test]
    fn tree_should_order_equally_sampled_calls_by_name() {
        let stacks = stacks_with(&[(0, &["b"]), (1, &["a"])]);

        let names: Vec<String> = stacks
            .tree(0, 10)
            .children
            .into_iter()
            .map(|c| c.name)
            .collect();

        assert_eq!(names, ["a", "b"]);
    }

    #[test]
    fn tree_should_only_count_samples_inside_the_window() {
        let stacks = stacks_with(&[
            (9, &["early"]),
            (10, &["inside"]),
            (19, &["inside"]),
            (20, &["late"]),
        ]);

        assert_eq!(written(&stacks.tree(10, 20)), "all(0)[inside(2)]");
    }

    #[test]
    fn tree_should_be_empty_for_a_window_with_no_samples() {
        let stacks = stacks_with(&[(0, &["a"])]);

        assert_eq!(stacks.tree(5, 10).total(), 0);
    }

    #[test]
    fn tree_should_be_empty_for_a_window_that_ends_before_it_starts() {
        let stacks = stacks_with(&[(0, &["a"]), (5, &["a"])]);

        assert_eq!(stacks.tree(6, 1).total(), 0);
    }

    #[test]
    fn append_should_forget_the_oldest_sample_once_full() {
        let mut stacks = Stacks::new(2);
        for (t, name) in [(0, "first"), (1, "second"), (2, "third")] {
            stacks.append(t, &[name]).expect("in order");
        }

        assert_eq!(written(&stacks.tree(0, 10)), "all(0)[second(1) third(1)]");
    }

    #[test]
    fn append_should_refuse_a_sample_older_than_the_newest() {
        let mut stacks = stacks_with(&[(5, &["a"])]);

        assert_eq!(
            stacks.append(4, &["a"]),
            Err(EngineError::OutOfOrder {
                got_ns: 4,
                newest_ns: 5
            })
        );
    }

    #[test]
    fn append_should_store_a_repeated_stack_once() {
        let stacks = stacks_with(&[(0, &["a", "b"]), (1, &["a", "b"]), (2, &["a", "c"])]);

        assert_eq!((stacks.stacks.len(), stacks.frames.len()), (2, 3));
    }

    #[test]
    fn total_should_count_a_call_and_everything_under_it() {
        let stacks = stacks_with(&[(0, &["a"]), (1, &["a", "b"]), (2, &["a", "b", "c"])]);

        assert_eq!(stacks.tree(0, 10).children[0].total(), 3);
    }
}
