//! Recordings written for tests: MCAP files of `pkg/V` messages (`float64 x`, `float64
//! y`), in ROS 1's encoding, with `x` as given and `y` zero.

use std::path::Path;

/// The definition of `pkg/V`.
pub(crate) const V: &str = "float64 x\nfloat64 y\n";

/// A `pkg/V` message with `x` as given, in ROS 1's encoding.
pub(crate) fn v(x: f64) -> Vec<u8> {
    let mut data = x.to_le_bytes().to_vec();
    data.extend_from_slice(&0f64.to_le_bytes());
    data
}

/// Writes an MCAP file of one topic of `pkg/V`, at the log times and values given.
pub(crate) fn write_mcap(file: &Path, topic: &str, samples: impl IntoIterator<Item = (u64, f64)>) {
    write_mcap_topics(file, &[(topic, samples.into_iter().collect())]);
}

/// Writes an MCAP file of several topics of `pkg/V`, each at the log times and values
/// given, merged in log-time order.
pub(crate) fn write_mcap_topics(file: &Path, topics: &[(&str, Vec<(u64, f64)>)]) {
    let out = std::io::BufWriter::new(std::fs::File::create(file).expect("a file"));
    let mut writer = mcap::Writer::new(out).expect("a writer");
    let schema = writer
        .add_schema("pkg/V", "ros1msg", V.as_bytes())
        .expect("a schema");
    let channels: Vec<u16> = topics
        .iter()
        .map(|(topic, _)| {
            writer
                .add_channel(schema, topic, "ros1", &std::collections::BTreeMap::new())
                .expect("a channel")
        })
        .collect();
    let mut all: Vec<(u64, usize, f64)> = topics
        .iter()
        .enumerate()
        .flat_map(|(i, (_, samples))| samples.iter().map(move |&(t, x)| (t, i, x)))
        .collect();
    all.sort_by_key(|&(t, i, _)| (t, i));
    for (sequence, (t, i, x)) in all.into_iter().enumerate() {
        writer
            .write_to_known_channel(
                &mcap::records::MessageHeader {
                    channel_id: channels[i],
                    sequence: u32::try_from(sequence).expect("fits"),
                    log_time: t,
                    publish_time: t,
                },
                &v(x),
            )
            .expect("written");
    }
    writer.finish().expect("finished");
}
