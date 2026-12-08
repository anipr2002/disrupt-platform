//! An MP4 file of one H.264 video track, written with its index first ("fast start"), so
//! a page that streams it can play it before it has all of it.
//!
//! Samples are appended to a scratch file as they are encoded; finishing writes `ftyp`,
//! then `moov` (whose chunk offsets are known once every sample's size is), then `mdat`
//! copied from the scratch file. Each sample is one frame: its NAL units, each behind a
//! four-byte length (ISO/IEC 14496-15), with the sequence and picture parameter sets
//! kept once in the track's `avcC` rather than in the samples. Every sample is one tick
//! of a timescale equal to the frame rate, so frame `n` is at exactly `n / fps` seconds.

use std::io::{self, Read, Seek, SeekFrom, Write};

/// What is known of the track once every frame is written.
#[derive(Debug, Default)]
pub(crate) struct Track {
    /// Width and height, in pixels.
    pub width: u32,
    pub height: u32,
    /// Frames a second, and the track's timescale.
    pub fps: u32,
    /// The first sequence parameter set seen, without a start code.
    pub sps: Option<Vec<u8>>,
    /// The first picture parameter set seen.
    pub pps: Option<Vec<u8>>,
    /// Each sample's size in bytes, in order.
    pub sizes: Vec<u32>,
    /// The samples that are keyframes, counted from 1.
    pub keyframes: Vec<u32>,
    /// Bytes of samples written.
    pub bytes: u64,
}

/// NAL unit types (H.264 Table 7-1).
const NAL_IDR: u8 = 5;
const NAL_SPS: u8 = 7;
const NAL_PPS: u8 = 8;
const NAL_AUD: u8 = 9;

impl Track {
    /// Takes one encoded frame as NAL units with start codes (Annex B), and writes it as
    /// a sample to `out`. A frame the encoder skipped (no picture NAL units) is still a
    /// sample, an empty one, so the frames keep their times; H.264 has no empty
    /// picture, so the caller asks the encoder never to skip.
    pub fn push(&mut self, annex_b: &[u8], out: &mut impl Write) -> io::Result<()> {
        let mut sample = Vec::with_capacity(annex_b.len() + 16);
        let mut keyframe = false;
        for nal in split_annex_b(annex_b) {
            let Some(&header) = nal.first() else { continue };
            match header & 0x1f {
                NAL_SPS => {
                    if self.sps.is_none() {
                        self.sps = Some(nal.to_vec());
                    }
                }
                NAL_PPS => {
                    if self.pps.is_none() {
                        self.pps = Some(nal.to_vec());
                    }
                }
                NAL_AUD => {}
                kind => {
                    keyframe |= kind == NAL_IDR;
                    let len = u32::try_from(nal.len()).map_err(|_| too_large())?;
                    sample.extend_from_slice(&len.to_be_bytes());
                    sample.extend_from_slice(nal);
                }
            }
        }
        out.write_all(&sample)?;
        let size = u32::try_from(sample.len()).map_err(|_| too_large())?;
        self.sizes.push(size);
        self.bytes += u64::from(size);
        if keyframe {
            self.keyframes
                .push(u32::try_from(self.sizes.len()).map_err(|_| too_large())?);
        }
        Ok(())
    }

    /// Writes the whole file to `out`: `ftyp`, `moov` and `mdat` with the samples read
    /// from `samples`, which holds exactly [`Track::bytes`] of them.
    pub fn finish(&self, samples: &mut (impl Read + Seek), out: &mut impl Write) -> io::Result<()> {
        let sps = self.sps.as_deref().ok_or_else(|| missing("sequence"))?;
        let pps = self.pps.as_deref().ok_or_else(|| missing("picture"))?;
        let ftyp = ftyp();
        // The offsets in `moov` depend on its own size, which does not depend on them
        // once the offset width is chosen: 64-bit when the file could pass 4 GiB.
        let wide = self.bytes > u64::from(u32::MAX) / 2;
        let size_of_moov = self.moov(sps, pps, 0, wide).len() as u64;
        let mdat_header = if self.bytes + 8 > u64::from(u32::MAX) {
            16
        } else {
            8
        };
        let first = ftyp.len() as u64 + size_of_moov + mdat_header;
        let moov = self.moov(sps, pps, first, wide);
        out.write_all(&ftyp)?;
        out.write_all(&moov)?;
        if mdat_header == 16 {
            out.write_all(&1u32.to_be_bytes())?;
            out.write_all(b"mdat")?;
            out.write_all(&(self.bytes + 16).to_be_bytes())?;
        } else {
            out.write_all(&((self.bytes + 8) as u32).to_be_bytes())?;
            out.write_all(b"mdat")?;
        }
        samples.seek(SeekFrom::Start(0))?;
        let copied = io::copy(&mut samples.take(self.bytes), out)?;
        if copied != self.bytes {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the encoded frames were cut short",
            ));
        }
        Ok(())
    }

    fn duration(&self) -> u32 {
        self.sizes.len() as u32
    }

    /// The `moov` box, with the samples' data starting at `first` in the file.
    fn moov(&self, sps: &[u8], pps: &[u8], first: u64, wide: bool) -> Vec<u8> {
        // Movie timescale in milliseconds; the track's is the frame rate.
        let movie_duration =
            (u64::from(self.duration()) * 1000).div_ceil(u64::from(self.fps.max(1))) as u32;
        let mut mvhd = full(0, 0);
        mvhd.extend_from_slice(&[0; 8]); // created, modified
        mvhd.extend_from_slice(&1000u32.to_be_bytes());
        mvhd.extend_from_slice(&movie_duration.to_be_bytes());
        mvhd.extend_from_slice(&0x0001_0000u32.to_be_bytes()); // rate 1.0
        mvhd.extend_from_slice(&0x0100u16.to_be_bytes()); // volume 1.0
        mvhd.extend_from_slice(&[0; 10]);
        mvhd.extend_from_slice(&matrix());
        mvhd.extend_from_slice(&[0; 24]); // pre-defined
        mvhd.extend_from_slice(&2u32.to_be_bytes()); // next track id

        let mut tkhd = full(0, 0x3); // enabled, in movie
        tkhd.extend_from_slice(&[0; 8]);
        tkhd.extend_from_slice(&1u32.to_be_bytes()); // track id
        tkhd.extend_from_slice(&[0; 4]);
        tkhd.extend_from_slice(&movie_duration.to_be_bytes());
        tkhd.extend_from_slice(&[0; 8]);
        tkhd.extend_from_slice(&[0; 4]); // layer, alternate group
        tkhd.extend_from_slice(&[0; 4]); // volume, reserved
        tkhd.extend_from_slice(&matrix());
        tkhd.extend_from_slice(&(self.width << 16).to_be_bytes());
        tkhd.extend_from_slice(&(self.height << 16).to_be_bytes());

        let mut mdhd = full(0, 0);
        mdhd.extend_from_slice(&[0; 8]);
        mdhd.extend_from_slice(&self.fps.to_be_bytes());
        mdhd.extend_from_slice(&self.duration().to_be_bytes());
        mdhd.extend_from_slice(&0x55c4u16.to_be_bytes()); // language "und"
        mdhd.extend_from_slice(&[0; 2]);

        let mut hdlr = full(0, 0);
        hdlr.extend_from_slice(&[0; 4]);
        hdlr.extend_from_slice(b"vide");
        hdlr.extend_from_slice(&[0; 12]);
        hdlr.extend_from_slice(b"Disrupt video\0");

        let mut vmhd = full(0, 1);
        vmhd.extend_from_slice(&[0; 8]);

        let mut dref = full(0, 0);
        dref.extend_from_slice(&1u32.to_be_bytes());
        dref.extend_from_slice(&bx(b"url ", &full(0, 1)));
        let dinf = bx(b"dinf", &bx(b"dref", &dref));

        let stbl = [
            bx(b"stsd", &self.stsd(sps, pps)),
            bx(b"stts", &{
                let mut stts = full(0, 0);
                stts.extend_from_slice(&1u32.to_be_bytes());
                stts.extend_from_slice(&self.duration().to_be_bytes());
                stts.extend_from_slice(&1u32.to_be_bytes());
                stts
            }),
            bx(b"stss", &{
                let mut stss = full(0, 0);
                stss.extend_from_slice(&(self.keyframes.len() as u32).to_be_bytes());
                for k in &self.keyframes {
                    stss.extend_from_slice(&k.to_be_bytes());
                }
                stss
            }),
            bx(b"stsc", &{
                // Every sample in a chunk of its own.
                let mut stsc = full(0, 0);
                stsc.extend_from_slice(&1u32.to_be_bytes());
                stsc.extend_from_slice(&1u32.to_be_bytes());
                stsc.extend_from_slice(&1u32.to_be_bytes());
                stsc.extend_from_slice(&1u32.to_be_bytes());
                stsc
            }),
            bx(b"stsz", &{
                let mut stsz = full(0, 0);
                stsz.extend_from_slice(&0u32.to_be_bytes());
                stsz.extend_from_slice(&(self.sizes.len() as u32).to_be_bytes());
                for s in &self.sizes {
                    stsz.extend_from_slice(&s.to_be_bytes());
                }
                stsz
            }),
            {
                let mut offsets = full(0, 0);
                offsets.extend_from_slice(&(self.sizes.len() as u32).to_be_bytes());
                let mut at = first;
                for s in &self.sizes {
                    if wide {
                        offsets.extend_from_slice(&at.to_be_bytes());
                    } else {
                        offsets.extend_from_slice(&(at as u32).to_be_bytes());
                    }
                    at += u64::from(*s);
                }
                bx(if wide { b"co64" } else { b"stco" }, &offsets)
            },
        ]
        .concat();
        let minf = [bx(b"vmhd", &vmhd), dinf, bx(b"stbl", &stbl)].concat();
        let mdia = [bx(b"mdhd", &mdhd), bx(b"hdlr", &hdlr), bx(b"minf", &minf)].concat();
        let trak = [bx(b"tkhd", &tkhd), bx(b"mdia", &mdia)].concat();
        bx(b"moov", &[bx(b"mvhd", &mvhd), bx(b"trak", &trak)].concat())
    }

    /// The sample description: one `avc1` entry with its `avcC`.
    fn stsd(&self, sps: &[u8], pps: &[u8]) -> Vec<u8> {
        let mut avc1 = vec![0; 6];
        avc1.extend_from_slice(&1u16.to_be_bytes()); // data reference index
        avc1.extend_from_slice(&[0; 16]);
        avc1.extend_from_slice(&(self.width as u16).to_be_bytes());
        avc1.extend_from_slice(&(self.height as u16).to_be_bytes());
        avc1.extend_from_slice(&0x0048_0000u32.to_be_bytes()); // 72 dpi
        avc1.extend_from_slice(&0x0048_0000u32.to_be_bytes());
        avc1.extend_from_slice(&[0; 4]);
        avc1.extend_from_slice(&1u16.to_be_bytes()); // frames per sample
        avc1.extend_from_slice(&[0; 32]); // compressor name
        avc1.extend_from_slice(&0x0018u16.to_be_bytes()); // depth
        avc1.extend_from_slice(&0xffffu16.to_be_bytes());

        let mut avcc = vec![
            1,
            sps.get(1).copied().unwrap_or(66),
            sps.get(2).copied().unwrap_or(0),
            sps.get(3).copied().unwrap_or(30),
            0xff, // four-byte lengths
            0xe1, // one SPS
        ];
        avcc.extend_from_slice(&(sps.len() as u16).to_be_bytes());
        avcc.extend_from_slice(sps);
        avcc.push(1);
        avcc.extend_from_slice(&(pps.len() as u16).to_be_bytes());
        avcc.extend_from_slice(pps);
        avc1.extend_from_slice(&bx(b"avcC", &avcc));

        let mut stsd = full(0, 0);
        stsd.extend_from_slice(&1u32.to_be_bytes());
        stsd.extend_from_slice(&bx(b"avc1", &avc1));
        stsd
    }
}

fn ftyp() -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(b"isom");
    body.extend_from_slice(&0x200u32.to_be_bytes());
    for brand in [b"isom", b"iso2", b"avc1", b"mp41"] {
        body.extend_from_slice(brand);
    }
    bx(b"ftyp", &body)
}

/// A box of `kind` around `body`.
fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 8);
    out.extend_from_slice(&((body.len() + 8) as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    out
}

/// A full box's version and flags.
fn full(version: u8, flags: u32) -> Vec<u8> {
    let mut out = flags.to_be_bytes().to_vec();
    out[0] = version;
    out
}

/// The identity transform.
fn matrix() -> [u8; 36] {
    let mut out = [0u8; 36];
    for (i, v) in [0x0001_0000u32, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000]
        .iter()
        .enumerate()
    {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}

fn too_large() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "a frame is too large for MP4")
}

fn missing(which: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("the encoder gave no {which} parameter set"),
    )
}

/// The NAL units in an Annex B stream, without their start codes.
pub(crate) fn split_annex_b(stream: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= stream.len() {
        if stream[i] == 0 && stream[i + 1] == 0 && stream[i + 2] == 1 {
            starts.push((i, i + 3));
            i += 3;
        } else {
            i += 1;
        }
    }
    let ends: Vec<usize> = starts
        .iter()
        .skip(1)
        .map(|&(at, _)| at)
        .chain(std::iter::once(stream.len()))
        .collect();
    starts.into_iter().zip(ends).map(move |((_, from), to)| {
        // A four-byte start code leaves a zero at the end of the unit before.
        let mut to = to;
        while to > from && stream[to - 1] == 0 {
            to -= 1;
        }
        &stream[from..to]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_annex_b_should_find_units_behind_three_and_four_byte_start_codes() {
        let stream = [
            0, 0, 0, 1, 0x67, 1, 2, 0, 0, 1, 0x68, 3, 0, 0, 0, 1, 0x65, 4, 5,
        ];
        let units: Vec<&[u8]> = split_annex_b(&stream).collect();
        assert_eq!(units, [&[0x67, 1, 2][..], &[0x68, 3], &[0x65, 4, 5]]);
    }

    #[test]
    fn push_should_keep_parameter_sets_out_of_samples_and_mark_keyframes() {
        let mut track = Track::default();
        let mut out = Vec::new();
        let idr = [
            0, 0, 0, 1, 0x67, 9, 0, 0, 0, 1, 0x68, 8, 0, 0, 0, 1, 0x65, 7, 7,
        ];
        let p = [0, 0, 0, 1, 0x41, 6];
        track.push(&idr, &mut out).ok();
        track.push(&p, &mut out).ok();
        assert_eq!(
            (
                track.sps.as_deref(),
                track.pps.as_deref(),
                &track.keyframes,
                &track.sizes
            ),
            (
                Some(&[0x67, 9][..]),
                Some(&[0x68, 8][..]),
                &vec![1],
                &vec![7, 6]
            )
        );
        assert_eq!(out, [0, 0, 0, 3, 0x65, 7, 7, 0, 0, 0, 2, 0x41, 6]);
    }

    #[test]
    fn finish_should_point_the_chunk_offsets_at_the_samples_in_mdat() {
        let mut track = Track {
            width: 16,
            height: 16,
            fps: 10,
            ..Track::default()
        };
        let mut samples = std::io::Cursor::new(Vec::new());
        track
            .push(
                &[0, 0, 1, 0x67, 1, 0, 0, 1, 0x68, 2, 0, 0, 1, 0x65, 0xaa],
                &mut samples,
            )
            .ok();
        track.push(&[0, 0, 1, 0x41, 0xbb], &mut samples).ok();
        let mut file = Vec::new();
        assert!(track.finish(&mut samples, &mut file).is_ok());
        // The second sample's offset, from `stco`, holds its length and 0x41 0xbb.
        let stco = file.windows(4).position(|w| w == b"stco").unwrap_or(0);
        let second = u32::from_be_bytes([
            file[stco + 16],
            file[stco + 17],
            file[stco + 18],
            file[stco + 19],
        ]) as usize;
        assert_eq!(&file[second..second + 6], &[0, 0, 0, 2, 0x41, 0xbb]);
    }
}
