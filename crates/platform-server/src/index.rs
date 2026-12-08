//! A recording's index, read from the summary at the end of its MCAP file by two range
//! reads of the bucket, whatever the file's size: its last 37 bytes (the footer, which
//! says where the summary starts), then the summary itself. The same two reads work on a
//! folder and on S3, and the file is never read whole.
//!
//! The format is at <https://mcap.dev/spec>; the `mcap` crate parses the summary's
//! records from the bytes handed to it, as `disrupt-files` does when it opens a file.

use std::io::SeekFrom;

use disrupt_platform_catalogue::{
    AttachmentEntry, ChannelEntry, ChunkEntry, Index, MetadataEntry, SchemaEntry,
};
use mcap::records::op;
use mcap::sans_io::{SummaryReadEvent, SummaryReader, SummaryReaderOptions};
use object_store::path::Path;
use object_store::{ObjectStore, ObjectStoreExt};

/// What every MCAP file starts and ends with.
pub(crate) const MAGIC: &[u8] = b"\x89MCAP0\r\n";
/// The footer record (an opcode, a length and a 20-byte body) and the magic after it.
pub(crate) const FOOTER_AND_MAGIC: u64 = 1 + 8 + 20 + 8;

/// Why a file was not taken as a recording, in words for whoever uploaded it.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub(crate) enum IndexError {
    /// It does not start as an MCAP file does.
    #[error(
        "it is not an MCAP file: it does not start with MCAP's magic bytes. ROS bags, .db3 and ULog files are not taken yet; `mcap convert` writes an MCAP file from a bag or a .db3"
    )]
    NotMcap,
    /// It does not end as one does.
    #[error(
        "it does not end as an MCAP file does, so its writing was cut off; `mcap recover` writes a whole copy"
    )]
    CutOff,
    /// It has no summary.
    #[error(
        "it has no summary to find its topics and times in; `mcap recover` writes a copy with one"
    )]
    NoSummary,
    /// It holds no messages.
    #[error("it holds no messages")]
    Empty,
    /// Its summary is damaged.
    #[error("its summary cannot be read: {0}")]
    Bad(String),
    /// The bucket could not be read.
    #[error("the bucket could not be read: {0}")]
    Bucket(String),
}

/// Where the summary starts, from the last [`FOOTER_AND_MAGIC`] bytes of a file `len`
/// bytes long.
pub(crate) fn summary_start(len: u64, footer: &[u8]) -> Result<u64, IndexError> {
    let magic = len_of(MAGIC);
    let Some(footer_at) = len.checked_sub(FOOTER_AND_MAGIC).filter(|&at| at >= magic) else {
        return Err(IndexError::CutOff);
    };
    if len_of(footer) != FOOTER_AND_MAGIC {
        return Err(IndexError::CutOff);
    }
    let (head, end) = footer.split_at(footer.len() - MAGIC.len());
    if end != MAGIC {
        return Err(IndexError::CutOff);
    }
    if head[0] != op::FOOTER {
        return Err(IndexError::Bad(
            "the file does not end with a footer".into(),
        ));
    }
    let start = head
        .get(9..17)
        .and_then(|b| b.try_into().ok())
        .map_or(0, u64::from_le_bytes);
    if start == 0 {
        return Err(IndexError::NoSummary);
    }
    if !(magic..=footer_at).contains(&start) {
        return Err(IndexError::Bad(format!(
            "the footer puts the summary at byte {start}, outside the file"
        )));
    }
    Ok(start)
}

/// The index the summary holds: `tail` is the file from `start` to its end, `len` bytes
/// in all.
pub(crate) fn index_of(len: u64, start: u64, tail: &[u8]) -> Result<Index, IndexError> {
    let mut reader =
        SummaryReader::new_with_options(SummaryReaderOptions::default().with_file_size(len));
    let mut pos = 0u64;
    while let Some(event) = reader.next_event() {
        match event {
            Ok(SummaryReadEvent::SeekRequest(to)) => {
                pos = match to {
                    SeekFrom::Start(at) => at,
                    SeekFrom::End(back) => len.saturating_add_signed(back),
                    SeekFrom::Current(step) => pos.saturating_add_signed(step),
                };
                reader.notify_seeked(pos);
            }
            Ok(SummaryReadEvent::ReadRequest(want)) => {
                // All it asks for is in the tail already read: the summary and the footer.
                let from = usize::try_from(pos.saturating_sub(start)).unwrap_or(usize::MAX);
                let available = tail.get(from..).unwrap_or_default();
                let n = want.min(available.len());
                reader.insert(n).copy_from_slice(&available[..n]);
                reader.notify_read(n);
                pos += len_of(&available[..n]);
            }
            Err(error) => return Err(IndexError::Bad(error.to_string())),
        }
    }
    let summary = reader.finish().unwrap_or_default();
    if let Some(stats) = &summary.stats
        && u64::from(stats.chunk_count) != len_of(&summary.chunk_indexes)
    {
        return Err(IndexError::Bad(format!(
            "it indexes {} of the {} chunks it counts",
            summary.chunk_indexes.len(),
            stats.chunk_count
        )));
    }

    let mut schemas: Vec<SchemaEntry> = summary
        .schemas
        .values()
        .map(|schema| SchemaEntry {
            id: schema.id,
            name: schema.name.clone(),
            encoding: schema.encoding.clone(),
            data: schema.data.to_vec(),
        })
        .collect();
    schemas.sort_by_key(|schema| schema.id);
    let counts = summary.stats.as_ref().map(|s| &s.channel_message_counts);
    let mut channels: Vec<ChannelEntry> = summary
        .channels
        .values()
        .map(|channel| ChannelEntry {
            id: channel.id,
            topic: channel.topic.clone(),
            message_encoding: channel.message_encoding.clone(),
            schema_id: channel.schema.as_ref().map(|schema| schema.id),
            metadata: channel.metadata.clone(),
            message_count: counts.and_then(|counts| counts.get(&channel.id).copied()),
        })
        .collect();
    channels.sort_by_key(|channel| channel.id);
    let chunks: Vec<ChunkEntry> = summary
        .chunk_indexes
        .iter()
        .map(|chunk| ChunkEntry {
            offset: chunk.chunk_start_offset,
            length: chunk.chunk_length,
            message_start_time: chunk.message_start_time,
            message_end_time: chunk.message_end_time,
            compression: chunk.compression.clone(),
            compressed_size: chunk.compressed_size,
            uncompressed_size: chunk.uncompressed_size,
            message_indexes: chunk.message_index_offsets.clone(),
            message_index_length: chunk.message_index_length,
        })
        .collect();
    let attachments = summary
        .attachment_indexes
        .iter()
        .map(|a| AttachmentEntry {
            offset: a.offset,
            length: a.length,
            log_time: a.log_time,
            create_time: a.create_time,
            data_size: a.data_size,
            name: a.name.clone(),
            media_type: a.media_type.clone(),
        })
        .collect();
    let metadata = summary
        .metadata_indexes
        .iter()
        .map(|m| MetadataEntry {
            offset: m.offset,
            length: m.length,
            name: m.name.clone(),
        })
        .collect();

    // The time range and count from its statistics; failing those, the times from its
    // chunks, with no count, which nothing lists.
    let (begin, end, message_count) = match &summary.stats {
        Some(stats) if stats.message_count == 0 => return Err(IndexError::Empty),
        Some(stats) => (
            stats.message_start_time,
            stats.message_end_time,
            stats.message_count,
        ),
        None => {
            let begin = chunks.iter().map(|c| c.message_start_time).min();
            let end = chunks.iter().map(|c| c.message_end_time).max();
            match begin.zip(end) {
                Some((begin, end)) => (begin, end, 0),
                None => return Err(IndexError::NoSummary),
            }
        }
    };
    Ok(Index {
        start: begin,
        end,
        message_count,
        schemas,
        channels,
        chunks,
        attachments,
        metadata,
    })
}

/// The index of the MCAP file at `path` in `bucket`, `len` bytes long, by two range
/// reads.
pub(crate) async fn read(
    bucket: &dyn ObjectStore,
    path: &Path,
    len: u64,
) -> Result<Index, IndexError> {
    if len < FOOTER_AND_MAGIC + len_of(MAGIC) {
        return Err(IndexError::CutOff);
    }
    let failed = |e: object_store::Error| IndexError::Bucket(e.to_string());
    let footer = bucket
        .get_range(path, len - FOOTER_AND_MAGIC..len)
        .await
        .map_err(failed)?;
    let start = summary_start(len, &footer)?;
    let tail = bucket.get_range(path, start..len).await.map_err(failed)?;
    index_of(len, start, &tail)
}

fn len_of<T>(items: &[T]) -> u64 {
    u64::try_from(items.len()).unwrap_or(u64::MAX)
}

#[cfg(test)]
pub(crate) mod tests {
    #![allow(clippy::expect_used, reason = "tests")]

    use std::collections::BTreeMap;

    use super::*;

    pub(crate) const T0: u64 = 1_764_000_000_000_000_000;

    /// An MCAP file of `/pose` (JSON, 100 messages a second for `seconds`) and `/imu`
    /// (every tenth), zstd chunks of about `chunk` bytes, and an attachment and a
    /// metadata record.
    pub(crate) fn mcap_file(seconds: u64, chunk: u64) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        let mut writer = mcap::Writer::with_options(
            &mut out,
            mcap::WriteOptions::new()
                .chunk_size(Some(chunk))
                .compression(Some(mcap::Compression::Zstd)),
        )
        .expect("writer");
        let pose_schema = writer
            .add_schema("Pose", "jsonschema", br#"{"type":"object"}"#)
            .expect("schema");
        let imu_schema = writer
            .add_schema("Imu", "jsonschema", br#"{"type":"object","title":"imu"}"#)
            .expect("schema");
        let pose = writer
            .add_channel(pose_schema, "/pose", "json", &BTreeMap::new())
            .expect("channel");
        let imu = writer
            .add_channel(
                imu_schema,
                "/imu",
                "json",
                &BTreeMap::from([("frame".to_owned(), "base".to_owned())]),
            )
            .expect("channel");
        for i in 0..seconds * 100 {
            let at = T0 + i * 10_000_000;
            let channel = if i % 10 == 9 { imu } else { pose };
            let data = format!(r#"{{"i":{i},"x":{}}}"#, (i as f64).sin());
            writer
                .write_to_known_channel(
                    &mcap::records::MessageHeader {
                        channel_id: channel,
                        sequence: i as u32,
                        log_time: at,
                        publish_time: at,
                    },
                    data.as_bytes(),
                )
                .expect("written");
        }
        writer
            .attach(&mcap::Attachment {
                log_time: T0,
                create_time: T0,
                name: "calibration.yaml".into(),
                media_type: "application/yaml".into(),
                data: std::borrow::Cow::Borrowed(b"fx: 500"),
            })
            .expect("attached");
        writer
            .write_metadata(&mcap::records::Metadata {
                name: "device".into(),
                metadata: BTreeMap::from([("name".to_owned(), "rover-1".to_owned())]),
            })
            .expect("metadata");
        writer.finish().expect("finished");
        drop(writer);
        out.into_inner()
    }

    /// The index of a whole file in memory, which must have one.
    pub(crate) fn index_of_file(bytes: &[u8]) -> Index {
        index(bytes).expect("indexed")
    }

    fn index(bytes: &[u8]) -> Result<Index, IndexError> {
        let len = len_of(bytes);
        let footer = &bytes[bytes.len() - FOOTER_AND_MAGIC as usize..];
        let start = summary_start(len, footer)?;
        index_of(len, start, &bytes[start as usize..])
    }

    #[test]
    fn the_index_should_hold_the_files_time_range_and_counts() {
        let bytes = mcap_file(10, 4096);

        let index = index(&bytes).expect("indexed");

        assert_eq!((index.start, index.end), (T0, T0 + 999 * 10_000_000));
        assert_eq!(index.message_count, 1000);
        let channels: Vec<_> = index
            .channels
            .iter()
            .map(|c| (c.topic.as_str(), c.message_count, c.schema_id))
            .collect();
        assert_eq!(
            channels,
            [("/pose", Some(900), Some(1)), ("/imu", Some(100), Some(2))]
        );
        assert_eq!(index.channels[1].metadata["frame"], "base");
        assert_eq!(index.schemas[1].data, br#"{"type":"object","title":"imu"}"#);
    }

    #[test]
    fn the_index_should_place_every_chunk_where_the_file_has_it() {
        let bytes = mcap_file(10, 4096);

        let index = index(&bytes).expect("indexed");

        assert!(index.chunks.len() > 5, "{} chunks", index.chunks.len());
        for chunk in &index.chunks {
            let at = chunk.offset as usize;
            // A chunk record starts with its opcode.
            assert_eq!(bytes[at], op::CHUNK, "chunk at {at}");
            assert_eq!(chunk.compression, "zstd");
            // Its message indexes follow it, each starting with theirs.
            for offset in chunk.message_indexes.values() {
                assert_eq!(bytes[*offset as usize], op::MESSAGE_INDEX);
            }
        }
        assert_eq!(index.chunks[0].message_start_time, T0);
    }

    #[test]
    fn the_index_should_hold_the_files_attachments_and_metadata() {
        let bytes = mcap_file(1, 4096);

        let index = index(&bytes).expect("indexed");

        assert_eq!(index.attachments.len(), 1);
        assert_eq!(index.attachments[0].name, "calibration.yaml");
        assert_eq!(bytes[index.attachments[0].offset as usize], op::ATTACHMENT);
        assert_eq!(index.metadata.len(), 1);
        assert_eq!(index.metadata[0].name, "device");
        assert_eq!(bytes[index.metadata[0].offset as usize], op::METADATA);
    }

    #[test]
    fn a_file_whose_writing_was_cut_off_should_be_said_to_be() {
        let bytes = mcap_file(1, 4096);
        let cut = &bytes[..bytes.len() - 100];

        assert_eq!(index(cut), Err(IndexError::CutOff));
    }

    #[test]
    fn a_file_without_a_summary_should_be_said_to_have_none() {
        let mut out = std::io::Cursor::new(Vec::new());
        let mut writer = mcap::Writer::with_options(
            &mut out,
            mcap::WriteOptions::new()
                .emit_summary_records(false)
                .emit_summary_offsets(false)
                .emit_statistics(false)
                .emit_chunk_indexes(false)
                .emit_message_indexes(false)
                .emit_attachment_indexes(false)
                .emit_metadata_indexes(false)
                .repeat_channels(false)
                .repeat_schemas(false),
        )
        .expect("writer");
        let channel = writer
            .add_channel(0, "/x", "json", &BTreeMap::new())
            .expect("channel");
        writer
            .write_to_known_channel(
                &mcap::records::MessageHeader {
                    channel_id: channel,
                    sequence: 0,
                    log_time: T0,
                    publish_time: T0,
                },
                b"{}",
            )
            .expect("written");
        writer.finish().expect("finished");
        drop(writer);

        assert_eq!(index(&out.into_inner()), Err(IndexError::NoSummary));
    }

    #[test]
    fn a_footer_pointing_outside_the_file_should_be_said_to_be_damaged() {
        let mut bytes = mcap_file(1, 4096);
        let at = bytes.len() - FOOTER_AND_MAGIC as usize + 9;
        bytes[at..at + 8].copy_from_slice(&u64::MAX.to_le_bytes());

        assert!(matches!(index(&bytes), Err(IndexError::Bad(_))));
    }
}
