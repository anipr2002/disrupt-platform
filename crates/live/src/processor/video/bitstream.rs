//! What Video needs to know of a compressed frame without decoding it: whether it is a
//! keyframe, which a decoder can start from, and for a keyframe the WebCodecs codec
//! string (`avc1.42e01f`, `hev1.1.6.L93.B0`, `vp09.00.10.08`, `av01.0.05M.08`) that
//! configures a `VideoDecoder` for it.
//!
//! Frames are as `foxglove.CompressedVideo` carries them: one whole frame per message,
//! H.264 and H.265 in Annex B with their parameter sets on every keyframe, VP9 as one
//! frame (or superframe), AV1 as one temporal unit of OBUs in the low-overhead format.

mod reorder;

pub(crate) use reorder::no_reordering;

/// The video formats `foxglove.CompressedVideo` names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    H264,
    H265,
    Vp9,
    Av1,
}

impl Format {
    /// The format a message names in its `format` field, as Foxglove reads it.
    pub(crate) fn of(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "h264" => Some(Self::H264),
            "h265" | "hevc" => Some(Self::H265),
            "vp9" => Some(Self::Vp9),
            "av1" => Some(Self::Av1),
            _ => None,
        }
    }
}

/// What a frame is: whether a decoder can start from it, and if so how to configure one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Kind {
    pub key: bool,
    /// The WebCodecs codec string, for a keyframe whose parameters could be read.
    pub codec: Option<String>,
}

/// Reads `data` as a frame of `format`.
pub(crate) fn read(format: Format, data: &[u8]) -> Kind {
    match format {
        Format::H264 => h264(data),
        Format::H265 => h265(data),
        Format::Vp9 => vp9(data),
        Format::Av1 => av1(data),
    }
}

/// The NAL units of an Annex B stream, each without its start code.
fn nal_units(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let ends: Vec<usize> = starts
        .iter()
        .skip(1)
        .map(|&next| {
            // The start code before `next` is three bytes, or four with a leading zero.
            let mut end = next - 3;
            while end > 0 && data[end - 1] == 0 {
                end -= 1;
            }
            end
        })
        .chain(std::iter::once(data.len()))
        .collect();
    starts
        .into_iter()
        .zip(ends)
        .filter(|(start, end)| start < end)
        .map(move |(start, end)| &data[start..end])
}

/// A NAL unit's payload without its emulation prevention bytes (`00 00 03`).
fn unescape(nal: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(nal.len());
    let mut zeros = 0;
    for &byte in nal {
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        out.push(byte);
    }
    out
}

fn h264(data: &[u8]) -> Kind {
    let mut key = false;
    let mut codec = None;
    for nal in nal_units(data) {
        match nal[0] & 0x1f {
            // An IDR slice: decoding can start here.
            5 => key = true,
            // The sequence parameter set: profile, constraint flags and level are its
            // first three bytes, which no emulation prevention byte can come between.
            7 if nal.len() >= 4 && codec.is_none() => {
                codec = Some(format!("avc1.{:02x}{:02x}{:02x}", nal[1], nal[2], nal[3]));
            }
            _ => {}
        }
    }
    Kind {
        key,
        codec: codec.filter(|_| key),
    }
}

/// Reads bits from the most significant first.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    fn bit(&mut self) -> Option<u32> {
        let byte = *self.data.get(self.at / 8)?;
        let bit = (byte >> (7 - self.at % 8)) & 1;
        self.at += 1;
        Some(u32::from(bit))
    }

    fn bits(&mut self, n: u32) -> Option<u64> {
        let mut value = 0u64;
        for _ in 0..n {
            value = value << 1 | u64::from(self.bit()?);
        }
        Some(value)
    }

    fn skip(&mut self, n: usize) {
        self.at += n;
    }
}

fn h265(data: &[u8]) -> Kind {
    let mut key = false;
    let mut codec = None;
    for nal in nal_units(data) {
        if nal.len() < 2 {
            continue;
        }
        match (nal[0] >> 1) & 0x3f {
            // BLA, IDR and CRA pictures: decoding can start here.
            16..=21 => key = true,
            33 if codec.is_none() => codec = hevc_codec(&unescape(&nal[2..])),
            _ => {}
        }
    }
    Kind {
        key,
        codec: codec.filter(|_| key),
    }
}

/// `hev1.<space><profile>.<compatibility>.<tier><level>.<constraints>` from a sequence
/// parameter set's `profile_tier_level`, as ISO/IEC 14496-15 writes it. `hev1`, not
/// `hvc1`, because the parameter sets come in the stream.
fn hevc_codec(sps: &[u8]) -> Option<String> {
    let mut bits = Bits::new(sps);
    // sps_video_parameter_set_id, sps_max_sub_layers_minus1, temporal_id_nesting_flag
    bits.skip(8);
    let space = bits.bits(2)?;
    let tier = bits.bit()?;
    let profile = bits.bits(5)?;
    let compatibility = u32::try_from(bits.bits(32)?).ok()?;
    let mut constraints = [0u8; 6];
    for byte in &mut constraints {
        *byte = u8::try_from(bits.bits(8)?).ok()?;
    }
    let level = bits.bits(8)?;
    let space = match space {
        1 => "A",
        2 => "B",
        3 => "C",
        _ => "",
    };
    let tier = if tier == 1 { 'H' } else { 'L' };
    let last = constraints.iter().rposition(|&byte| byte != 0);
    let constraints: Vec<String> = constraints[..last.map_or(0, |at| at + 1)]
        .iter()
        .map(|byte| format!("{byte:X}"))
        .collect();
    let mut codec = format!(
        "hev1.{space}{profile}.{:X}.{tier}{level}",
        compatibility.reverse_bits()
    );
    for byte in constraints {
        codec.push('.');
        codec.push_str(&byte);
    }
    Some(codec)
}

fn vp9(data: &[u8]) -> Kind {
    let not_key = Kind {
        key: false,
        codec: None,
    };
    let mut bits = Bits::new(data);
    // frame_marker
    if bits.bits(2) != Some(2) {
        return not_key;
    }
    let (Some(low), Some(high)) = (bits.bit(), bits.bit()) else {
        return not_key;
    };
    let profile = high << 1 | low;
    if profile == 3 {
        bits.skip(1);
    }
    // show_existing_frame
    if bits.bit() != Some(0) {
        return not_key;
    }
    // frame_type: 0 is a keyframe
    if bits.bit() != Some(0) {
        return not_key;
    }
    // show_frame, error_resilient_mode, then the sync code 0x49 0x83 0x42
    bits.skip(2);
    if bits.bits(24) != Some(0x49_83_42) {
        return not_key;
    }
    let depth = if profile >= 2 {
        match bits.bit() {
            Some(1) => 12,
            _ => 10,
        }
    } else {
        8
    };
    Kind {
        key: true,
        // Level 1.0 says nothing of the stream's size; decoders read that from the frame.
        codec: Some(format!("vp09.{profile:02}.10.{depth:02}")),
    }
}

/// Reads a `leb128` from `data` at `at`, moving past it.
fn leb128(data: &[u8], at: &mut usize) -> Option<usize> {
    let mut value = 0usize;
    for i in 0..8 {
        let byte = *data.get(*at)?;
        *at += 1;
        value |= usize::from(byte & 0x7f) << (i * 7);
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

fn av1(data: &[u8]) -> Kind {
    // A temporal unit with a sequence header is taken for a keyframe, as encoders send
    // one with each.
    let mut at = 0;
    while at < data.len() {
        let header = data[at];
        let kind = (header >> 3) & 0x0f;
        let extension = header & 0x04 != 0;
        let has_size = header & 0x02 != 0;
        at += 1 + usize::from(extension);
        let size = if has_size {
            match leb128(data, &mut at) {
                Some(size) => size,
                None => break,
            }
        } else {
            data.len().saturating_sub(at)
        };
        let Some(payload) = data.get(at..at.saturating_add(size)) else {
            break;
        };
        if kind == 1 {
            return Kind {
                key: true,
                codec: Some(av1_codec(payload)),
            };
        }
        at += size;
    }
    Kind {
        key: false,
        codec: None,
    }
}

/// `av01.<profile>.<level><tier>.<depth>` from a sequence header; the level and tier of
/// its first operating point when it carries no timing information, else level 3.1 Main.
fn av1_codec(header: &[u8]) -> String {
    let mut bits = Bits::new(header);
    let profile = bits.bits(3).unwrap_or(0);
    let _still = bits.bit();
    let reduced = bits.bit().unwrap_or(0);
    let (level, tier) = if reduced == 1 {
        (bits.bits(5).unwrap_or(5), 0)
    } else if bits.bit() == Some(0) {
        // No timing information, so no decoder model either.
        let _initial_display_delay = bits.bit();
        let _operating_points = bits.bits(5);
        let _idc = bits.bits(12);
        let level = bits.bits(5).unwrap_or(5);
        let tier = if level > 7 {
            bits.bit().unwrap_or(0)
        } else {
            0
        };
        (level, tier)
    } else {
        (5, 0)
    };
    let depth = if profile == 2 { 10 } else { 8 };
    format!(
        "av01.{profile}.{level:02}{}.{depth:02}",
        if tier == 1 { 'H' } else { 'M' }
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A file of `fixtures/video/`, made by real encoders (`make.sh` there).
    pub(crate) fn fixture(name: &str) -> Vec<u8> {
        let path = format!("{}/fixtures/video/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    /// An Annex B stream cut into access units, each starting at its access unit
    /// delimiter (H.264's NAL type 9, H.265's 35), start code included.
    pub(crate) fn access_units(stream: &[u8], h265: bool) -> Vec<Vec<u8>> {
        let mut starts = Vec::new();
        let mut i = 0;
        while i + 4 <= stream.len() {
            if stream[i..i + 3] == [0, 0, 1] {
                let header = stream[i + 3];
                let aud = if h265 {
                    (header >> 1) & 0x3f == 35
                } else {
                    header & 0x1f == 9
                };
                if aud {
                    // A four-byte start code belongs to this unit.
                    starts.push(if i > 0 && stream[i - 1] == 0 {
                        i - 1
                    } else {
                        i
                    });
                }
                i += 3;
            } else {
                i += 1;
            }
        }
        starts
            .iter()
            .zip(starts.iter().skip(1).copied().chain([stream.len()]))
            .map(|(&from, to)| stream[from..to].to_vec())
            .collect()
    }

    /// The frames of an IVF file.
    pub(crate) fn ivf_frames(file: &[u8]) -> Vec<Vec<u8>> {
        let mut at = usize::from(u16::from_le_bytes([file[6], file[7]]));
        let mut frames = Vec::new();
        while at + 12 <= file.len() {
            let size = u32::from_le_bytes(file[at..at + 4].try_into().expect("four bytes"));
            let size = usize::try_from(size).expect("fits");
            frames.push(file[at + 12..at + 12 + size].to_vec());
            at += 12 + size;
        }
        frames
    }

    /// Which frames read as keyframes, and the codec string of each.
    fn kinds(format: Format, frames: &[Vec<u8>]) -> Vec<(usize, Option<String>)> {
        frames
            .iter()
            .enumerate()
            .map(|(i, frame)| (i, read(format, frame)))
            .filter(|(_, kind)| kind.key)
            .map(|(i, kind)| (i, kind.codec))
            .collect()
    }

    fn keyframes_with(codec: &str) -> Vec<(usize, Option<String>)> {
        vec![(0, Some(codec.to_string())), (5, Some(codec.to_string()))]
    }

    #[test]
    fn format_should_be_read_from_foxgloves_names_in_any_case() {
        assert_eq!(Format::of("h264"), Some(Format::H264));
        assert_eq!(Format::of(" H265 "), Some(Format::H265));
        assert_eq!(Format::of("hevc"), Some(Format::H265));
        assert_eq!(Format::of("VP9"), Some(Format::Vp9));
        assert_eq!(Format::of("av1"), Some(Format::Av1));
        assert_eq!(Format::of("mjpeg"), None);
    }

    #[test]
    fn h264_from_x264_should_find_each_idr_and_its_profile_and_level() {
        let frames = access_units(&fixture("h264-x264.h264"), false);

        assert_eq!(frames.len(), 10);
        // Constrained Baseline (66, constraint sets 0 and 1) at level 1.3, as ffprobe says.
        assert_eq!(kinds(Format::H264, &frames), keyframes_with("avc1.42c00d"));
    }

    #[test]
    fn h264_from_videotoolbox_should_find_each_idr_and_its_profile_and_level() {
        let main = access_units(&fixture("h264-videotoolbox.h264"), false);
        let high = access_units(&fixture("h264-videotoolbox-vui.h264"), false);

        assert_eq!(kinds(Format::H264, &main), keyframes_with("avc1.4d000d"));
        assert_eq!(kinds(Format::H264, &high), keyframes_with("avc1.64000d"));
    }

    #[test]
    fn h265_from_x265_should_find_each_irap_and_its_codec_string() {
        let frames = access_units(&fixture("h265-x265.hevc"), true);

        assert_eq!(frames.len(), 10);
        // Main (1, compatible with 1 and 2), Main tier, level 2 (60), progressive and
        // frame only (0x90), as the SPS's profile_tier_level says.
        assert_eq!(
            kinds(Format::H265, &frames),
            keyframes_with("hev1.1.6.L60.90")
        );
    }

    #[test]
    fn vp9_from_libvpx_should_find_each_keyframe_and_its_profile_and_depth() {
        let frames = ivf_frames(&fixture("vp9.ivf"));

        assert_eq!(frames.len(), 10);
        assert_eq!(kinds(Format::Vp9, &frames), keyframes_with("vp09.00.10.08"));
    }

    #[test]
    fn av1_from_svt_should_find_each_sequence_header_and_its_level() {
        let frames = ivf_frames(&fixture("av1.ivf"));

        assert_eq!(frames.len(), 10);
        // Main profile, seq_level_idx 0, Main tier, 8 bits, as the sequence header says.
        assert_eq!(kinds(Format::Av1, &frames), keyframes_with("av01.0.00M.08"));
    }

    #[test]
    fn frame_that_is_not_the_format_named_should_not_be_a_keyframe() {
        let vp9 = ivf_frames(&fixture("vp9.ivf"));

        assert!(!read(Format::H264, &vp9[0]).key);
        assert!(!read(Format::Av1, &[]).key);
        assert!(!read(Format::Vp9, &[]).key);
    }

    /// The SPS of an access unit, header byte first, emulation prevention bytes in.
    pub(crate) fn sps(unit: &[u8]) -> Vec<u8> {
        nal_units(unit)
            .find(|nal| nal[0] & 0x1f == 7)
            .expect("an SPS")
            .to_vec()
    }

    /// What the bitstream restriction of an SPS that has one says: max_num_reorder_frames
    /// and max_dec_frame_buffering. Read by skipping the fields `restriction_at` read
    /// before it, from where it says the flag is in the SPS before the rewrite.
    fn restriction(rewritten_rbsp: &[u8], flag_at: usize) -> (u64, u64) {
        let mut bits = Bits::new(rewritten_rbsp);
        bits.skip(flag_at);
        assert_eq!(bits.bit(), Some(1), "bitstream_restriction_flag");
        bits.skip(1);
        for _ in 0..4 {
            bits.ue().expect("a number");
        }
        (bits.ue().expect("reorder"), bits.ue().expect("buffering"))
    }

    #[test]
    fn sps_from_videotoolbox_without_a_vui_should_be_given_one_saying_nothing_is_reordered() {
        let units = access_units(&fixture("h264-videotoolbox.h264"), false);
        let before = unescape(&sps(&units[0])[1..]);
        let (vui_at, had_vui, references) = reorder::restriction_at(&before).expect("read");

        let rewritten = no_reordering(&units[0]).expect("rewritten");
        let after = unescape(&sps(&rewritten)[1..]);

        assert!(!had_vui);
        // ffmpeg's trace_headers: max_num_ref_frames 1, vui_parameters_present_flag at bit
        // 63 of the NAL unit, so 55 of its payload.
        assert_eq!((vui_at, references), (55, 1));
        let same = |rbsp: &[u8]| {
            let mut bits = Bits::new(rbsp);
            bits.bits(u32::try_from(vui_at).expect("fits"))
        };
        assert_eq!(same(&after), same(&before));
        // A VUI saying nothing but the restriction: the flag, eight absent parts, then it.
        let mut bits = Bits::new(&after);
        bits.skip(vui_at);
        assert_eq!(bits.bits(9), Some(0b1_0000_0000));
        assert_eq!(restriction(&after, vui_at + 9), (0, 1));
        assert_eq!(reorder::restriction_at(&after), None);
    }

    #[test]
    fn sps_from_videotoolbox_with_a_vui_should_have_the_restriction_added_after_it() {
        let units = access_units(&fixture("h264-videotoolbox-vui.h264"), false);
        let before = unescape(&sps(&units[0])[1..]);
        let (flag_at, had_vui, references) = reorder::restriction_at(&before).expect("read");

        let rewritten = no_reordering(&units[0]).expect("rewritten");
        let after = unescape(&sps(&rewritten)[1..]);

        assert!(had_vui);
        // ffmpeg's trace_headers: bitstream_restriction_flag at bit 108 of the NAL unit.
        assert_eq!((flag_at, references), (100, 1));
        let mut was = Bits::new(&before);
        let mut is = Bits::new(&after);
        let n = u32::try_from(flag_at).expect("fits");
        assert_eq!(is.bits(n), was.bits(n));
        assert_eq!(restriction(&after, flag_at), (0, 1));
    }

    #[test]
    fn rewrite_should_change_only_the_sps_of_the_access_unit() {
        let units = access_units(&fixture("h264-videotoolbox.h264"), false);

        let rewritten = no_reordering(&units[0]).expect("rewritten");

        let others = |unit: &[u8]| -> Vec<Vec<u8>> {
            nal_units(unit)
                .filter(|nal| nal[0] & 0x1f != 7)
                .map(<[u8]>::to_vec)
                .collect()
        };
        assert_eq!(others(&rewritten), others(&units[0]));
        assert_eq!(
            read(Format::H264, &rewritten),
            read(Format::H264, &units[0])
        );
    }

    #[test]
    fn sps_that_already_says_how_many_frames_are_reordered_should_be_left_alone() {
        let units = access_units(&fixture("h264-x264.h264"), false);

        assert_eq!(no_reordering(&units[0]), None);
    }

    #[test]
    fn frame_without_an_sps_should_be_left_alone() {
        let units = access_units(&fixture("h264-videotoolbox.h264"), false);

        assert_eq!(no_reordering(&units[1]), None);
    }

    #[test]
    fn rewritten_sps_should_not_be_rewritten_again() {
        let units = access_units(&fixture("h264-videotoolbox-vui.h264"), false);

        let once = no_reordering(&units[0]).expect("rewritten");

        assert_eq!(no_reordering(&once), None);
    }
}
