//! Decompressing a chunk: none, LZ4 frames, zstd or bzip2.

use std::io::Read;

/// A chunk's decompressed size is declared by the file, which may be damaged; space is
/// reserved for at most this much up front and grows as bytes actually arrive.
const MOST_RESERVED: usize = 64 << 20;

/// How a chunk is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Compression {
    /// As it is.
    None,
    /// LZ4 frames, one after another.
    Lz4,
    /// Zstandard frames.
    Zstd,
    /// bzip2 streams.
    Bz2,
    /// Something not read here, by the name the file gives it.
    Other(String),
}

impl Compression {
    /// An MCAP chunk's compression, by the name MCAP gives it.
    pub(crate) fn mcap(name: &str) -> Self {
        match name {
            "" => Self::None,
            "lz4" => Self::Lz4,
            "zstd" => Self::Zstd,
            other => Self::Other(other.to_owned()),
        }
    }

    /// A ROS 1 bag chunk's compression, by the name a bag gives it.
    pub(crate) fn bag(name: &str) -> Self {
        match name {
            "none" => Self::None,
            "lz4" => Self::Lz4,
            "bz2" => Self::Bz2,
            other => Self::Other(other.to_owned()),
        }
    }
}

/// Why a chunk could not be decompressed.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Undone {
    /// It is compressed in a way not read here.
    Unsupported(String),
    /// Its bytes are not what its compression says.
    Failed(String),
}

/// Decompresses `stored` into exactly `plain` bytes. Uses the CPU for as long as the
/// chunk takes, so it belongs on a thread that may block.
pub(crate) fn decompress(
    compression: &Compression,
    stored: Vec<u8>,
    plain: u64,
) -> Result<Vec<u8>, Undone> {
    // One byte more than declared is enough to know the chunk is longer than it says.
    let most = plain.saturating_add(1);
    let reserve = usize::try_from(plain).map_or(MOST_RESERVED, |p| p.min(MOST_RESERVED));
    let mut out = Vec::new();
    let failed = |e: std::io::Error| Undone::Failed(e.to_string());
    match compression {
        Compression::None => out = stored,
        Compression::Lz4 => {
            out.reserve(reserve);
            let mut rest: &[u8] = &stored;
            while !rest.is_empty() && len(&out) <= plain {
                let mut decoder = lz4::Decoder::new(rest).map_err(failed)?;
                (&mut decoder)
                    .take(most - len(&out))
                    .read_to_end(&mut out)
                    .map_err(failed)?;
                let (left, finished) = decoder.finish();
                if len(&out) > plain {
                    break;
                }
                finished.map_err(|_| Undone::Failed("an LZ4 frame stops part way".into()))?;
                rest = left;
            }
        }
        Compression::Zstd => {
            out.reserve(reserve);
            zstd::stream::read::Decoder::with_buffer(&stored[..])
                .map_err(failed)?
                .take(most)
                .read_to_end(&mut out)
                .map_err(failed)?;
        }
        Compression::Bz2 => {
            out.reserve(reserve);
            bzip2::read::MultiBzDecoder::new(&stored[..])
                .take(most)
                .read_to_end(&mut out)
                .map_err(failed)?;
        }
        Compression::Other(name) => return Err(Undone::Unsupported(name.clone())),
    }
    if len(&out) != plain {
        return Err(Undone::Failed(format!(
            "it holds {}{} bytes, not the {plain} it says",
            out.len(),
            if len(&out) > plain { " or more" } else { "" }
        )));
    }
    Ok(out)
}

fn len(bytes: &[u8]) -> u64 {
    // A slice's length always fits: no platform has more than 64 bits of address.
    u64::try_from(bytes.len()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    const PLAIN: &[u8] = b"the same words, the same words, the same words, again and again";

    fn lz4_frame(bytes: &[u8]) -> Vec<u8> {
        let mut encoder = lz4::EncoderBuilder::new()
            .build(Vec::new())
            .expect("encoder");
        encoder.write_all(bytes).expect("written");
        let (out, finished) = encoder.finish();
        finished.expect("finished");
        out
    }

    fn bz2(bytes: &[u8]) -> Vec<u8> {
        let mut encoder = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::default());
        encoder.write_all(bytes).expect("written");
        encoder.finish().expect("finished")
    }

    #[test]
    fn none_should_give_the_bytes_as_they_are() {
        assert_eq!(
            decompress(&Compression::None, PLAIN.to_vec(), len(PLAIN)),
            Ok(PLAIN.to_vec())
        );
    }

    #[test]
    fn none_should_refuse_bytes_of_another_length() {
        let result = decompress(&Compression::None, PLAIN.to_vec(), len(PLAIN) + 1);

        assert!(matches!(result, Err(Undone::Failed(_))), "{result:?}");
    }

    #[test]
    fn lz4_should_decompress_a_frame() {
        assert_eq!(
            decompress(&Compression::Lz4, lz4_frame(PLAIN), len(PLAIN)),
            Ok(PLAIN.to_vec())
        );
    }

    #[test]
    fn lz4_should_decompress_frames_one_after_another() {
        let mut stored = lz4_frame(&PLAIN[..10]);
        stored.extend(lz4_frame(&PLAIN[10..]));

        assert_eq!(
            decompress(&Compression::Lz4, stored, len(PLAIN)),
            Ok(PLAIN.to_vec())
        );
    }

    #[test]
    fn lz4_should_refuse_a_frame_that_stops_part_way() {
        let mut stored = lz4_frame(PLAIN);
        stored.truncate(stored.len() - 4);

        let result = decompress(&Compression::Lz4, stored, len(PLAIN));

        assert!(matches!(result, Err(Undone::Failed(_))), "{result:?}");
    }

    #[test]
    fn lz4_should_refuse_more_bytes_than_declared() {
        let result = decompress(&Compression::Lz4, lz4_frame(PLAIN), len(PLAIN) - 1);

        assert!(
            matches!(&result, Err(Undone::Failed(what)) if what.contains("or more")),
            "{result:?}"
        );
    }

    #[test]
    fn lz4_should_refuse_bytes_that_are_not_lz4() {
        let result = decompress(&Compression::Lz4, PLAIN.to_vec(), len(PLAIN));

        assert!(matches!(result, Err(Undone::Failed(_))), "{result:?}");
    }

    #[test]
    fn zstd_should_decompress_a_frame() {
        let stored = zstd::encode_all(PLAIN, 3).expect("compressed");

        assert_eq!(
            decompress(&Compression::Zstd, stored, len(PLAIN)),
            Ok(PLAIN.to_vec())
        );
    }

    #[test]
    fn zstd_should_refuse_fewer_bytes_than_declared() {
        let stored = zstd::encode_all(PLAIN, 3).expect("compressed");

        let result = decompress(&Compression::Zstd, stored, len(PLAIN) + 5);

        assert!(matches!(result, Err(Undone::Failed(_))), "{result:?}");
    }

    #[test]
    fn zstd_should_refuse_bytes_that_are_not_zstd() {
        let result = decompress(&Compression::Zstd, PLAIN.to_vec(), len(PLAIN));

        assert!(matches!(result, Err(Undone::Failed(_))), "{result:?}");
    }

    #[test]
    fn bz2_should_decompress_a_stream() {
        assert_eq!(
            decompress(&Compression::Bz2, bz2(PLAIN), len(PLAIN)),
            Ok(PLAIN.to_vec())
        );
    }

    #[test]
    fn bz2_should_refuse_bytes_that_are_not_bz2() {
        let result = decompress(&Compression::Bz2, PLAIN.to_vec(), len(PLAIN));

        assert!(matches!(result, Err(Undone::Failed(_))), "{result:?}");
    }

    #[test]
    fn another_compression_should_be_named_as_unsupported() {
        let result = decompress(&Compression::Other("brotli".into()), PLAIN.to_vec(), 3);

        assert_eq!(result, Err(Undone::Unsupported("brotli".into())));
    }

    #[test]
    fn mcap_names_should_map_to_compressions() {
        assert_eq!(
            ["", "lz4", "zstd", "bz2"].map(Compression::mcap),
            [
                Compression::None,
                Compression::Lz4,
                Compression::Zstd,
                Compression::Other("bz2".into())
            ]
        );
    }

    #[test]
    fn bag_names_should_map_to_compressions() {
        assert_eq!(
            ["none", "lz4", "bz2", ""].map(Compression::bag),
            [
                Compression::None,
                Compression::Lz4,
                Compression::Bz2,
                Compression::Other(String::new())
            ]
        );
    }
}
