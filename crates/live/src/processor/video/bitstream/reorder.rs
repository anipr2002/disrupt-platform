//! Telling a decoder that an H.264 stream reorders no frames, as Foxglove does.
//!
//! An H.264 sequence parameter set may leave out how many frames a decoder must hold
//! before it can show one (`max_num_reorder_frames`, in the VUI's bitstream
//! restriction). Without it a decoder must allow for the most the level permits: WebKit's
//! decoder held back 5 frames of a 1280 × 720 stream from macOS's own encoder, about
//! 170 ms at 30 fps (`docs/learnings.md`). `foxglove.CompressedVideo` carries no B-frames,
//! so a keyframe's SPS without that restriction is rewritten to say no frame is reordered
//! and as many are buffered as the stream refers to; an SPS that says it already is left
//! alone, and anything that cannot be read is left as it came.

use super::Bits;

impl Bits<'_> {
    /// An unsigned Exp-Golomb number, `ue(v)`.
    pub(super) fn ue(&mut self) -> Option<u64> {
        let mut zeros = 0;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        let rest = self.bits(zeros)?;
        Some((1u64 << zeros) - 1 + rest)
    }

    /// A signed Exp-Golomb number, `se(v)`; only skipped here.
    fn se(&mut self) -> Option<()> {
        self.ue().map(|_| ())
    }
}

/// Writes bits, most significant first.
#[derive(Default)]
struct Writer {
    out: Vec<u8>,
    at: usize,
}

impl Writer {
    fn bit(&mut self, bit: u32) {
        if self.at.is_multiple_of(8) {
            self.out.push(0);
        }
        if bit != 0 {
            let last = self.out.len() - 1;
            self.out[last] |= 1 << (7 - self.at % 8);
        }
        self.at += 1;
    }

    fn bits(&mut self, value: u64, n: u32) {
        for i in (0..n).rev() {
            self.bit(u32::from((value >> i) & 1 == 1));
        }
    }

    fn ue(&mut self, value: u64) {
        let coded = value + 1;
        let length = 64 - coded.leading_zeros();
        self.bits(0, length - 1);
        self.bits(coded, length);
    }
}

/// Skips a `scaling_list` of `size` entries.
fn scaling_list(bits: &mut Bits<'_>, size: usize) -> Option<()> {
    let mut last = 8i64;
    let mut next = 8i64;
    for _ in 0..size {
        if next != 0 {
            let coded = bits.ue()?;
            // se(v): 1 → 1, 2 → -1, 3 → 2, …
            let delta = if coded % 2 == 1 {
                i64::try_from(coded.div_ceil(2)).ok()?
            } else {
                -i64::try_from(coded / 2).ok()?
            };
            next = (last + delta + 256) % 256;
        }
        last = if next == 0 { last } else { next };
    }
    Some(())
}

/// Skips `hrd_parameters()`.
fn hrd(bits: &mut Bits<'_>) -> Option<()> {
    let count = bits.ue()? + 1;
    if count > 32 {
        return None;
    }
    bits.skip(8);
    for _ in 0..count {
        bits.ue()?;
        bits.ue()?;
        bits.skip(1);
    }
    bits.skip(20);
    Some(())
}

/// Where the SPS (its RBSP, after the NAL header byte) says whether a bitstream
/// restriction follows: the bit position to write from, whether a VUI was present, and
/// the stream's `max_num_ref_frames`. `None` when the SPS already restricts the
/// bitstream, or cannot be read.
pub(super) fn restriction_at(rbsp: &[u8]) -> Option<(usize, bool, u64)> {
    let mut bits = Bits::new(rbsp);
    let profile = bits.bits(8)?;
    bits.skip(16);
    bits.ue()?;
    if matches!(
        profile,
        100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135
    ) {
        let chroma = bits.ue()?;
        if chroma == 3 {
            bits.skip(1);
        }
        bits.ue()?;
        bits.ue()?;
        bits.skip(1);
        if bits.bit()? == 1 {
            for i in 0..if chroma == 3 { 12 } else { 8 } {
                if bits.bit()? == 1 {
                    scaling_list(&mut bits, if i < 6 { 16 } else { 64 })?;
                }
            }
        }
    }
    bits.ue()?;
    match bits.ue()? {
        0 => {
            bits.ue()?;
        }
        1 => {
            bits.skip(1);
            bits.se()?;
            bits.se()?;
            let cycle = bits.ue()?;
            if cycle > 255 {
                return None;
            }
            for _ in 0..cycle {
                bits.se()?;
            }
        }
        _ => {}
    }
    let references = bits.ue()?;
    bits.skip(1);
    bits.ue()?;
    bits.ue()?;
    if bits.bit()? == 0 {
        bits.skip(1);
    }
    bits.skip(1);
    if bits.bit()? == 1 {
        for _ in 0..4 {
            bits.ue()?;
        }
    }
    let vui_at = bits.at;
    if bits.bit()? == 0 {
        return Some((vui_at, false, references));
    }
    if bits.bit()? == 1 && bits.bits(8)? == 255 {
        bits.skip(32);
    }
    if bits.bit()? == 1 {
        bits.skip(1);
    }
    if bits.bit()? == 1 {
        bits.skip(4);
        if bits.bit()? == 1 {
            bits.skip(24);
        }
    }
    if bits.bit()? == 1 {
        bits.ue()?;
        bits.ue()?;
    }
    if bits.bit()? == 1 {
        bits.skip(65);
    }
    let nal_hrd = bits.bit()? == 1;
    if nal_hrd {
        hrd(&mut bits)?;
    }
    let vcl_hrd = bits.bit()? == 1;
    if vcl_hrd {
        hrd(&mut bits)?;
    }
    if nal_hrd || vcl_hrd {
        bits.skip(1);
    }
    bits.skip(1);
    let restriction_at = bits.at;
    if bits.bit()? == 1 {
        return None;
    }
    // Reading past the end is caught here: the restriction flag must have been there.
    if restriction_at >= rbsp.len() * 8 {
        return None;
    }
    Some((restriction_at, true, references))
}

/// The SPS NAL unit `nal` (header byte first, emulation prevention bytes in) rewritten
/// to say no frame is reordered, or `None` to leave it as it is.
fn rewrite_sps(nal: &[u8]) -> Option<Vec<u8>> {
    let rbsp = super::unescape(nal.get(1..)?);
    let (at, has_vui, references) = restriction_at(&rbsp)?;
    let mut bits = Bits::new(&rbsp);
    let mut out = Writer::default();
    for _ in 0..at {
        out.bit(bits.bit()?);
    }
    if !has_vui {
        // vui_parameters_present_flag, then no aspect ratio, overscan, video signal,
        // chroma location, timing, NAL or VCL HRD, or picture structure.
        out.bit(1);
        out.bits(0, 8);
    }
    // bitstream_restriction_flag and what follows it, with H.264's defaults for the rest.
    out.bit(1);
    out.bit(1); // motion_vectors_over_pic_boundaries_flag
    out.ue(2); // max_bytes_per_pic_denom
    out.ue(1); // max_bits_per_mb_denom
    out.ue(16); // log2_max_mv_length_horizontal
    out.ue(16); // log2_max_mv_length_vertical
    out.ue(0); // max_num_reorder_frames
    out.ue(references.max(1)); // max_dec_frame_buffering
    // rbsp_trailing_bits
    out.bit(1);
    while !out.at.is_multiple_of(8) {
        out.bit(0);
    }
    let mut escaped = Vec::with_capacity(out.out.len() + 8);
    escaped.push(nal[0]);
    let mut zeros = 0;
    for byte in out.out {
        if zeros >= 2 && byte <= 3 {
            escaped.push(3);
            zeros = 0;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        escaped.push(byte);
    }
    Some(escaped)
}

/// `frame`, an H.264 access unit in Annex B, with each SPS that leaves out how many frames
/// are reordered rewritten to say none; `None` when there is nothing to rewrite.
pub(crate) fn no_reordering(frame: &[u8]) -> Option<Vec<u8>> {
    let mut changed = false;
    let mut out = Vec::with_capacity(frame.len() + 16);
    for nal in super::nal_units(frame) {
        out.extend_from_slice(&[0, 0, 0, 1]);
        match (nal[0] & 0x1f == 7).then(|| rewrite_sps(nal)).flatten() {
            Some(sps) => {
                out.extend_from_slice(&sps);
                changed = true;
            }
            None => out.extend_from_slice(nal),
        }
    }
    changed.then_some(out)
}
