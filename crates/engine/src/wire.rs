//! Binary encoding of a [`Frame`] for transport to a renderer.
//!
//! All integers and floats are little endian. Every field sits on a 4-byte boundary, so
//! a receiver can view each series' data as a `Float32Array` directly on the received
//! buffer without copying.
//!
//! ```text
//! offset  size  field
//!      0     4  magic            0x31524644 (the bytes "DFR1")
//!      4     4  request id       echoed from the request, u32
//!      8     8  t0               window start, ns since Unix epoch, i64
//!     16     8  t1               window end (exclusive), i64
//!     24     4  series count     u32
//!     28     4  bucket count     u32
//!     32        series[series count]
//!
//! each series:
//!      0     4  signal id        u32
//!      4     4  reserved         zero
//!      8   8*B  min/max pairs    f32 min, f32 max for each of B buckets; NaN = empty
//! ```
//!
//! The decoder in the desktop app (`src/lib/datalink/frame.ts`) must match this layout.
//! Changing it means changing the magic number.

use crate::Frame;

/// First four bytes of every encoded frame: `"DFR1"` read as a little-endian `u32`.
pub const FRAME_MAGIC: u32 = u32::from_le_bytes(*b"DFR1");

/// Size of the fixed header that precedes the series data.
pub const HEADER_LEN: usize = 32;

/// Size of the per-series header that precedes its min/max pairs.
pub const SERIES_HEADER_LEN: usize = 8;

/// Encodes `frame` as a reply to the request numbered `request_id`.
pub fn encode_frame(request_id: u32, frame: &Frame) -> Vec<u8> {
    let per_series = SERIES_HEADER_LEN + frame.buckets as usize * 8;
    let mut out = Vec::with_capacity(HEADER_LEN + frame.series.len() * per_series);

    out.extend_from_slice(&FRAME_MAGIC.to_le_bytes());
    out.extend_from_slice(&request_id.to_le_bytes());
    out.extend_from_slice(&frame.t0_ns.to_le_bytes());
    out.extend_from_slice(&frame.t1_ns.to_le_bytes());
    out.extend_from_slice(&(frame.series.len() as u32).to_le_bytes());
    out.extend_from_slice(&frame.buckets.to_le_bytes());

    for series in &frame.series {
        out.extend_from_slice(&series.id.0.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        for value in &series.min_max {
            out.extend_from_slice(&value.to_le_bytes());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SeriesBuckets, SignalId};

    fn frame() -> Frame {
        Frame {
            t0_ns: 1_000,
            t1_ns: 2_000,
            buckets: 2,
            series: vec![
                SeriesBuckets {
                    id: SignalId(7),
                    min_max: vec![-1.0, 1.0, f32::NAN, f32::NAN],
                },
                SeriesBuckets {
                    id: SignalId(9),
                    min_max: vec![0.5, 0.5, 2.0, 3.0],
                },
            ],
        }
    }

    fn u32_at(bytes: &[u8], offset: usize) -> u32 {
        u32::from_le_bytes(bytes[offset..offset + 4].try_into().expect("4 bytes"))
    }

    #[test]
    fn encode_frame_should_start_with_the_magic_bytes() {
        let bytes = encode_frame(0, &frame());

        assert_eq!(&bytes[0..4], b"DFR1");
    }

    #[test]
    fn encode_frame_should_echo_the_request_id() {
        let bytes = encode_frame(0xABCD, &frame());

        assert_eq!(u32_at(&bytes, 4), 0xABCD);
    }

    #[test]
    fn encode_frame_should_have_the_documented_total_length() {
        let bytes = encode_frame(0, &frame());

        assert_eq!(bytes.len(), HEADER_LEN + 2 * (SERIES_HEADER_LEN + 2 * 8));
    }

    #[test]
    fn encode_frame_should_place_the_second_series_id_after_the_first_series_data() {
        let bytes = encode_frame(0, &frame());

        assert_eq!(u32_at(&bytes, HEADER_LEN + SERIES_HEADER_LEN + 16), 9);
    }

    #[test]
    fn encode_frame_should_write_values_as_little_endian_f32() {
        let bytes = encode_frame(0, &frame());
        let offset = HEADER_LEN + SERIES_HEADER_LEN;

        let first_min = f32::from_le_bytes(bytes[offset..offset + 4].try_into().expect("4 bytes"));

        assert_eq!(first_min, -1.0);
    }
}
