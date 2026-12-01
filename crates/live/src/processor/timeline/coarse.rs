//! The tracks of a very large recording, held in bounded memory.
//!
//! Keeping every message's log time costs eight bytes a message: 400 MB for 50 million.
//! Past [`Limits::exact_most`] messages, the times are read in order a part at a time
//! (`disrupt_files::Source::times_in_order`), never all held: each topic keeps how many
//! of its messages fall in each of [`Limits::buckets`] equal stretches of the recording,
//! as running totals (eight bytes a stretch, 512 KB a topic at the default), and its gaps,
//! found by the ledger as the times pass, exactly as for a small recording. The topics
//! with fewest messages still keep every time, smallest first, while they fit in
//! [`Limits::exact_budget`]: cameras, logs and other slow topics stay exact.
//!
//! A column as wide as a stretch or wider is counted from the totals: exactly at the
//! stretches' edges, and between them as if a stretch's messages were spread evenly. A
//! column finer than a stretch is counted from the exact times of just the time asked
//! about, read from the file's message indexes and kept for the next question
//! ([`Window`]).

use std::collections::BTreeMap;

use disrupt_files::{Source, TIMES_BATCH, Topics};
use disrupt_ledger::Ledger;

use super::{Gap, Track, edge, gap_of};

/// When a recording's times are summarised, and how finely.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Past this many messages, the times are summarised rather than kept.
    pub exact_most: u64,
    /// How many times, in all, the smallest topics of a summarised recording keep.
    pub exact_budget: u64,
    /// How many equal stretches a summarised topic's messages are counted in.
    pub buckets: usize,
    /// The most exact times read for one question finer than a stretch.
    pub window_most: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            exact_most: 10_000_000,
            exact_budget: 8_000_000,
            buckets: 1 << 16,
            window_most: 4_000_000,
        }
    }
}

/// A topic's messages counted in equal stretches of the recording.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Coarse {
    /// Where the first stretch starts, in nanoseconds.
    pub from: u64,
    /// How long each stretch is.
    pub bucket_ns: u64,
    /// `totals[i]` is how many messages come before stretch `i`; one more than there
    /// are stretches.
    pub totals: Vec<u64>,
}

impl Coarse {
    /// Messages logged before `t`, between stretches' edges as if spread evenly.
    fn before(&self, t: u64) -> f64 {
        let stretches = self.totals.len() - 1;
        if t <= self.from {
            return 0.0;
        }
        let into = t - self.from;
        let i = usize::try_from(into / self.bucket_ns).unwrap_or(usize::MAX);
        if i >= stretches {
            return self.totals[stretches] as f64;
        }
        let share = (into % self.bucket_ns) as f64 / self.bucket_ns as f64;
        self.totals[i] as f64 + share * (self.totals[i + 1] - self.totals[i]) as f64
    }

    /// How many messages fall in each of `columns` equal stretches of `[from, to)`.
    pub fn columns(&self, from: u64, to: u64, columns: usize) -> Vec<u32> {
        let mut out = Vec::with_capacity(columns);
        let mut start = self.before(from).round();
        for i in 0..columns {
            let end = self.before(edge(from, to, columns, i + 1)).round();
            out.push(u32::try_from((end - start).max(0.0) as u64).unwrap_or(u32::MAX));
            start = end;
        }
        out
    }

    /// About how many messages fall in `[from, to)`.
    pub fn about(&self, from: u64, to: u64) -> u64 {
        (self.before(to) - self.before(from)).max(0.0) as u64
    }
}

/// One topic as it is read.
struct Reading {
    ledger_id: u64,
    exact: bool,
    times: Vec<u64>,
    counts: Vec<u64>,
    gaps: Vec<Gap>,
    count: u64,
    first: Option<u64>,
    last: Option<u64>,
}

/// Every topic's track of `files`, whose messages lie in `span` and number `counts` by
/// topic (as its summary says), its times summarised as [`Limits`] says. Blocks.
pub fn summarise(
    files: &Source,
    span: (u64, u64),
    counts: &BTreeMap<String, u64>,
    limits: &Limits,
) -> Result<BTreeMap<String, Track>, String> {
    let (start, end) = span;
    let buckets = limits.buckets.max(1);
    let bucket_ns = (end.saturating_sub(start) / buckets as u64).saturating_add(1);
    // The topics that keep every time: the smallest, while they fit.
    let mut by_size: Vec<(&String, &u64)> = counts.iter().collect();
    by_size.sort_by_key(|(_, n)| **n);
    let mut kept = 0u64;
    let mut exact = std::collections::BTreeSet::new();
    for (topic, &n) in by_size {
        if kept + n > limits.exact_budget {
            break;
        }
        kept += n;
        exact.insert(topic.clone());
    }
    let mut ledger = Ledger::new();
    let mut reading: BTreeMap<String, Reading> = BTreeMap::new();
    files
        .times_in_order(TIMES_BATCH, |part| {
            for (topic, list) in part {
                let next = reading.len() as u64;
                let track = reading.entry(topic.clone()).or_insert_with(|| Reading {
                    ledger_id: next,
                    exact: exact.contains(&topic),
                    times: Vec::new(),
                    counts: vec![0; buckets],
                    gaps: Vec::new(),
                    count: 0,
                    first: None,
                    last: None,
                });
                for &t in &list {
                    let i = usize::try_from(t.saturating_sub(start) / bucket_ns)
                        .unwrap_or(usize::MAX)
                        .min(buckets - 1);
                    track.counts[i] += 1;
                    for finding in ledger.receive(track.ledger_id, t, 0, None) {
                        if let Some(gap) = gap_of(&finding) {
                            track.gaps.push(gap);
                        }
                    }
                }
                track.count += list.len() as u64;
                track.first = track.first.or(list.first().copied());
                track.last = list.last().copied().or(track.last);
                if track.exact {
                    track.times.extend(list);
                }
            }
            true
        })
        .map_err(|e| e.to_string())?;
    Ok(reading
        .into_iter()
        .map(|(topic, r)| {
            let coarse = (!r.exact).then(|| {
                let mut totals = Vec::with_capacity(buckets + 1);
                let mut sum = 0;
                totals.push(0);
                for n in r.counts {
                    sum += n;
                    totals.push(sum);
                }
                Coarse {
                    from: start,
                    bucket_ns,
                    totals,
                }
            });
            (
                topic,
                Track {
                    times: r.times,
                    gaps: r.gaps,
                    coarse,
                    count: r.count,
                    first: r.first,
                    last: r.last,
                },
            )
        })
        .collect())
}

/// The exact times of some topics over a stretch, read for questions finer than the
/// summary's stretches and kept for the next.
#[derive(Debug, Default)]
pub struct Window {
    from: u64,
    to: u64,
    times: BTreeMap<String, Vec<u64>>,
}

impl Window {
    /// The exact times of `topic` over `[from, to)`, reading them, and those of `others`
    /// beside it, unless what is kept covers them already. Blocks.
    pub fn times(
        &mut self,
        files: &Source,
        topic: &str,
        others: &[&str],
        from: u64,
        to: u64,
    ) -> Result<&[u64], String> {
        let covered = self.from <= from && to <= self.to && self.times.contains_key(topic);
        if !covered {
            let mut wanted: Vec<String> = others.iter().map(|t| (*t).to_owned()).collect();
            wanted.push(topic.to_owned());
            let mut read = files
                .times_between(&Topics::only(wanted.iter().cloned()), from..to)
                .map_err(|e| e.to_string())?;
            // A topic with nothing in the stretch is still known to have nothing.
            for name in wanted {
                read.entry(name).or_default();
            }
            *self = Window {
                from,
                to,
                times: read,
            };
        }
        Ok(self.times.get(topic).map_or(&[][..], Vec::as_slice))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn coarse(counts: &[u64], bucket_ns: u64) -> Coarse {
        let mut totals = vec![0];
        for n in counts {
            totals.push(totals.last().copied().unwrap_or(0) + n);
        }
        Coarse {
            from: 100,
            bucket_ns,
            totals,
        }
    }

    #[test]
    fn columns_as_wide_as_the_stretches_should_count_them_exactly() {
        let c = coarse(&[3, 0, 5, 1], 10);

        assert_eq!(c.columns(100, 140, 2), [3, 6]);
        assert_eq!(c.columns(100, 140, 4), [3, 0, 5, 1]);
    }

    #[test]
    fn columns_finer_than_a_stretch_should_share_its_messages_without_losing_any() {
        let c = coarse(&[4, 4], 10);

        let counts = c.columns(100, 120, 8);

        assert_eq!(counts.iter().sum::<u32>(), 8);
        assert_eq!(counts, [1, 1, 1, 1, 1, 1, 1, 1]);
    }

    #[test]
    fn columns_outside_the_recording_should_count_nothing() {
        let c = coarse(&[3, 3], 10);

        assert_eq!(c.columns(0, 100, 2), [0, 0]);
        assert_eq!(c.columns(120, 200, 2), [0, 0]);
    }
}
