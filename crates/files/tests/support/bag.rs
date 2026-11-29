//! Writes small ROS 1 bags by hand, to try what real recorders never write.

use std::io::Write;

/// A connection: its id, topic, type and definition.
#[derive(Debug, Clone)]
pub struct Connection {
    pub id: u32,
    pub topic: String,
    pub type_name: String,
    pub definition: String,
}

/// A message on a connection at seconds and nanoseconds.
#[derive(Debug, Clone)]
pub struct Sent {
    pub conn: u32,
    pub secs: u32,
    pub nsecs: u32,
    pub data: Vec<u8>,
}

/// A bag to write.
#[derive(Debug, Clone)]
pub struct Bag {
    pub compression: &'static str,
    pub connections: Vec<Connection>,
    pub chunks: Vec<Vec<Sent>>,
}

/// A written bag, with where its parts are, so tests can damage them.
#[derive(Debug, Clone)]
pub struct Written {
    pub bytes: Vec<u8>,
    pub index_pos: usize,
    pub chunk_positions: Vec<usize>,
}

pub fn field(name: &str, value: &[u8]) -> Vec<u8> {
    let mut field = name.as_bytes().to_vec();
    field.push(b'=');
    field.extend(value);
    let mut out = u32::try_from(field.len())
        .expect("short")
        .to_le_bytes()
        .to_vec();
    out.extend(field);
    out
}

pub fn record(fields: &[(&str, &[u8])], data: &[u8]) -> Vec<u8> {
    let header: Vec<u8> = fields.iter().flat_map(|(n, v)| field(n, v)).collect();
    let mut out = u32::try_from(header.len())
        .expect("short")
        .to_le_bytes()
        .to_vec();
    out.extend(header);
    out.extend(u32::try_from(data.len()).expect("short").to_le_bytes());
    out.extend(data);
    out
}

fn time(secs: u32, nsecs: u32) -> Vec<u8> {
    let mut out = secs.to_le_bytes().to_vec();
    out.extend(nsecs.to_le_bytes());
    out
}

impl Connection {
    pub fn new(id: u32, topic: &str) -> Self {
        Self {
            id,
            topic: topic.to_owned(),
            type_name: "std_msgs/String".to_owned(),
            definition: "string data\n".to_owned(),
        }
    }

    pub fn record(&self) -> Vec<u8> {
        let data: Vec<u8> = [
            field("topic", self.topic.as_bytes()),
            field("type", self.type_name.as_bytes()),
            field("md5sum", b"992ce8a1687cec8c8bd883ec73ca41d1"),
            field("message_definition", self.definition.as_bytes()),
        ]
        .concat();
        record(
            &[
                ("op", &[0x07]),
                ("conn", &self.id.to_le_bytes()),
                ("topic", self.topic.as_bytes()),
            ],
            &data,
        )
    }
}

impl Sent {
    pub fn new(conn: u32, secs: u32, nsecs: u32, data: &[u8]) -> Self {
        Self {
            conn,
            secs,
            nsecs,
            data: data.to_vec(),
        }
    }

    pub fn record(&self) -> Vec<u8> {
        record(
            &[
                ("op", &[0x02]),
                ("conn", &self.conn.to_le_bytes()),
                ("time", &time(self.secs, self.nsecs)),
            ],
            &self.data,
        )
    }

    pub fn ns(&self) -> u64 {
        u64::from(self.secs) * 1_000_000_000 + u64::from(self.nsecs)
    }
}

/// Compresses `plain` as a bag names it.
pub fn compress(compression: &str, plain: &[u8]) -> Vec<u8> {
    match compression {
        "none" => plain.to_vec(),
        "bz2" => {
            let mut encoder =
                bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::default());
            encoder.write_all(plain).expect("written");
            encoder.finish().expect("finished")
        }
        "lz4" => {
            let mut encoder = lz4::EncoderBuilder::new()
                .build(Vec::new())
                .expect("encoder");
            encoder.write_all(plain).expect("written");
            let (out, finished) = encoder.finish();
            finished.expect("finished");
            out
        }
        // Anything else is stored as it is, under the name given.
        _ => plain.to_vec(),
    }
}

/// The bag's header record, padded to 4096 bytes as rosbag pads it.
pub fn bag_header(index_pos: u64, connections: u32, chunks: u32) -> Vec<u8> {
    let fields: Vec<u8> = [
        field("op", &[0x03]),
        field("index_pos", &index_pos.to_le_bytes()),
        field("conn_count", &connections.to_le_bytes()),
        field("chunk_count", &chunks.to_le_bytes()),
    ]
    .concat();
    let padding = 4096 - 4 - fields.len() - 4;
    let mut out = u32::try_from(fields.len())
        .expect("short")
        .to_le_bytes()
        .to_vec();
    out.extend(fields);
    out.extend(u32::try_from(padding).expect("short").to_le_bytes());
    out.extend(vec![b' '; padding]);
    out
}

impl Bag {
    pub fn write(&self) -> Written {
        let mut body = Vec::new();
        let start = 13 + 4096;
        let mut chunk_positions = Vec::new();
        let mut infos = Vec::new();
        let mut described = std::collections::BTreeSet::new();
        for chunk in &self.chunks {
            let pos = start + body.len();
            chunk_positions.push(pos);
            let mut plain = Vec::new();
            let mut counts = std::collections::BTreeMap::new();
            for sent in chunk {
                if described.insert(sent.conn) {
                    let connection = self
                        .connections
                        .iter()
                        .find(|c| c.id == sent.conn)
                        .expect("a described connection");
                    plain.extend(connection.record());
                }
                plain.extend(sent.record());
                *counts.entry(sent.conn).or_insert(0u32) += 1;
            }
            let stored = compress(self.compression, &plain);
            body.extend(record(
                &[
                    ("op", &[0x05]),
                    ("compression", self.compression.as_bytes()),
                    (
                        "size",
                        &u32::try_from(plain.len()).expect("short").to_le_bytes(),
                    ),
                ],
                &stored,
            ));
            let first = chunk.iter().map(Sent::ns).min().unwrap_or(0);
            let last = chunk.iter().map(Sent::ns).max().unwrap_or(0);
            let data: Vec<u8> = counts
                .iter()
                .flat_map(|(conn, count)| [conn.to_le_bytes(), count.to_le_bytes()].concat())
                .collect();
            let as_time = |ns: u64| {
                time(
                    u32::try_from(ns / 1_000_000_000).expect("fits"),
                    u32::try_from(ns % 1_000_000_000).expect("fits"),
                )
            };
            infos.push(record(
                &[
                    ("op", &[0x06]),
                    ("ver", &1u32.to_le_bytes()),
                    (
                        "chunk_pos",
                        &u64::try_from(pos).expect("fits").to_le_bytes(),
                    ),
                    ("start_time", &as_time(first)),
                    ("end_time", &as_time(last)),
                    (
                        "count",
                        &u32::try_from(counts.len()).expect("fits").to_le_bytes(),
                    ),
                ],
                &data,
            ));
        }
        let index_pos = start + body.len();
        for connection in &self.connections {
            body.extend(connection.record());
        }
        for info in infos {
            body.extend(info);
        }
        let mut bytes = b"#ROSBAG V2.0\n".to_vec();
        bytes.extend(bag_header(
            u64::try_from(index_pos).expect("fits"),
            u32::try_from(self.connections.len()).expect("fits"),
            u32::try_from(self.chunks.len()).expect("fits"),
        ));
        bytes.extend(body);
        Written {
            bytes,
            index_pos,
            chunk_positions,
        }
    }
}

/// Two topics over two chunks, stored as `compression` names.
pub fn two_chunks(compression: &'static str) -> Bag {
    Bag {
        compression,
        connections: vec![Connection::new(0, "/a"), Connection::new(1, "/b")],
        chunks: vec![
            vec![Sent::new(0, 1, 0, b"a1"), Sent::new(1, 1, 5, b"b1")],
            vec![Sent::new(0, 2, 0, b"a2"), Sent::new(1, 3, 0, b"b2")],
        ],
    }
}
