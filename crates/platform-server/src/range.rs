//! Which bytes of a recording a request's `Range` header asks for (RFC 9110, §14).
//!
//! One range a request, which is all a reader of recordings asks for. What the header
//! says that is not one valid range of bytes (several ranges, another unit, numbers that
//! do not parse) is ignored, as the RFC allows, and the file is sent whole.

/// What to send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    /// A range wholly outside the file: `416 Range Not Satisfiable`.
    Outside,
}

/// What `header` asks for of a file `len` bytes long.
pub(crate) fn wanted(header: Option<&str>, len: u64) -> Wanted {
    let Some(spec) = header.and_then(|h| h.trim().strip_prefix("bytes=")) else {
        return Wanted::Whole;
    };
    if spec.contains(',') {
        return Wanted::Whole;
    }
    let Some((first, last)) = spec.trim().split_once('-') else {
        return Wanted::Whole;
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
                Wanted::Outside
            } else {
                Wanted::Part {
                    first: len.saturating_sub(suffix),
                    last: len - 1,
                }
            }
        }
        // `a-` and `a-b`.
        (false, Some(first), last) if last.is_some() || last_is_open(spec) => {
            if last.is_some_and(|last| last < first) {
                return Wanted::Whole;
            }
            if first >= len {
                return Wanted::Outside;
            }
            Wanted::Part {
                first,
                last: last.map_or(len - 1, |last| last.min(len - 1)),
            }
        }
        _ => Wanted::Whole,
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
            "bytes=0-1,5-9",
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
}
