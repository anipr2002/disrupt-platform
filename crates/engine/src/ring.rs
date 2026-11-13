//! Fixed-capacity circular storage for one signal's samples.

use crate::EngineError;

/// Keeps the newest `capacity` samples of one signal, in time order.
///
/// Timestamps and values live in separate arrays so a range search touches only
/// timestamps.
pub(crate) struct Ring {
    timestamps: Box<[i64]>,
    values: Box<[f64]>,
    /// Physical index the next sample will be written to.
    head: usize,
    len: usize,
}

impl Ring {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            timestamps: vec![0; capacity].into_boxed_slice(),
            values: vec![0.0; capacity].into_boxed_slice(),
            head: 0,
            len: 0,
        }
    }

    fn capacity(&self) -> usize {
        self.timestamps.len()
    }

    /// Maps a logical index (0 = oldest stored sample) to a physical array index.
    fn physical(&self, logical: usize) -> usize {
        (self.head + self.capacity() - self.len + logical) % self.capacity()
    }

    pub(crate) fn newest(&self) -> Option<i64> {
        (self.len > 0).then(|| self.timestamps[self.physical(self.len - 1)])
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

        let capacity = self.capacity();
        for (&t, &v) in timestamps_ns.iter().zip(values) {
            self.timestamps[self.head] = t;
            self.values[self.head] = v;
            self.head = (self.head + 1) % capacity;
            self.len = (self.len + 1).min(capacity);
        }
        Ok(())
    }

    /// Logical index of the first sample with a timestamp `>= t_ns`.
    fn lower_bound(&self, t_ns: i64) -> usize {
        let (mut lo, mut hi) = (0, self.len);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.timestamps[self.physical(mid)] < t_ns {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }

    /// Folds every sample in `[t0_ns, t1_ns)` into `out`, which holds `[min, max]` pairs
    /// for equal-width buckets and must arrive filled with `NaN`.
    ///
    /// The caller guarantees `t1_ns > t0_ns` and that `out.len()` is even and non-zero.
    pub(crate) fn decimate(&self, t0_ns: i64, t1_ns: i64, out: &mut [f32]) {
        let buckets = (out.len() / 2) as i128;
        // i128 because a span of hours in nanoseconds times a bucket count overflows i64.
        let span = i128::from(t1_ns) - i128::from(t0_ns);

        for logical in self.lower_bound(t0_ns)..self.len {
            let physical = self.physical(logical);
            let t_ns = self.timestamps[physical];
            if t_ns >= t1_ns {
                break;
            }
            let bucket = ((i128::from(t_ns) - i128::from(t0_ns)) * buckets / span) as usize;
            // Display precision: f32 is what the GPU consumes.
            let value = self.values[physical] as f32;
            let (min, max) = (bucket * 2, bucket * 2 + 1);
            if out[min].is_nan() || value < out[min] {
                out[min] = value;
            }
            if out[max].is_nan() || value > out[max] {
                out[max] = value;
            }
        }
    }
}
