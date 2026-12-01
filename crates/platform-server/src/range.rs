//! Which bytes of a recording a request's `Range` header asks for (RFC 9110, §14).
//!
//! One range, or several, which a reader asks for to read many small parts of a file at
//! once, such as every chunk's message indexes: those are sorted, those that overlap or
//! touch are joined, and those wholly outside the file left out. What the header says
//! that is not a valid set of ranges of bytes (another unit, numbers that do not parse,
//! more than [`MOST_RANGES`]) is ignored, as the RFC allows, and the file is sent whole.

/// The most ranges answered in one request; more are taken as a broken client's, as the
/// RFC suggests, and ignored.
pub(crate) const MOST_RANGES: usize = 1024;

/// What to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Wanted {
    /// The whole file: `200 OK`.
    Whole,
    /// Bytes `first` to `last`, both included: `206 Partial Content`.
    Part {
        /// The first byte.
        first: u64,
        /// The last byte, within the file.
        last: u64,
    },
    /// Several ranges, first and last byte each, within the file, in order, apart:
    /// `206 Partial Content` as `multipart/byteranges`.
    Parts(Vec<(u64, u64)>),
    /// Ranges wholly outside the file: `416 Range Not Satisfiable`.
    Outside,
}

/// What one range of a header asks for.
enum One {
    Part(u64, u64),
    Outside,
    Invalid,
}

/// What `header` asks for of a file `len` bytes long.
pub(crate) fn wanted(header: Option<&str>, len: u64) -> Wanted {
    let Some(spec) = header.and_then(|h| h.trim().strip_prefix("bytes=")) else {
        return Wanted::Whole;
    };
    let specs: Vec<&str> = spec.split(',').collect();
    if specs.len() > MOST_RANGES {
        return Wanted::Whole;
    }
    let mut parts: Vec<(u64, u64)> = Vec::with_capacity(specs.len());
    for spec in specs {
        match one(spec, len) {
            One::Part(first, last) => parts.push((first, last)),
            One::Outside => {}
            One::Invalid => return Wanted::Whole,
        }
    }
    parts.sort_unstable();
    let mut joined: Vec<(u64, u64)> = Vec::with_capacity(parts.len());
    for (first, last) in parts {
        match joined.last_mut() {
            Some((_, end)) if first <= end.saturating_add(1) => *end = (*end).max(last),
            _ => joined.push((first, last)),
        }
    }
    match joined[..] {
        [] => Wanted::Outside,
        [(first, last)] => Wanted::Part { first, last },
        _ => Wanted::Parts(joined),
    }
}

/// What one range, `a-b`, `a-` or `-n`, asks for of a file `len` bytes long.
fn one(spec: &str, len: u64) -> One {
    let Some((first, last)) = spec.trim().split_once('-') else {
        return One::Invalid;
    };
    let number = |text: &str| -> Option<u64> {
        let text = text.trim();
        (!text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()))
            .then(|| text.parse().ok())
            .flatten()
    };
    match (first.trim().is_empty(), number(first), number(last)) {
        // `-n`: the last n bytes.
        (true, _, Some(suffix)) => {
            if suffix == 0 || len == 0 {
                One::Outside
            } else {
                One::Part(len.saturating_sub(suffix), len - 1)
            }
        }
        // `a-` and `a-b`.
        (false, Some(first), last) if last.is_some() || last_is_open(spec) => {
            if last.is_some_and(|last| last < first) {
                return One::Invalid;
            }
            if first >= len {
                return One::Outside;
            }
            One::Part(first, last.map_or(len - 1, |last| last.min(len - 1)))
        }
        _ => One::Invalid,
    }
}

/// Whether `a-b` leaves `b` out.
fn last_is_open(spec: &str) -> bool {
    spec.split_once('-')
        .is_some_and(|(_, last)| last.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(first: u64, last: u64) -> Wanted {
        Wanted::Part { first, last }
    }

    #[test]
    fn no_header_should_ask_for_the_whole_file() {
        assert_eq!(wanted(None, 100), Wanted::Whole);
    }

    #[test]
    fn a_range_should_give_its_first_and_last_bytes() {
        assert_eq!(wanted(Some("bytes=0-1023"), 4096), part(0, 1023));
        assert_eq!(wanted(Some("bytes= 10 - 19 "), 4096), part(10, 19));
    }

    #[test]
    fn a_range_past_the_end_should_stop_at_the_last_byte() {
        assert_eq!(wanted(Some("bytes=4000-9999"), 4096), part(4000, 4095));
    }

    #[test]
    fn an_open_range_should_run_to_the_end() {
        assert_eq!(wanted(Some("bytes=4000-"), 4096), part(4000, 4095));
    }

    #[test]
    fn a_suffix_should_give_the_last_bytes() {
        assert_eq!(wanted(Some("bytes=-37"), 4096), part(4059, 4095));
        assert_eq!(wanted(Some("bytes=-99999"), 4096), part(0, 4095));
    }

    #[test]
    fn a_range_starting_past_the_end_should_be_outside_the_file() {
        assert_eq!(wanted(Some("bytes=4096-"), 4096), Wanted::Outside);
        assert_eq!(wanted(Some("bytes=-0"), 4096), Wanted::Outside);
        assert_eq!(wanted(Some("bytes=0-0"), 0), Wanted::Outside);
    }

    #[test]
    fn what_is_not_one_valid_range_should_be_ignored() {
        for header in [
            "bytes=0-1,5-x",
            "bytes=0-1,",
            "items=0-1",
            "bytes=9-1",
            "bytes=a-b",
            "bytes=-",
            "bytes=1",
            "bytes=+1-2",
        ] {
            assert_eq!(wanted(Some(header), 4096), Wanted::Whole, "{header}");
        }
    }

    #[test]
    fn several_ranges_should_each_be_given_in_order() {
        assert_eq!(
            wanted(Some("bytes=500-599, 0-9,-10"), 4096),
            Wanted::Parts(vec![(0, 9), (500, 599), (4086, 4095)])
        );
    }

    #[test]
    fn ranges_that_overlap_or_touch_should_be_joined() {
        assert_eq!(
            wanted(Some("bytes=0-9,10-19,15-30,100-110"), 4096),
            Wanted::Parts(vec![(0, 30), (100, 110)])
        );
        assert_eq!(wanted(Some("bytes=0-9,5-19"), 4096), part(0, 19));
    }

    #[test]
    fn ranges_outside_the_file_should_be_left_out_of_several() {
        assert_eq!(wanted(Some("bytes=0-9,5000-6000"), 4096), part(0, 9));
        assert_eq!(wanted(Some("bytes=5000-,6000-7000"), 4096), Wanted::Outside);
    }

    #[test]
    fn more_ranges_than_are_answered_should_be_ignored() {
        let many: Vec<String> = (0..=MOST_RANGES as u64)
            .map(|i| format!("{}-{}", i * 10, i * 10 + 1))
            .collect();

        assert_eq!(
            wanted(Some(&format!("bytes={}", many.join(","))), 1 << 20),
            Wanted::Whole
        );
    }
}
