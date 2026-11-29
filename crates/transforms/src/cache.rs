//! One frame's history of transforms to its parent: tf2's `TimeCache` and `StaticCache`
//! (geometry2 0.36, ROS 2 Jazzy), kept in a deque oldest first so that finding a time is a
//! binary search where tf2 walks a list.

use std::collections::VecDeque;

use crate::transform::Transform;

/// One transform to a parent at one stamp.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Entry {
    /// Nanoseconds.
    pub stamp: i64,
    /// The parent's index in the buffer.
    pub parent: u32,
    pub transform: Transform,
}

/// Why a frame has no transform at a time. Each is one of tf2's extrapolation errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gap {
    /// It holds no transforms (`NoDataForExtrapolation`).
    Empty,
    /// It holds one stamp, and the time is not it (`NoDataForExtrapolation`).
    OnlyOne {
        /// The one stamp, in nanoseconds.
        only: i64,
    },
    /// The time is after the newest stamp (`ForwardExtrapolation`).
    After {
        /// The newest stamp, in nanoseconds.
        latest: i64,
    },
    /// The time is before the oldest stamp (`BackwardExtrapolation`).
    Before {
        /// The oldest stamp, in nanoseconds.
        earliest: i64,
    },
}

/// A dynamic frame's transforms, oldest first. Several may share a stamp: tf2 keeps a second
/// transform at a stamp it already holds unless it is identical, and the one inserted last
/// sorts last among them.
#[derive(Debug, Clone, Default)]
pub(crate) struct History {
    entries: VecDeque<Entry>,
}

impl History {
    /// tf2's `TimeCache::insertData`, then Foxglove's cap on how many a frame keeps.
    ///
    /// tf2 prunes before inserting, against the newest stamp held before this one, so a
    /// transform pushed out of the window by this one stays until the next insertion. A
    /// transform older than the newest by more than `cache_ns` is refused (`false`).
    pub fn insert(&mut self, entry: Entry, cache_ns: i64, max_entries: usize) -> bool {
        let latest = self.latest_stamp();
        while self
            .entries
            .front()
            .is_some_and(|oldest| oldest.stamp.saturating_add(cache_ns) < latest)
        {
            self.entries.pop_front();
        }
        if !self.entries.is_empty() && entry.stamp < latest.saturating_sub(cache_ns) {
            return false;
        }
        let at = self.entries.partition_point(|e| e.stamp <= entry.stamp);
        let same_stamp = self.entries.partition_point(|e| e.stamp < entry.stamp);
        let duplicate = self.entries.range(same_stamp..at).any(|e| *e == entry);
        if !duplicate {
            self.entries.insert(at, entry);
        }
        while self.entries.len() > max_entries {
            self.entries.pop_front();
        }
        true
    }

    /// tf2's `TimeCache::getData`: the transform at `time`, interpolated between the stamps
    /// either side of it when they share a parent, or the older of them when the frame was
    /// given a new parent between them. A time of zero is the newest. Never beyond the
    /// stamps held, unless `hold_ns` allows it: a time at most `hold_ns` past either end takes
    /// that end's transform, as Foxglove's 3D panel does.
    pub fn get(&self, time: i64, hold_ns: i64) -> Result<Entry, Gap> {
        let (Some(first), Some(last)) = (self.entries.front(), self.entries.back()) else {
            return Err(Gap::Empty);
        };
        if time == 0 {
            return Ok(*last);
        }
        if self.entries.len() == 1 {
            if first.stamp == time || held(time, first.stamp, hold_ns) {
                return Ok(*first);
            }
            return Err(Gap::OnlyOne { only: first.stamp });
        }
        if time == last.stamp {
            return Ok(*last);
        }
        if time == first.stamp {
            return Ok(*first);
        }
        if time > last.stamp {
            return if held(time, last.stamp, hold_ns) {
                Ok(*last)
            } else {
                Err(Gap::After { latest: last.stamp })
            };
        }
        if time < first.stamp {
            return if held(time, first.stamp, hold_ns) {
                Ok(*first)
            } else {
                Err(Gap::Before {
                    earliest: first.stamp,
                })
            };
        }
        // Strictly inside: the last at or before `time`, and the one after it.
        let after = self.entries.partition_point(|e| e.stamp <= time);
        let (Some(one), Some(two)) = (self.entries.get(after - 1), self.entries.get(after)) else {
            return Err(Gap::Empty);
        };
        if one.parent != two.parent {
            return Ok(*one);
        }
        Ok(interpolate(one, two, time))
    }

    /// The newest stamp and the parent it gave, as tf2's `getLatestTimeAndParent`.
    pub fn latest(&self) -> Option<(i64, u32)> {
        self.entries.back().map(|e| (e.stamp, e.parent))
    }

    /// The newest stamp, or zero for none, as tf2's `getLatestTimestamp`.
    pub fn latest_stamp(&self) -> i64 {
        self.entries.back().map_or(0, |e| e.stamp)
    }

    /// The oldest stamp, or zero for none.
    pub fn oldest_stamp(&self) -> i64 {
        self.entries.front().map_or(0, |e| e.stamp)
    }

    /// How many transforms it holds.
    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

/// Whether `time` is outside the history by no more than `hold_ns` from `edge`.
fn held(time: i64, edge: i64, hold_ns: i64) -> bool {
    hold_ns > 0 && time.abs_diff(edge) <= hold_ns.unsigned_abs()
}

/// tf2's `TimeCache::interpolate`: the translation linearly and the rotation by slerp, by the
/// share of the nanoseconds between the two stamps.
fn interpolate(one: &Entry, two: &Entry, time: i64) -> Entry {
    if one.stamp == two.stamp {
        return *two;
    }
    let ratio = (time - one.stamp) as f64 / (two.stamp - one.stamp) as f64;
    Entry {
        stamp: one.stamp,
        parent: one.parent,
        transform: one.transform.interpolate(&two.transform, ratio),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: i64 = 1_000_000_000;

    fn at(stamp: i64, x: f64) -> Entry {
        Entry {
            stamp,
            parent: 1,
            transform: Transform::new([x, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]),
        }
    }

    fn x(entry: Result<Entry, Gap>) -> f64 {
        entry.map_or(f64::NAN, |e| e.transform.translation[0])
    }

    fn history(entries: &[Entry]) -> History {
        let mut h = History::default();
        for e in entries {
            h.insert(*e, 10 * S, 10_000);
        }
        h
    }

    #[test]
    fn get_should_interpolate_between_the_stamps_either_side() {
        let h = history(&[at(S, 0.0), at(3 * S, 4.0)]);

        assert_eq!(x(h.get(2 * S, 0)), 2.0);
    }

    #[test]
    fn get_should_take_the_older_transform_when_the_parent_changed_between() {
        let mut later = at(3 * S, 4.0);
        later.parent = 2;
        let h = history(&[at(S, 0.0), later]);

        let got = h.get(2 * S, 0);

        assert_eq!(x(got), 0.0);
        assert_eq!(got.map(|e| e.parent), Ok(1));
    }

    #[test]
    fn get_should_refuse_a_time_after_the_newest() {
        let h = history(&[at(S, 0.0), at(2 * S, 1.0)]);

        assert_eq!(h.get(3 * S, 0), Err(Gap::After { latest: 2 * S }));
    }

    #[test]
    fn get_should_refuse_a_time_before_the_oldest() {
        let h = history(&[at(S, 0.0), at(2 * S, 1.0)]);

        assert_eq!(h.get(S / 2, 0), Err(Gap::Before { earliest: S }));
    }

    #[test]
    fn get_should_refuse_any_other_time_when_one_stamp_is_held() {
        let h = history(&[at(S, 0.0)]);

        assert_eq!(h.get(2 * S, 0), Err(Gap::OnlyOne { only: S }));
        assert_eq!(x(h.get(S, 0)), 0.0);
    }

    #[test]
    fn get_should_give_the_newest_for_time_zero() {
        let h = history(&[at(S, 0.0), at(2 * S, 1.0)]);

        assert_eq!(x(h.get(0, 0)), 1.0);
    }

    #[test]
    fn get_should_hold_the_newest_within_the_hold() {
        let h = history(&[at(S, 0.0), at(2 * S, 1.0)]);

        assert_eq!(x(h.get(2 * S + 500, 500)), 1.0);
        assert_eq!(h.get(2 * S + 501, 500), Err(Gap::After { latest: 2 * S }));
    }

    #[test]
    fn get_should_hold_the_oldest_within_the_hold() {
        let h = history(&[at(S, 0.0), at(2 * S, 1.0)]);

        assert_eq!(x(h.get(S - 500, 500)), 0.0);
        assert_eq!(h.get(S - 501, 500), Err(Gap::Before { earliest: S }));
    }

    #[test]
    fn insert_should_place_a_late_transform_in_order() {
        let h = history(&[at(S, 0.0), at(3 * S, 3.0), at(2 * S, 10.0)]);

        assert_eq!(x(h.get(2 * S, 0)), 10.0);
        assert_eq!(x(h.get(S + S / 2, 0)), 5.0);
    }

    #[test]
    fn insert_should_refuse_a_transform_older_than_the_window() {
        let mut h = history(&[at(20 * S, 0.0)]);

        assert!(!h.insert(at(9 * S, 1.0), 10 * S, 10_000));
        assert!(h.insert(at(10 * S, 1.0), 10 * S, 10_000));
    }

    #[test]
    fn insert_should_prune_against_the_newest_held_before_it() {
        // As tf2 does: 10 s is still held after 30 s arrives, because pruning ran against
        // 20 s, the newest before 30 s; it goes on the next insertion.
        let mut h = history(&[at(20 * S, 1.0), at(10 * S, 7.0), at(30 * S, 1.0)]);
        assert_eq!(h.oldest_stamp(), 10 * S);

        h.insert(at(31 * S, 1.0), 10 * S, 10_000);

        assert_eq!(h.oldest_stamp(), 20 * S);
    }

    #[test]
    fn insert_should_keep_a_second_transform_at_a_held_stamp_and_prefer_it() {
        let h = history(&[at(S, 1.0), at(S, 2.0), at(3 * S, 3.0)]);

        assert_eq!(h.len(), 3);
        // A time between takes the one inserted last at the stamp before it.
        assert_eq!(x(h.get(2 * S, 0)), 2.5);
    }

    #[test]
    fn get_should_take_the_first_inserted_at_the_oldest_stamp() {
        // tf2 reads the oldest stamp from the back of its list, where the first transform
        // inserted at that stamp sits.
        let h = history(&[at(S, 1.0), at(S, 2.0), at(3 * S, 3.0)]);

        assert_eq!(x(h.get(S, 0)), 1.0);
    }

    #[test]
    fn insert_should_not_keep_an_identical_transform_twice() {
        let h = history(&[at(S, 1.0), at(S, 1.0)]);

        assert_eq!(h.len(), 1);
    }

    #[test]
    fn insert_should_drop_the_oldest_beyond_the_cap() {
        let mut h = History::default();
        for i in 1..=5 {
            h.insert(at(i * S, i as f64), 100 * S, 3);
        }

        assert_eq!(h.len(), 3);
        assert_eq!(h.oldest_stamp(), 3 * S);
    }
}
