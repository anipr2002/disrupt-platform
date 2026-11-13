//! Binary encoding of a [`Frame`] for transport to a renderer.
//!
//! All integers and floats are little endian. Every field sits on a 4-byte boundary, so
//! a receiver can view each series' data as a `Float32Array` directly on the received
//! buffer without copying.
//!
//! ```text
//! offset  size  field
//!      0     4  magic            0x33524644 (the bytes "DFR3")
//!      4     4  request id       echoed from the request, u32
//!      8     8  t0               window start, ns since Unix epoch, i64
//!     16     8  t1               window end (exclusive), i64
//!     24     8  oldest           oldest sample still stored for these signals, i64
//!     32     8  newest           newest sample stored for these signals, i64
//!     40     4  series count     u32
//!     44     4  bucket count     buckets the window was divided into, u32
//!     48        series[series count]
//!
//! each series:
//!      0     4  signal id        u32
//!      4     4  form             0 = buckets, 1 = points, u32
//!      8     4  pair count       N, u32
//!     12   8*N  pairs            two f32 each
//! ```
//!
//! When none of the signals holds a sample, `oldest` is `i64::MAX` and `newest` is
//! `i64::MIN`: an oldest time after the newest means "nothing stored".
//!
//! In the bucket form there is one pair per bucket: its min and max, `NaN` twice for an
//! empty bucket, or `+inf, -inf` where the signal was interrupted. In the point form
//! each pair is one sample: its position in the window (0 to 1) and its value. Both are
//! described on [`SeriesData`].
//!
//! The decoder in the desktop app (`src/lib/datalink/frame.ts`) must match this layout.
//! Changing it means changing the magic number.

use crate::{Frame, SeriesData};

/// First four bytes of every encoded frame: `"DFR3"` read as a little-endian `u32`.
pub const FRAME_MAGIC: u32 = u32::from_le_bytes(*b"DFR3");

/// Size of the fixed header that precedes the series data.
pub const HEADER_LEN: usize = 48;

/// Size of the per-series header that precedes its pairs.
pub const SERIES_HEADER_LEN: usize = 12;

/// The `form` field of a series holding min/max pairs.
pub const FORM_BUCKETS: u32 = 0;

/// The `form` field of a series holding individual samples.
pub const FORM_POINTS: u32 = 1;

/// The `form` field and the pairs for one series.
fn payload(data: &SeriesData) -> (u32, &[f32]) {
    match data {
        SeriesData::Buckets(pairs) => (FORM_BUCKETS, pairs),
        SeriesData::Points(pairs) => (FORM_POINTS, pairs),
    }
}

/// Encodes `frame` as a reply to the request numbered `request_id`.
pub fn encode_frame(request_id: u32, frame: &Frame) -> Vec<u8> {
    let len: usize = frame
        .series
        .iter()
        .map(|series| SERIES_HEADER_LEN + payload(&series.data).1.len() * 4)
        .sum();
    let mut out = Vec::with_capacity(HEADER_LEN + len);

    out.extend_from_slice(&FRAME_MAGIC.to_le_bytes());
    out.extend_from_slice(&request_id.to_le_bytes());
    out.extend_from_slice(&frame.t0_ns.to_le_bytes());
    out.extend_from_slice(&frame.t1_ns.to_le_bytes());
    let (oldest_ns, newest_ns) = frame
        .extent
        .map_or((i64::MAX, i64::MIN), |e| (e.oldest_ns, e.newest_ns));
    out.extend_from_slice(&oldest_ns.to_le_bytes());
    out.extend_from_slice(&newest_ns.to_le_bytes());
    out.extend_from_slice(&(frame.series.len() as u32).to_le_bytes());
    out.extend_from_slice(&frame.buckets.to_le_bytes());

    for series in &frame.series {
        let (form, pairs) = payload(&series.data);
        out.extend_from_slice(&series.id.0.to_le_bytes());
        out.extend_from_slice(&form.to_le_bytes());
        out.extend_from_slice(&((pairs.len() / 2) as u32).to_le_bytes());
        for value in pairs {
            out.extend_from_slice(&value.to_le_bytes());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Series, SignalId, TimeExtent};

    fn frame() -> Frame {
        Frame {
            t0_ns: 1_000,
            t1_ns: 2_000,
            extent: None,
            buckets: 2,
            series: vec![
                Series {
                    id: SignalId(7),
                    data: SeriesData::Buckets(vec![-1.0, 1.0, f32::NAN, f32::NAN]),
                },
                Series {
                    id: SignalId(9),
                    data: SeriesData::Points(vec![0.25, 0.5]),
                },
            ],
        }
    }

    /// A frame with one of everything: a time too large for a JavaScript number, an
    /// empty bucket, an interruption, points outside the window, a `NaN` value and a
    /// series with no data. The desktop app's decoder is tested against the same bytes.
    fn fixture_frame() -> Frame {
        Frame {
            t0_ns: 1_763_000_000_123_456_789,
            t1_ns: 1_763_000_001_123_456_789,
            extent: Some(TimeExtent {
                oldest_ns: 1_762_999_400_000_000_000,
                newest_ns: 1_763_000_001_123_456_788,
            }),
            buckets: 4,
            series: vec![
                Series {
                    id: SignalId(3),
                    data: SeriesData::Buckets(vec![
                        -1.5,
                        2.5,
                        f32::NAN,
                        f32::NAN,
                        crate::GAP[0],
                        crate::GAP[1],
                        0.25,
                        0.25,
                    ]),
                },
                Series {
                    id: SignalId(9),
                    data: SeriesData::Points(vec![-0.5, 1.0, 0.25, f32::NAN, 1.5, -2.0]),
                },
                Series {
                    id: SignalId(11),
                    data: SeriesData::Points(Vec::new()),
                },
            ],
        }
    }

    /// The two sides of the wire format live in different languages, so neither
    /// compiler can check that they agree. This file is what they are both held to:
    /// this test proves the encoder still produces it, and `frame.test.ts` in the
    /// desktop app proves the decoder still reads it.
    ///
    /// After a deliberate format change, regenerate it with
    /// `UPDATE_FIXTURES=1 cargo test -p disrupt-engine fixture`, and update the decoder
    /// and its expectations in the same change.
    #[test]
    fn encode_frame_should_match_the_fixture_shared_with_the_decoder() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/frame.bin");
        let bytes = encode_frame(7, &fixture_frame());
        if std::env::var_os("UPDATE_FIXTURES").is_some() {
            std::fs::write(path, &bytes).expect("the fixture can be written");
        }

        let stored = std::fs::read(path).expect("the fixture exists");

        assert_eq!(bytes, stored);
    }

    fn u32_at(bytes: &[u8], offset: usize) -> u32 {
        u32::from_le_bytes(bytes[offset..offset + 4].try_into().expect("4 bytes"))
    }

    #[test]
    fn encode_frame_should_start_with_the_magic_bytes() {
        let bytes = encode_frame(0, &frame());

        assert_eq!(&bytes[0..4], b"DFR3");
    }

    fn i64_at(bytes: &[u8], offset: usize) -> i64 {
        i64::from_le_bytes(bytes[offset..offset + 8].try_into().expect("8 bytes"))
    }

    #[test]
    fn encode_frame_should_write_the_window_after_the_request_id() {
        let bytes = encode_frame(0, &frame());

        assert_eq!((i64_at(&bytes, 8), i64_at(&bytes, 16)), (1_000, 2_000));
    }

    #[test]
    fn encode_frame_should_write_the_extent_of_the_stored_data_after_the_window() {
        let with_extent = Frame {
            extent: Some(TimeExtent {
                oldest_ns: 250,
                newest_ns: 1_999,
            }),
            ..frame()
        };

        let bytes = encode_frame(0, &with_extent);

        assert_eq!((i64_at(&bytes, 24), i64_at(&bytes, 32)), (250, 1_999));
    }

    #[test]
    fn encode_frame_should_write_an_oldest_time_after_the_newest_when_nothing_is_stored() {
        let bytes = encode_frame(0, &frame());

        assert_eq!(
            (i64_at(&bytes, 24), i64_at(&bytes, 32)),
            (i64::MAX, i64::MIN)
        );
    }

    #[test]
    fn encode_frame_should_write_the_series_and_bucket_counts_last_in_the_header() {
        let bytes = encode_frame(0, &frame());

        assert_eq!((u32_at(&bytes, 40), u32_at(&bytes, 44)), (2, 2));
    }

    #[test]
    fn encode_frame_should_echo_the_request_id() {
        let bytes = encode_frame(0xABCD, &frame());

        assert_eq!(u32_at(&bytes, 4), 0xABCD);
    }

    #[test]
    fn encode_frame_should_have_the_documented_total_length() {
        let bytes = encode_frame(0, &frame());

        assert_eq!(
            bytes.len(),
            HEADER_LEN + 2 * SERIES_HEADER_LEN + (2 + 1) * 8
        );
    }

    #[test]
    fn encode_frame_should_place_the_second_series_id_after_the_first_series_data() {
        let bytes = encode_frame(0, &frame());

        assert_eq!(u32_at(&bytes, HEADER_LEN + SERIES_HEADER_LEN + 16), 9);
    }

    #[test]
    fn encode_frame_should_say_which_form_each_series_is_in() {
        let bytes = encode_frame(0, &frame());
        let second = HEADER_LEN + SERIES_HEADER_LEN + 16;

        assert_eq!(
            (u32_at(&bytes, HEADER_LEN + 4), u32_at(&bytes, second + 4)),
            (FORM_BUCKETS, FORM_POINTS)
        );
    }

    #[test]
    fn encode_frame_should_count_pairs_not_values() {
        let bytes = encode_frame(0, &frame());
        let second = HEADER_LEN + SERIES_HEADER_LEN + 16;

        assert_eq!(
            (u32_at(&bytes, HEADER_LEN + 8), u32_at(&bytes, second + 8)),
            (2, 1)
        );
    }

    #[test]
    fn encode_frame_should_write_values_as_little_endian_f32() {
        let bytes = encode_frame(0, &frame());
        let offset = HEADER_LEN + SERIES_HEADER_LEN;

        let first_min = f32::from_le_bytes(bytes[offset..offset + 4].try_into().expect("4 bytes"));

        assert_eq!(first_min, -1.0);
    }
}
