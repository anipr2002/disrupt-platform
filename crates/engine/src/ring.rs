//! Fixed-capacity circular storage for one signal's samples, with pre-reduced levels
//! of detail so a query's cost depends on the number of buckets, not samples.
//!
//! # How a query avoids touching every sample
//!
//! Every sample ever appended has a sequence number, counting from zero. Alongside the
//! raw samples the ring keeps a few *levels*. Level 1 stores the min and max of each
//! run of [`FANOUT`] consecutive samples, level 2 the min and max of each run of
//! `FANOUT` level-1 blocks, and so on. Blocks are aligned to sequence numbers, so a
//! block's contents never change once it is complete.
//!
//! To reduce a window, each bucket's time range is first turned into a range of
//! sequence numbers by searching the timestamps. The min and max over that range are
//! then assembled from the largest blocks that fit inside it, falling back to smaller
//! blocks and finally raw samples at the two ragged ends. That takes a few dozen reads
//! per bucket however many samples the bucket spans, and the answer is identical to
//! scanning every sample.
//!
//! # When there are fewer samples than buckets
//!
//! Min/max pairs only make sense when buckets hold several samples each. Zoomed in far
//! enough, most buckets are empty and a pair per bucket describes the signal badly. In
//! that case the ring hands back the samples themselves, plus one neighbour on each
//! side so a line can be drawn to the edges of the window. That is still no more data
//! than one pair per bucket.

use crate::{EngineError, GAP, Sample, SeriesData, Summary};

/// How many items of one level are summarised by one block of the next.
///
/// Larger means fewer levels but more reads at the ragged ends of each range; 16 keeps
/// those reads within a couple of cache lines.
const FANOUT: u64 = 16;

/// The "no samples yet" value for a running `(min, max)`. Any real sample replaces it,
/// and merging it into another pair changes nothing.
const EMPTY: [f32; 2] = [f32::INFINITY, f32::NEG_INFINITY];

/// Widens `acc` to include `value`. A `NaN` fails both comparisons and is ignored.
fn include(acc: &mut [f32; 2], value: f32) {
    if value < acc[0] {
        acc[0] = value;
    }
    if value > acc[1] {
        acc[1] = value;
    }
}

/// Widens `acc` to include another `(min, max)` pair.
fn merge(acc: &mut [f32; 2], pair: [f32; 2]) {
    if pair[0] < acc[0] {
        acc[0] = pair[0];
    }
    if pair[1] > acc[1] {
        acc[1] = pair[1];
    }
}

/// One level of detail: `(min, max)` for every block of `block_len` samples.
struct Level {
    /// Samples summarised by one block at this level.
    block_len: u64,
    /// Circular: the block with index `b` lives at `b % pairs.len()`.
    pairs: Box<[[f32; 2]]>,
}

impl Level {
    fn get(&self, block_index: u64) -> [f32; 2] {
        self.pairs[(block_index % self.pairs.len() as u64) as usize]
    }

    fn set(&mut self, block_index: u64, pair: [f32; 2]) {
        let slot = (block_index % self.pairs.len() as u64) as usize;
        self.pairs[slot] = pair;
    }
}

/// Keeps the newest `capacity` samples of one signal, in time order.
///
/// Timestamps and values live in separate arrays so a range search touches only
/// timestamps.
pub(crate) struct Ring {
    timestamps: Box<[i64]>,
    values: Box<[f64]>,
    /// Number of samples ever appended. The sample with sequence number `s` lives at
    /// physical index `s % capacity` until it is overwritten.
    total: u64,
    /// Samples appended before this ring took over from a smaller one, which callers
    /// count but which are numbered from zero here.
    before: u64,
    /// `levels[k]` summarises blocks of `FANOUT^(k + 1)` samples.
    levels: Vec<Level>,
}

impl Ring {
    pub(crate) fn new(capacity: usize) -> Self {
        let mut levels = Vec::new();
        let mut block_len = FANOUT;
        while block_len <= capacity as u64 {
            // Blocks still fully inside the stored samples number at most
            // capacity / block_len. Two spare slots guarantee that none of them has
            // been overwritten by a newer block.
            let slots = capacity as u64 / block_len + 2;
            levels.push(Level {
                block_len,
                pairs: vec![EMPTY; slots as usize].into_boxed_slice(),
            });
            block_len *= FANOUT;
        }
        Self {
            timestamps: vec![0; capacity].into_boxed_slice(),
            values: vec![0.0; capacity].into_boxed_slice(),
            total: 0,
            before: 0,
            levels,
        }
    }

    /// A ring of `capacity` holding the samples this one stores, numbered on from them,
    /// so a reader following [`Ring::after`] carries on where it was.
    pub(crate) fn grown(&self, capacity: usize) -> Self {
        let mut grown = Self::new(capacity);
        grown.before = self.before + self.first_seq();
        let kept: Vec<Sample> = (self.first_seq()..self.total)
            .map(|seq| self.sample(seq))
            .collect();
        let (times, values): (Vec<i64>, Vec<f64>) = kept.iter().map(|s| (s.t_ns, s.value)).unzip();
        // Already in time order, as this ring took them.
        let _ = grown.append(&times, &values);
        grown
    }

    /// An empty ring of the same capacity, numbered on from this one, so a reader
    /// following [`Ring::after`] is not handed old samples again.
    pub(crate) fn cleared(&self) -> Self {
        let mut cleared = Self::new(self.capacity_samples());
        cleared.before = self.appended();
        cleared
    }

    /// How many samples it holds at most.
    pub(crate) fn capacity_samples(&self) -> usize {
        self.timestamps.len()
    }

    fn capacity(&self) -> u64 {
        self.timestamps.len() as u64
    }

    /// Sequence number of the oldest sample still stored.
    fn first_seq(&self) -> u64 {
        self.total.saturating_sub(self.capacity())
    }

    fn physical(&self, seq: u64) -> usize {
        (seq % self.capacity()) as usize
    }

    fn timestamp(&self, seq: u64) -> i64 {
        self.timestamps[self.physical(seq)]
    }

    pub(crate) fn newest(&self) -> Option<i64> {
        (self.total > 0).then(|| self.timestamp(self.total - 1))
    }

    /// Timestamp of the oldest sample that has not been overwritten yet.
    pub(crate) fn oldest(&self) -> Option<i64> {
        (self.total > 0).then(|| self.timestamp(self.first_seq()))
    }

    pub(crate) fn append(
        &mut self,
        timestamps_ns: &[i64],
        values: &[f64],
    ) -> Result<(), EngineError> {
        // Validate the whole batch before writing so a bad batch leaves no partial data.
        let mut newest_ns = self.newest().unwrap_or(i64::MIN);
        for &got_ns in timestamps_ns {
            if got_ns < newest_ns {
                return Err(EngineError::OutOfOrder { got_ns, newest_ns });
            }
            newest_ns = got_ns;
        }

        for (&t, &v) in timestamps_ns.iter().zip(values) {
            let slot = self.physical(self.total);
            self.timestamps[slot] = t;
            self.values[slot] = v;
            self.total += 1;
            self.summarise_completed_blocks();
        }
        Ok(())
    }

    /// Writes every block that the most recent sample has just completed.
    fn summarise_completed_blocks(&mut self) {
        // Number of finished items at the level below the one being written,
        // starting with raw samples.
        let mut finished = self.total;
        for k in 0..self.levels.len() {
            if !finished.is_multiple_of(FANOUT) {
                break;
            }
            let mut pair = EMPTY;
            if k == 0 {
                for seq in self.total - FANOUT..self.total {
                    // Display precision: f32 is what the renderer consumes.
                    include(&mut pair, self.values[self.physical(seq)] as f32);
                }
            } else {
                for block in finished - FANOUT..finished {
                    merge(&mut pair, self.levels[k - 1].get(block));
                }
            }
            finished /= FANOUT;
            self.levels[k].set(finished - 1, pair);
        }
    }

    /// First sequence number in `[from, end]` whose timestamp is `>= t_ns`.
    ///
    /// Probes at doubling distances from `from` before bisecting, so finding a target
    /// a short way ahead is cheap. Bucket boundaries are searched left to right, which
    /// makes that the common case.
    fn seek(&self, from: u64, end: u64, t_ns: i64) -> u64 {
        let mut lo = from;
        let mut step = 1;
        while lo + step <= end && self.timestamp(lo + step - 1) < t_ns {
            lo += step;
            step *= 2;
        }
        let mut hi = (lo + step - 1).min(end);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.timestamp(mid) < t_ns {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }

    /// Widens `acc` by one item: a raw sample at level 0, otherwise a block.
    fn include_item(&self, level: usize, index: u64, acc: &mut [f32; 2]) {
        if level == 0 {
            include(acc, self.values[self.physical(index)] as f32);
        } else {
            merge(acc, self.levels[level - 1].get(index));
        }
    }

    /// Length in samples of one item at `level`, where level 0 is raw samples.
    fn item_len(&self, level: usize) -> u64 {
        if level == 0 {
            1
        } else {
            self.levels[level - 1].block_len
        }
    }

    /// Min and max over the samples with sequence numbers in `[from, to)`, which must
    /// all still be stored. Returns [`EMPTY`] if the range holds no comparable value.
    fn min_max(&self, from: u64, to: u64) -> [f32; 2] {
        let mut acc = EMPTY;
        let mut at = from;
        let mut level = 0;

        // Going up: consume items until `at` lines up with a block of the next level,
        // for as long as that alignment point is still inside the range.
        while level < self.levels.len() {
            let aligned = at.next_multiple_of(self.item_len(level + 1));
            if aligned > to {
                break;
            }
            let item_len = self.item_len(level);
            while at < aligned {
                self.include_item(level, at / item_len, &mut acc);
                at += item_len;
            }
            level += 1;
        }

        // Going down: take as many whole items as fit, then finish the remainder with
        // smaller ones.
        loop {
            let item_len = self.item_len(level);
            while at + item_len <= to {
                self.include_item(level, at / item_len, &mut acc);
                at += item_len;
            }
            if level == 0 {
                break;
            }
            level -= 1;
        }
        acc
    }

    fn sample(&self, seq: u64) -> Sample {
        let slot = self.physical(seq);
        Sample {
            t_ns: self.timestamps[slot],
            value: self.values[slot],
        }
    }

    /// How many samples were ever appended.
    pub(crate) fn appended(&self) -> u64 {
        self.before + self.total
    }

    /// Up to `limit` samples in the order they were appended, starting with sequence
    /// number `from`, or with the oldest still stored when `from` has been overwritten.
    /// Returns them, the sequence number to ask from next time, and how many samples
    /// from `from` on were overwritten before they were asked for.
    pub(crate) fn after(&self, from: u64, limit: usize) -> (Vec<Sample>, u64, u64) {
        // Numbered as callers count, which includes the samples before `before`.
        let first = self.before + self.first_seq();
        let start = from.max(first);
        let end = (self.before + self.total).min(start.saturating_add(limit as u64));
        let samples = (start..end)
            .map(|seq| self.sample(seq - self.before))
            .collect();
        (samples, end, start.saturating_sub(from))
    }

    /// The newest stored sample taken at or before `t_ns`, if one is stored.
    pub(crate) fn value_at(&self, t_ns: i64) -> Option<Sample> {
        // The first sample taken after `t_ns`; the one before it is the answer.
        let after = match t_ns.checked_add(1) {
            Some(next) => self.seek(self.first_seq(), self.total, next),
            None => self.total,
        };
        (after > self.first_seq()).then(|| self.sample(after - 1))
    }

    /// One sample for each of `points` equal stretches of `t0_ns` to `t1_ns`, both
    /// included: the newest in the stretch, preceded by a gap when the stretch holds
    /// one that the newest does not show, so a path drawn through them breaks where
    /// the signal did. A stretch with no sample gives none.
    ///
    /// The caller guarantees `t1_ns >= t0_ns` and `points > 0`.
    pub(crate) fn picks(&self, t0_ns: i64, t1_ns: i64, points: usize) -> Vec<Sample> {
        let span = i128::from(t1_ns) - i128::from(t0_ns) + 1;
        let points = i128::try_from(points).unwrap_or(i128::MAX).min(span);
        let mut picked = Vec::new();
        let mut from = self.seek(self.first_seq(), self.total, t0_ns);
        for i in 0..points {
            // The last nanosecond of stretch i, so the stretches cover the window.
            let end_ns = i128::from(t0_ns) + span * (i + 1) / points - 1;
            let end_ns = i64::try_from(end_ns).unwrap_or(t1_ns);
            let end = match end_ns.checked_add(1) {
                Some(next) => self.seek(from, self.total, next),
                None => self.total,
            };
            if end > from {
                let newest = self.sample(end - 1);
                if !newest.value.is_nan()
                    && let Some(gap) = (from..end - 1)
                        .map(|seq| self.sample(seq))
                        .find(|sample| sample.value.is_nan())
                {
                    picked.push(gap);
                }
                picked.push(newest);
            }
            from = end;
        }
        picked
    }

    /// Up to `limit` stored samples taken from `t0_ns` to `t1_ns`, both included, the
    /// oldest first.
    pub(crate) fn between(&self, t0_ns: i64, t1_ns: i64, limit: usize) -> Vec<Sample> {
        let from = self.seek(self.first_seq(), self.total, t0_ns);
        let end = match t1_ns.checked_add(1) {
            Some(next) => self.seek(from, self.total, next),
            None => self.total,
        };
        let end = end.min(from.saturating_add(limit as u64));
        (from..end).map(|seq| self.sample(seq)).collect()
    }

    /// The values at `t0_ns` and `t1_ns`, and a summary of the samples taken from one
    /// to the other, both included, all at full precision.
    ///
    /// The caller guarantees `t1_ns >= t0_ns`.
    pub(crate) fn read(
        &self,
        t0_ns: i64,
        t1_ns: i64,
    ) -> (Option<Sample>, Option<Sample>, Option<Summary>) {
        let from = self.seek(self.first_seq(), self.total, t0_ns);
        let end = match t1_ns.checked_add(1) {
            Some(next) => self.seek(from, self.total, next),
            None => self.total,
        };

        let (mut count, mut sum) = (0u64, 0.0);
        let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
        for seq in from..end {
            let value = self.values[self.physical(seq)];
            if value.is_nan() {
                continue;
            }
            count += 1;
            sum += value;
            min = min.min(value);
            max = max.max(value);
        }
        let summary = (count > 0).then(|| Summary {
            count,
            min,
            max,
            mean: sum / count as f64,
        });
        (self.value_at(t0_ns), self.value_at(t1_ns), summary)
    }

    /// Reduces the window `[t0_ns, t1_ns)` to at most one pair of numbers per bucket.
    ///
    /// The caller guarantees `t1_ns > t0_ns` and `buckets > 0`.
    pub(crate) fn reduce(&self, t0_ns: i64, t1_ns: i64, buckets: usize) -> SeriesData {
        let end = self.seek(self.first_seq(), self.total, t1_ns);
        let from = self.seek(self.first_seq(), end, t0_ns);

        // Two spare places for the neighbours on either side of the window.
        if end - from + 2 <= buckets as u64 {
            SeriesData::Points(self.points(from, end, t0_ns, t1_ns))
        } else {
            SeriesData::Buckets(self.buckets(from, end, t0_ns, t1_ns, buckets))
        }
    }

    /// The samples with sequence numbers in `[from, end)` as `[x, value]` pairs, with
    /// the stored sample just before and just after them when those exist. `x` is the
    /// sample's position in the window: 0 at `t0_ns`, 1 at `t1_ns`.
    fn points(&self, from: u64, end: u64, t0_ns: i64, t1_ns: i64) -> Vec<f32> {
        let first = if from > self.first_seq() {
            from - 1
        } else {
            from
        };
        let last = if end < self.total { end + 1 } else { end };
        // f64 keeps nanosecond differences exact up to about 104 days, far beyond any
        // window in which a signal is sparse enough to be returned as points.
        let span = (i128::from(t1_ns) - i128::from(t0_ns)) as f64;

        let mut out = Vec::with_capacity((last - first) as usize * 2);
        for seq in first..last {
            let slot = self.physical(seq);
            let offset = (i128::from(self.timestamps[slot]) - i128::from(t0_ns)) as f64;
            out.push((offset / span) as f32);
            out.push(self.values[slot] as f32);
        }
        out
    }

    /// One `[min, max]` pair per equal-width bucket for the samples with sequence
    /// numbers in `[from, end)`, which are the ones inside `[t0_ns, t1_ns)`.
    ///
    /// A bucket with no comparable sample holds `NaN` twice, except where it has to say
    /// that the signal was interrupted: see [`GAP`].
    fn buckets(&self, mut from: u64, end: u64, t0_ns: i64, t1_ns: i64, buckets: usize) -> Vec<f32> {
        let mut out = vec![f32::NAN; buckets * 2];
        let count = buckets as i128;
        // i128 because a span of hours in nanoseconds times a bucket count overflows i64.
        let span = i128::from(t1_ns) - i128::from(t0_ns);

        // The last bucket that held a real value, and whether a `NaN` sample has been
        // seen since that value. A `NaN` is how a source says "nothing was measured
        // here", so a line must not be drawn across it.
        let mut last_filled: Option<usize> = None;
        let mut interrupted = false;

        for bucket in 0..buckets {
            if from >= end {
                break;
            }
            // A sample at time t belongs to bucket floor((t - t0) * buckets / span).
            // The first timestamp of the next bucket is therefore t0 plus the ceiling
            // of (bucket + 1) * span / buckets.
            let offset = ((bucket as i128 + 1) * span + count - 1) / count;
            let boundary_ns = (i128::from(t0_ns) + offset) as i64;

            let to = self.seek(from, end, boundary_ns);
            if to == from {
                continue;
            }
            let [min, max] = self.min_max(from, to);
            if min <= max {
                // Only an interruption wider than a bucket can be seen, and it is
                // marked in the first empty bucket after the value it follows.
                let starts_with_nan = self.values[self.physical(from)].is_nan();
                if let Some(before) = last_filled
                    && (interrupted || starts_with_nan)
                    && bucket > before + 1
                {
                    out[(before + 1) * 2..(before + 2) * 2].copy_from_slice(&GAP);
                }
                out[bucket * 2] = min;
                out[bucket * 2 + 1] = max;
                last_filled = Some(bucket);
                interrupted = self.values[self.physical(to - 1)].is_nan();
            } else {
                // Every sample here was NaN.
                interrupted = true;
            }
            from = to;
        }
        out
    }
}
