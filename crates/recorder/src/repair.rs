//! Mending a recording whose writing never finished, because the app was killed or the
//! computer lost power. Such a file has every chunk written before that moment but no
//! index at the end, and cannot be played back until it has one.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{BufWriter, Read};
use std::path::{Path, PathBuf};

use mcap::records::{MessageHeader, Record};
use mcap::sans_io::linear_reader::{LinearReadEvent, LinearReader};
use mcap::{Compression, WriteOptions};

use crate::RecordError;
use crate::format::PROFILE;

/// How a mend went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Mended {
    /// Messages saved.
    pub(crate) messages: u64,
    /// Whether the file ended part of the way through a record, which is then lost.
    pub(crate) cut_short: bool,
}

/// Rewrites the unfinished recording at `path` with everything that can still be read
/// from it, and an index. The file is replaced only once the new one is complete.
pub(crate) fn mend(path: &Path) -> Result<Mended, RecordError> {
    let mut input = File::open(path).map_err(|e| RecordError::io(path, e))?;
    let mended_path: PathBuf = path.with_extension("mending");
    let output = File::create(&mended_path).map_err(|e| RecordError::io(&mended_path, e))?;
    let mut writer = WriteOptions::new()
        .compression(Some(Compression::Zstd))
        .profile(PROFILE)
        .create(BufWriter::new(output))
        .map_err(|e| RecordError::mcap(&mended_path, e))?;

    // Old ids to new, as schemas and channels are met.
    let mut schemas: HashMap<u16, u16> = HashMap::new();
    let mut channels: HashMap<u16, u16> = HashMap::new();
    let mut messages = 0_u64;
    let mut cut_short = false;
    let mut reader = LinearReader::new();
    while let Some(event) = reader.next_event() {
        let event = match event {
            Ok(event) => event,
            // The end of an unfinished file: whatever was being written when it stopped.
            Err(_) => {
                cut_short = true;
                break;
            }
        };
        match event {
            LinearReadEvent::ReadRequest(need) => {
                let read = input
                    .read(reader.insert(need))
                    .map_err(|e| RecordError::io(path, e))?;
                reader.notify_read(read);
            }
            LinearReadEvent::Record { opcode, data } => {
                let Ok(record) = mcap::parse_record(opcode, data) else {
                    cut_short = true;
                    break;
                };
                match record {
                    Record::Schema { header, data } => {
                        let id = writer
                            .add_schema(&header.name, &header.encoding, &data)
                            .map_err(|e| RecordError::mcap(&mended_path, e))?;
                        schemas.insert(header.id, id);
                    }
                    Record::Channel(channel) => {
                        let schema = schemas.get(&channel.schema_id).copied().unwrap_or(0);
                        let id = writer
                            .add_channel(
                                schema,
                                &channel.topic,
                                &channel.message_encoding,
                                &channel.metadata,
                            )
                            .map_err(|e| RecordError::mcap(&mended_path, e))?;
                        channels.insert(channel.id, id);
                    }
                    Record::Message { header, data } => {
                        let Some(&channel_id) = channels.get(&header.channel_id) else {
                            continue;
                        };
                        writer
                            .write_to_known_channel(
                                &MessageHeader {
                                    channel_id,
                                    ..header
                                },
                                &data,
                            )
                            .map_err(|e| RecordError::mcap(&mended_path, e))?;
                        messages += 1;
                    }
                    Record::Metadata(metadata) => {
                        writer
                            .write_metadata(&mcap::records::Metadata {
                                name: metadata.name,
                                metadata: metadata.metadata.into_iter().collect::<BTreeMap<_, _>>(),
                            })
                            .map_err(|e| RecordError::mcap(&mended_path, e))?;
                    }
                    _ => {}
                }
            }
        }
    }
    writer
        .finish()
        .map_err(|e| RecordError::mcap(&mended_path, e))?;
    drop(writer);
    std::fs::rename(&mended_path, path).map_err(|e| RecordError::io(path, e))?;
    Ok(Mended {
        messages,
        cut_short,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::replay::{Replay, read_index};
    use crate::writer::{About, FileWriter};
    use disrupt_engine::Sample;

    /// A recording as the app leaves it when killed: everything flushed to disk, and
    /// no index at the end.
    fn killed_while_writing(path: &Path, samples: &[(i64, f64)]) {
        let mut writer = FileWriter::create(
            path,
            &About {
                machine: "bench:8080".to_owned(),
                name: String::new(),
                by_hand: false,
                started_ns: 0,
            },
        )
        .expect("created");
        for &(t_ns, value) in samples {
            writer
                .sample(
                    "motor1/position",
                    "rev",
                    "bench:8080",
                    Sample { t_ns, value },
                )
                .expect("written");
        }
        writer.flush().expect("flushed");
        // Never finished, as when the process ends here.
        std::mem::forget(writer);
    }

    #[test]
    fn mend_should_give_an_unfinished_recording_an_index() {
        let folder = tempfile::tempdir().expect("temporary folder");
        let path = folder.path().join("killed.mcap");
        killed_while_writing(&path, &[(100, 1.0)]);
        assert!(read_index(&path).expect("readable").is_none());

        mend(&path).expect("mended");

        assert!(read_index(&path).expect("readable").is_some());
    }

    #[test]
    fn mend_should_keep_everything_written_before_the_app_stopped() {
        let folder = tempfile::tempdir().expect("temporary folder");
        let path = folder.path().join("killed.mcap");
        killed_while_writing(&path, &[(100, 1.0), (200, 2.0)]);

        mend(&path).expect("mended");

        let replay = Replay::open(&path).expect("opens");
        let id = replay.engine().catalog()[0].id;
        let played = replay
            .engine()
            .samples_after(id, 0, 10)
            .expect("known signal")
            .samples;
        assert_eq!((played.len(), replay.machine()), (2, "bench:8080"));
    }
}
