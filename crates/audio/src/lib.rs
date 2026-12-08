//! Compressed audio to 16-bit samples, for the Audio panel: every format
//! `foxglove.CompressedAudio` names, as Foxglove's schema frames them.
//!
//! - `opus`: one raw Opus packet a message (RFC 6716, no Ogg), decoded at 48 kHz, mono
//!   or stereo as the packet says.
//! - `mp4a.40.2`: one AAC-LC ADTS frame a message, header included, at the rate and
//!   channels its header gives (and HE-AAC's, which the same decoder reads).
//! - `g726-16`, `-24`, `-32`, `-40`: raw G.726 codewords packed from each octet's least
//!   significant bit (RFC 3551, section 4.5.4), mono at 8 kHz; `aal2-g726-*` the same
//!   packed from the most significant bit, as AAL2 packs them. A message holds whole
//!   groups of codewords: a multiple of 1, 3, 1 or 5 octets.
//!
//! A topic is one stream: make a [`Stream`] for it and hand it each message's bytes in
//! order, since every decoder here carries state from one message to the next. Make a
//! new one after a seek.
//!
//! The decoders are pure Rust under licences that leave the project's own open
//! (`opus-rs`, BSD-3-Clause; `aac-decoder`, MIT; G.726 our own, from the standard).
//! Each is checked against what ffmpeg's decoders make of the same bytes
//! (`fixtures/make.sh`). No I/O, no async.

mod g726;

use aac_decoder::Decoder as AacDecoder;
use aac_decoder::adts::Frame;
use opus_rs::OpusDecoder;

pub use g726::G726;

/// The rate Opus is decoded at: its own full rate, which every packet can give.
pub const OPUS_RATE: u32 = 48_000;
/// G.726's one rate.
pub const G726_RATE: u32 = 8_000;
/// The most samples a channel of one Opus packet can hold: 120 ms at 48 kHz.
const OPUS_MOST_FRAMES: usize = 5_760;

/// A format `foxglove.CompressedAudio` names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// Raw Opus packets.
    Opus,
    /// AAC-LC in ADTS frames.
    Aac,
    /// G.726, packed as AAL2 packs it when `aal2`.
    G726 {
        /// Bits per codeword: 2 to 5, for 16 to 40 kbit/s.
        bits: u8,
        /// Packed from each octet's most significant bit.
        aal2: bool,
    },
}

impl Format {
    /// The format of Foxglove's name for it, or none for a name it does not give.
    pub fn parse(name: &str) -> Option<Format> {
        match name {
            "opus" => Some(Format::Opus),
            "mp4a.40.2" => Some(Format::Aac),
            _ => {
                let (aal2, rest) = match name.strip_prefix("aal2-") {
                    Some(rest) => (true, rest),
                    None => (false, name),
                };
                let bits = match rest {
                    "g726-16" => 2,
                    "g726-24" => 3,
                    "g726-32" => 4,
                    "g726-40" => 5,
                    _ => return None,
                };
                Some(Format::G726 { bits, aal2 })
            }
        }
    }
}

/// Why a message's audio could not be read.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    /// The message held no bytes.
    #[error("the message holds no audio")]
    Empty,
    /// An Opus packet the decoder refused.
    #[error("the Opus packet cannot be read: {0}")]
    Opus(String),
    /// An ADTS frame the decoder refused.
    #[error("the AAC frame cannot be read: {0}")]
    Aac(String),
    /// G.726 bytes that do not hold whole groups of codewords.
    #[error("{len} bytes are not whole groups of {group} for G.726 at {bits} bits a codeword")]
    G726Length {
        /// The message's length in bytes.
        len: usize,
        /// The octets that hold a whole number of codewords.
        group: usize,
        /// Bits per codeword.
        bits: u8,
    },
}

/// One message's audio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decoded {
    /// Frames a second.
    pub sample_rate: u32,
    /// Samples a frame.
    pub channels: u32,
    /// Interleaved.
    pub samples: Vec<i16>,
}

enum State {
    /// Made on the first packet, and again when a packet changes between mono and
    /// stereo.
    Opus(Option<(usize, Box<OpusDecoder>)>),
    /// Made on the first frame, and again when a frame's rate or channels change.
    Aac(Option<((u32, u8), Box<AacDecoder>)>),
    G726(G726, bool),
}

/// One stream of compressed audio, decoded message by message.
pub struct Stream {
    state: State,
}

impl std::fmt::Debug for Stream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Stream")
    }
}

impl Stream {
    /// A stream of `format` with nothing decoded yet; none for G.726 at other than 2
    /// to 5 bits, which [`Format::parse`] never gives.
    pub fn new(format: Format) -> Option<Stream> {
        let state = match format {
            Format::Opus => State::Opus(None),
            Format::Aac => State::Aac(None),
            Format::G726 { bits, aal2 } => State::G726(G726::new(bits)?, aal2),
        };
        Some(Stream { state })
    }

    /// The audio of one message's bytes.
    pub fn decode(&mut self, data: &[u8]) -> Result<Decoded, Error> {
        if data.is_empty() {
            return Err(Error::Empty);
        }
        match &mut self.state {
            State::Opus(decoder) => decode_opus(decoder, data),
            State::Aac(decoder) => decode_aac(decoder, data),
            State::G726(decoder, aal2) => {
                let bits = decoder.bits();
                // The octets that hold a whole number of codewords: 4, 8, 2 or 8 of them.
                let group = match bits {
                    3 | 5 => usize::from(bits),
                    _ => 1,
                };
                if !data.len().is_multiple_of(group) {
                    return Err(Error::G726Length {
                        len: data.len(),
                        group,
                        bits,
                    });
                }
                let samples = g726::codewords(data, bits, *aal2)
                    .into_iter()
                    .map(|code| decoder.decode(code))
                    .collect();
                Ok(Decoded {
                    sample_rate: G726_RATE,
                    channels: 1,
                    samples,
                })
            }
        }
    }
}

/// A sample at full scale 1.0 to 16 bits.
fn to_i16(sample: f32) -> i16 {
    // Saturating: a NaN becomes 0.
    (sample * 32768.0).round().clamp(-32768.0, 32767.0) as i16
}

fn decode_aac(
    decoder: &mut Option<((u32, u8), Box<AacDecoder>)>,
    data: &[u8],
) -> Result<Decoded, Error> {
    let frame = Frame::parse(data).map_err(|e| Error::Aac(e.to_string()))?;
    let header = frame.header();
    let shape = (header.sample_rate(), header.channel_configuration());
    if decoder.as_ref().is_none_or(|(had, _)| *had != shape) {
        *decoder = Some((shape, Box::new(AacDecoder::from_adts(header))));
    }
    let Some((_, aac)) = decoder.as_mut() else {
        return Err(Error::Aac("no decoder".into()));
    };
    let samples = aac
        .decode_adts(&frame)
        .map_err(|e| Error::Aac(e.to_string()))?;
    Ok(Decoded {
        sample_rate: samples.sample_rate(),
        channels: u32::try_from(samples.channels()).unwrap_or(u32::MAX),
        samples: samples.interleaved().iter().copied().map(to_i16).collect(),
    })
}

fn decode_opus(
    decoder: &mut Option<(usize, Box<OpusDecoder>)>,
    packet: &[u8],
) -> Result<Decoded, Error> {
    // The TOC byte's stereo flag (RFC 6716, section 3.1).
    let channels = if packet[0] & 0x04 != 0 { 2 } else { 1 };
    if decoder.as_ref().is_none_or(|(had, _)| *had != channels) {
        let made =
            OpusDecoder::new(OPUS_RATE as i32, channels).map_err(|e| Error::Opus(e.to_string()))?;
        *decoder = Some((channels, Box::new(made)));
    }
    let Some((_, opus)) = decoder.as_mut() else {
        return Err(Error::Opus("no decoder".into()));
    };
    let mut pcm = vec![0f32; OPUS_MOST_FRAMES * channels];
    let frames = opus
        .decode(packet, OPUS_MOST_FRAMES, &mut pcm)
        .map_err(|e| Error::Opus(e.to_string()))?;
    pcm.truncate(frames * channels);
    Ok(Decoded {
        sample_rate: OPUS_RATE,
        channels: channels as u32,
        samples: pcm.into_iter().map(to_i16).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(format: Format) -> Stream {
        Stream::new(format).expect("a stream")
    }

    fn fixture(name: &str) -> Vec<u8> {
        let path = format!("{}/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    fn samples(bytes: &[u8]) -> Vec<i16> {
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b))
            .collect()
    }

    /// The ratio of the signal to the difference between two decodes, in decibels.
    fn snr(reference: &[i16], ours: &[i16]) -> f64 {
        let n = reference.len().min(ours.len());
        let (mut signal, mut noise) = (0f64, 0f64);
        for i in 0..n {
            let r = f64::from(reference[i]);
            signal += r * r;
            let d = r - f64::from(ours[i]);
            noise += d * d;
        }
        10.0 * (signal / noise.max(1.0)).log10()
    }

    /// Each Opus packet of a fixture, as `ogg_packets.py` wrote them.
    fn packets(bytes: &[u8]) -> Vec<&[u8]> {
        let mut out = Vec::new();
        let mut at = 0;
        while at + 4 <= bytes.len() {
            let len = u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
                as usize;
            out.push(&bytes[at + 4..at + 4 + len]);
            at += 4 + len;
        }
        out
    }

    #[test]
    fn format_should_read_every_name_foxglove_gives() {
        assert_eq!(Format::parse("opus"), Some(Format::Opus));
        assert_eq!(Format::parse("mp4a.40.2"), Some(Format::Aac));
        assert_eq!(
            Format::parse("g726-16"),
            Some(Format::G726 {
                bits: 2,
                aal2: false
            })
        );
        assert_eq!(
            Format::parse("aal2-g726-40"),
            Some(Format::G726 {
                bits: 5,
                aal2: true
            })
        );
        assert_eq!(Format::parse("g726-48"), None);
        assert_eq!(Format::parse("mp3"), None);
        assert_eq!(Format::parse("aal2-opus"), None);
    }

    fn opus_should_match_libopus(name: &str, channels: u32) {
        let mut opus = stream(Format::Opus);
        let mut ours = Vec::new();
        for packet in packets(&fixture(&format!("opus-{name}.packets"))) {
            let decoded = opus.decode(packet).expect("decodes");
            assert_eq!(decoded.sample_rate, 48_000);
            assert_eq!(decoded.channels, channels);
            ours.extend(decoded.samples);
        }
        // ffmpeg drops the pre-skip its Ogg header gives; raw packets carry none.
        let skip: usize = String::from_utf8(fixture(&format!("opus-{name}.preskip")))
            .expect("text")
            .trim()
            .parse()
            .expect("a number");
        let reference = samples(&fixture(&format!("opus-{name}.pcm")));
        let ours = &ours[skip * channels as usize..];
        assert!(
            ours.len() >= reference.len() - 960 * channels as usize,
            "{} samples against {}",
            ours.len(),
            reference.len()
        );
        let quality = snr(&reference, ours);
        assert!(quality > 90.0, "{quality:.1} dB from libopus");
    }

    #[test]
    fn opus_should_decode_mono_packets_as_libopus_does() {
        opus_should_match_libopus("mono", 1);
    }

    #[test]
    fn opus_should_decode_stereo_packets_as_libopus_does() {
        opus_should_match_libopus("stereo", 2);
    }

    /// Each ADTS frame of a fixture, by the length its header gives.
    fn adts_frames(bytes: &[u8]) -> Vec<&[u8]> {
        let mut out = Vec::new();
        let mut at = 0;
        while at + 7 <= bytes.len() {
            let len = (usize::from(bytes[at + 3] & 0x03) << 11)
                | (usize::from(bytes[at + 4]) << 3)
                | usize::from(bytes[at + 5] >> 5);
            out.push(&bytes[at..at + len]);
            at += len;
        }
        out
    }

    fn aac_should_match_ffmpeg(name: &str, channels: u32) {
        let mut aac = stream(Format::Aac);
        let mut ours = Vec::new();
        for frame in adts_frames(&fixture(&format!("aac-{name}.adts"))) {
            let decoded = aac.decode(frame).expect("decodes");
            assert_eq!(decoded.sample_rate, 48_000);
            assert_eq!(decoded.channels, channels);
            ours.extend(decoded.samples);
        }
        let reference = samples(&fixture(&format!("aac-{name}.pcm")));
        assert_eq!(ours.len(), reference.len());
        let quality = snr(&reference, &ours);
        assert!(quality > 60.0, "{quality:.1} dB from ffmpeg");
    }

    #[test]
    fn aac_should_decode_mono_adts_frames_as_ffmpeg_does() {
        aac_should_match_ffmpeg("mono", 1);
    }

    #[test]
    fn aac_should_decode_stereo_adts_frames_as_ffmpeg_does() {
        aac_should_match_ffmpeg("stereo", 2);
    }

    /// What `decoder` makes of the G.726 fixture `name`, in messages of 20 groups of
    /// codewords, to carry the state across them; and what ffmpeg made of it.
    fn g726_fixture(name: &str, decoder: G726) -> (Vec<i16>, Vec<i16>) {
        let Some(Format::G726 { bits, aal2 }) = Format::parse(name) else {
            panic!("{name} is not G.726")
        };
        assert_eq!(decoder.bits(), bits);
        let group = if bits == 3 || bits == 5 {
            usize::from(bits)
        } else {
            1
        };
        let mut g726 = Stream {
            state: State::G726(decoder, aal2),
        };
        let mut ours = Vec::new();
        for message in fixture(&format!("{name}.raw")).chunks(group * 20) {
            let decoded = g726.decode(message).expect("decodes");
            assert_eq!((decoded.sample_rate, decoded.channels), (8_000, 1));
            ours.extend(decoded.samples);
        }
        (ours, samples(&fixture(&format!("{name}.pcm"))))
    }

    const G726_NAMES: [&str; 8] = [
        "g726-16",
        "g726-24",
        "g726-32",
        "g726-40",
        "aal2-g726-16",
        "aal2-g726-24",
        "aal2-g726-32",
        "aal2-g726-40",
    ];

    #[test]
    fn g726_should_decode_every_rate_and_packing_as_ffmpeg_does_but_for_its_departures() {
        for name in G726_NAMES {
            let bits = match Format::parse(name) {
                Some(Format::G726 { bits, .. }) => bits,
                _ => panic!("{name}"),
            };
            let decoder = G726::like_ffmpeg(bits).expect("a decoder");
            let (ours, reference) = g726_fixture(name, decoder);
            assert_eq!(ours.len(), reference.len(), "{name}");
            assert!(ours == reference, "{name} differs from ffmpeg's");
        }
    }

    #[test]
    fn g726_by_the_standard_should_stay_near_ffmpeg_at_32_kbits() {
        // ffmpeg's step size rounds differently, which shows least at 32 kbit/s.
        for name in ["g726-32", "aal2-g726-32"] {
            let (ours, reference) = g726_fixture(name, G726::new(4).expect("a decoder"));
            let quality = snr(&reference, &ours);
            assert!(quality > 70.0, "{name}: {quality:.1} dB from ffmpeg");
            assert_ne!(
                ours, reference,
                "{name}: the standard's rounding should show"
            );
        }
    }

    #[test]
    fn g726_should_refuse_bytes_that_are_not_whole_groups_of_codewords() {
        let mut g726 = stream(Format::G726 {
            bits: 3,
            aal2: false,
        });
        assert_eq!(
            g726.decode(&[0; 4]),
            Err(Error::G726Length {
                len: 4,
                group: 3,
                bits: 3
            })
        );
        assert_eq!(g726.decode(&[0; 3]).map(|d| d.samples.len()), Ok(8));
    }

    #[test]
    fn stream_should_refuse_an_empty_message() {
        assert_eq!(stream(Format::Opus).decode(&[]), Err(Error::Empty));
    }

    #[test]
    fn opus_should_refuse_a_packet_it_cannot_read() {
        // A code 3 packet that says it holds no frames.
        let refused = stream(Format::Opus).decode(&[0x03, 0x00]);
        assert!(matches!(refused, Err(Error::Opus(_))), "{refused:?}");
    }

    #[test]
    fn aac_should_refuse_bytes_without_an_adts_header() {
        let refused = stream(Format::Aac).decode(&[1, 2, 3, 4, 5, 6, 7, 8]);
        assert!(matches!(refused, Err(Error::Aac(_))), "{refused:?}");
    }
}
