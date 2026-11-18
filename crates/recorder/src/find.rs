//! Finding where a signal went above or below a value, across the recordings in the
//! folder.
//!
//! A stretch starts at the first sample seen on the wanted side of the value and ends
//! at the first sample seen back on the other side, or at a gap. The signal crossed
//! somewhere between two samples, so a stretch is as long as the signal can be said to
//! have been there, never longer. One still going at the last sample ends at that
//! sample.
//!
//! Only the signal asked about is decoded, but a recording keeps every signal's
//! samples in the same chunks, so each chunk is still read and unpacked: a search
//! takes about as long as reading the recordings that hold the signal.

use std::collections::BTreeMap;
use std::fs::File;
use std::path::Path;

use mcap::sans_io::indexed_reader::{IndexedReader, IndexedReaderOptions, ReadOrder};
use serde::{Deserialize, Serialize};

use crate::RecordError;
use crate::format::{SIGNALS, SampleMessage, from_log_time};
use crate::library::{self, Listing};
use crate::replay::{Index, read_index, read_messages};

/// Which side of the value to look for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// Greater than the value.
    Above,
    /// Less than the value.
    Below,
}

/// What to look for: a signal, by the name it was recorded under, on one side of a
/// value. A sample equal to the value is on neither side.
#[derive(Debug, Clone, PartialEq)]
pub struct Wanted {
    /// The signal's name, such as `motor1/position`.
    pub signal: String,
    /// The side of `value` to look for.
    pub side: Side,
    /// The value to compare each sample with.
    pub value: f64,
}

impl Wanted {
    /// Whether a sample of `value` is on the wanted side. A gap never is.
    pub(crate) fn holds(&self, value: f64) -> bool {
        match self.side {
            Side::Above => value > self.value,
            Side::Below => value < self.value,
        }
    }

    /// The one of two samples that is further on the wanted side.
    pub(crate) fn further(&self, a: f64, b: f64) -> f64 {
        match self.side {
            Side::Above => a.max(b),
            Side::Below => a.min(b),
        }
    }
}

/// One stretch during which the signal stayed on the wanted side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stretch {
    /// The first sample on the wanted side.
    pub t0_ns: i64,
    /// The first sample back on the other side, or the gap, that ended it; or the last
    /// sample of the signal if it was still there.
    pub t1_ns: i64,
    /// The sample furthest on the wanted side: the highest when looking above, the
    /// lowest when looking below.
    pub extreme: f64,
}

/// The stretches found in one recording.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// The recording, as [`Listing::file`] names it.
    pub file: String,
    /// The signal's unit in this recording.
    pub unit: String,
    /// The stretches, oldest first, up to the limit asked for.
    pub stretches: Vec<Stretch>,
    /// How many more stretches there were past the limit.
    pub more: usize,
}

/// What a search of the folder came to.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Search {
    /// The recordings with at least one stretch, newest first.
    pub found: Vec<Found>,
    /// How many recordings hold the signal and were read through.
    pub searched: usize,
    /// How many recordings are being written, and so are searched once they end.
    pub writing: usize,
    /// How many recordings could not be searched: never finished, or unreadable.
    pub unread: usize,
}

/// A signal some recording holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedSignal {
    /// Its name.
    pub name: String,
    /// Its unit, in the newest recording that holds it.
    pub unit: String,
}

/// Collects stretches from one signal's samples, given in order of time.
struct Scan<'a> {
    wanted: &'a Wanted,
    limit: usize,
    open: Option<Stretch>,
    stretches: Vec<Stretch>,
    more: usize,
}

impl<'a> Scan<'a> {
    fn new(wanted: &'a Wanted, limit: usize) -> Self {
        Self {
            wanted,
            limit,
            open: None,
            stretches: Vec::new(),
            more: 0,
        }
    }

    fn sample(&mut self, t_ns: i64, value: f64) {
        if self.wanted.holds(value) {
            match &mut self.open {
                Some(stretch) => {
                    stretch.t1_ns = t_ns;
                    stretch.extreme = self.wanted.further(stretch.extreme, value);
                }
                None => {
                    self.open = Some(Stretch {
                        t0_ns: t_ns,
                        t1_ns: t_ns,
                        extreme: value,
                    });
                }
            }
        } else if let Some(mut stretch) = self.open.take() {
            stretch.t1_ns = t_ns;
            self.close(stretch);
        }
    }

    fn close(&mut self, stretch: Stretch) {
        if self.stretches.len() < self.limit {
            self.stretches.push(stretch);
        } else {
            self.more += 1;
        }
    }

    /// The stretches, and how many more there were past the limit.
    fn finish(mut self) -> (Vec<Stretch>, usize) {
        if let Some(stretch) = self.open.take() {
            self.close(stretch);
        }
        (self.stretches, self.more)
    }
}

/// The unit of the signal called `name` in a recording, or `None` if it holds no such
/// signal.
fn unit_of(index: &Index, name: &str) -> Option<String> {
    let topic = format!("{SIGNALS}{name}");
    index
        .summary
        .channels
        .values()
        .find(|channel| channel.topic == topic)
        .map(|channel| channel.metadata.get("unit").cloned().unwrap_or_default())
}

/// Searches the recording at `path`. `None` when it does not hold the signal.
fn search_one(
    path: &Path,
    wanted: &Wanted,
    limit: usize,
) -> Result<Option<(String, Vec<Stretch>, usize)>, RecordError> {
    let index = read_index(path)?.ok_or_else(|| RecordError::Unfinished {
        path: path.to_owned(),
    })?;
    let Some(unit) = unit_of(&index, &wanted.signal) else {
        return Ok(None);
    };
    let mut file = File::open(path).map_err(|e| RecordError::io(path, e))?;
    let reader = IndexedReader::new_with_options(
        &index.summary,
        IndexedReaderOptions::new()
            .with_order(ReadOrder::LogTime)
            .include_topics([format!("{SIGNALS}{}", wanted.signal)]),
    )
    .map_err(|e| RecordError::mcap(path, e))?;
    let mut scan = Scan::new(wanted, limit);
    read_messages(path, &mut file, reader, |header, data| {
        // A sample that cannot be read is a gap, as it would be when played back.
        let value =
            serde_json::from_slice::<SampleMessage>(data).map_or(f64::NAN, |sample| sample.value());
        scan.sample(from_log_time(header.log_time), value);
        true
    })?;
    let (stretches, more) = scan.finish();
    Ok(Some((unit, stretches, more)))
}

/// Searches every recording in `listed`, which is the folder's listing, for `wanted`,
/// keeping at most `limit` stretches of each recording.
pub(crate) fn search(folder: &Path, listed: &[Listing], wanted: &Wanted, limit: usize) -> Search {
    let mut search = Search::default();
    for listing in listed {
        if listing.writing {
            search.writing += 1;
            continue;
        }
        if listing.problem.is_some() {
            search.unread += 1;
            continue;
        }
        let one = library::resolve(folder, &listing.file)
            .and_then(|path| search_one(&path, wanted, limit));
        match one {
            Ok(Some((unit, stretches, more))) => {
                search.searched += 1;
                if !stretches.is_empty() {
                    search.found.push(Found {
                        file: listing.file.clone(),
                        unit,
                        stretches,
                        more,
                    });
                }
            }
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(file = %listing.file, %error, "a recording could not be searched");
                search.unread += 1;
            }
        }
    }
    search
}

/// Every signal the recordings in `listed` hold, by name. Reads only the index at the
/// end of each file.
pub(crate) fn signals(folder: &Path, listed: &[Listing]) -> Vec<RecordedSignal> {
    let mut units = BTreeMap::new();
    // Newest first, so the newest recording's unit is the one kept.
    for listing in listed {
        if listing.writing || listing.problem.is_some() {
            continue;
        }
        let Ok(Some(index)) =
            library::resolve(folder, &listing.file).and_then(|path| read_index(&path))
        else {
            continue;
        };
        for channel in index.summary.channels.values() {
            if let Some(name) = channel.topic.strip_prefix(SIGNALS) {
                units
                    .entry(name.to_owned())
                    .or_insert_with(|| channel.metadata.get("unit").cloned().unwrap_or_default());
            }
        }
    }
    units
        .into_iter()
        .map(|(name, unit)| RecordedSignal { name, unit })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn above(value: f64) -> Wanted {
        Wanted {
            signal: "motor1/current".to_owned(),
            side: Side::Above,
            value,
        }
    }

    fn below(value: f64) -> Wanted {
        Wanted {
            side: Side::Below,
            ..above(value)
        }
    }

    fn scan(wanted: &Wanted, limit: usize, samples: &[(i64, f64)]) -> (Vec<Stretch>, usize) {
        let mut scan = Scan::new(wanted, limit);
        for &(t_ns, value) in samples {
            scan.sample(t_ns, value);
        }
        scan.finish()
    }

    fn stretch(t0_ns: i64, t1_ns: i64, extreme: f64) -> Stretch {
        Stretch {
            t0_ns,
            t1_ns,
            extreme,
        }
    }

    #[test]
    fn scan_should_find_nothing_when_no_sample_is_above() {
        let (found, more) = scan(&above(2.0), 10, &[(10, 1.0), (20, 1.9)]);

        assert_eq!((found, more), (Vec::new(), 0));
    }

    #[test]
    fn scan_should_end_a_stretch_at_the_first_sample_back_on_the_other_side() {
        let samples = [(10, 1.0), (20, 2.5), (30, 3.0), (40, 1.0), (50, 1.0)];

        let (found, _) = scan(&above(2.0), 10, &samples);

        assert_eq!(found, vec![stretch(20, 40, 3.0)]);
    }

    #[test]
    fn scan_should_end_a_stretch_still_going_at_the_last_sample() {
        let (found, _) = scan(&above(2.0), 10, &[(10, 1.0), (20, 2.5), (30, 2.6)]);

        assert_eq!(found, vec![stretch(20, 30, 2.6)]);
    }

    #[test]
    fn scan_should_not_count_a_sample_equal_to_the_value() {
        let (found, _) = scan(&above(2.0), 10, &[(10, 2.0), (20, 2.0)]);

        assert_eq!(found, Vec::new());
    }

    #[test]
    fn scan_should_end_a_stretch_at_a_gap() {
        let samples = [(10, 3.0), (20, f64::NAN), (30, 3.0)];

        let (found, _) = scan(&above(2.0), 10, &samples);

        assert_eq!(found, vec![stretch(10, 20, 3.0), stretch(30, 30, 3.0)]);
    }

    #[test]
    fn scan_should_keep_the_lowest_sample_when_looking_below() {
        let samples = [(10, 0.5), (20, -4.0), (30, 0.2), (40, 1.0)];

        let (found, _) = scan(&below(1.0), 10, &samples);

        assert_eq!(found, vec![stretch(10, 40, -4.0)]);
    }

    #[test]
    fn scan_should_find_each_stretch_apart() {
        let samples = [(10, 3.0), (20, 1.0), (30, 4.0), (40, 1.0)];

        let (found, _) = scan(&above(2.0), 10, &samples);

        assert_eq!(found, vec![stretch(10, 20, 3.0), stretch(30, 40, 4.0)]);
    }

    #[test]
    fn scan_should_count_the_stretches_past_the_limit() {
        let samples = [
            (10, 3.0),
            (20, 1.0),
            (30, 4.0),
            (40, 1.0),
            (50, 5.0),
            (60, 1.0),
        ];

        let (found, more) = scan(&above(2.0), 1, &samples);

        assert_eq!((found, more), (vec![stretch(10, 20, 3.0)], 2));
    }
}
