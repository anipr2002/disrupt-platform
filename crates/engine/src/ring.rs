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

use crate::EngineError;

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
            levels,
        }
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

    /// Folds every sample in `[t0_ns, t1_ns)` into `out`, which holds `[min, max]` pairs
    /// for equal-width buckets and must arrive filled with `NaN`.
    ///
    /// The caller guarantees `t1_ns > t0_ns` and that `out.len()` is even and non-zero.
    pub(crate) fn decimate(&self, t0_ns: i64, t1_ns: i64, out: &mut [f32]) {
        let buckets = (out.len() / 2) as i128;
        // i128 because a span of hours in nanoseconds times a bucket count overflows i64.
        let span = i128::from(t1_ns) - i128::from(t0_ns);

        let end = self.seek(self.first_seq(), self.total, t1_ns);
        let mut from = self.seek(self.first_seq(), end, t0_ns);

        let (pairs, _) = out.as_chunks_mut::<2>();
        for (bucket, pair) in pairs.iter_mut().enumerate() {
            if from >= end {
                break;
            }
            // A sample at time t belongs to bucket floor((t - t0) * buckets / span).
            // The first timestamp of the next bucket is therefore t0 plus the ceiling
            // of (bucket + 1) * span / buckets.
            let offset = ((bucket as i128 + 1) * span + buckets - 1) / buckets;
            let boundary_ns = (i128::from(t0_ns) + offset) as i64;

            let to = self.seek(from, end, boundary_ns);
            if to > from {
                let [min, max] = self.min_max(from, to);
                // A range of only NaN samples leaves min above max; keep the bucket empty.
                if min <= max {
                    pair[0] = min;
                    pair[1] = max;
                }
                from = to;
            }
        }
    }
}
