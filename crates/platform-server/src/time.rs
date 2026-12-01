//! Times as the API carries them: RFC 3339 in UTC with up to nine digits of fractions,
//! as Foxglove's API does; nanoseconds since the Unix epoch inside, as MCAP keeps them.

use chrono::{DateTime, SecondsFormat, Utc};

/// `ns` as RFC 3339, with as many digits of fractions as it needs (none, 3, 6 or 9).
pub(crate) fn rfc3339(ns: u64) -> String {
    DateTime::<Utc>::from_timestamp_nanos(i64::try_from(ns).unwrap_or(i64::MAX))
        .to_rfc3339_opts(SecondsFormat::AutoSi, true)
}

/// The time `text` gives, in nanoseconds since the Unix epoch; `None` when it is not
/// RFC 3339, or is before 1970 or after 2262.
pub(crate) fn parse(text: &str) -> Option<u64> {
    let time = DateTime::parse_from_rfc3339(text.trim()).ok()?;
    u64::try_from(time.timestamp_nanos_opt()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_should_keep_every_nanosecond() {
        let ns = 1_680_805_665_876_543_210;

        assert_eq!(rfc3339(ns), "2023-04-06T18:27:45.876543210Z");
        assert_eq!(parse("2023-04-06T18:27:45.876543210Z"), Some(ns));
    }

    #[test]
    fn a_whole_second_should_be_written_without_fractions() {
        assert_eq!(rfc3339(1_680_772_530_000_000_000), "2023-04-06T09:15:30Z");
    }

    #[test]
    fn a_time_with_an_offset_should_be_read_in_utc() {
        assert_eq!(
            parse("2023-04-06T11:15:30+02:00"),
            parse("2023-04-06T09:15:30Z")
        );
    }

    #[test]
    fn what_is_not_a_time_after_1970_should_not_be_read() {
        for text in ["", "yesterday", "2023-04-06", "1969-12-31T23:59:59Z"] {
            assert_eq!(parse(text), None, "{text}");
        }
    }
}
