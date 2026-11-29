//! MCAP records written by hand, for files no writer would make.

pub const MAGIC: &[u8] = b"\x89MCAP0\r\n";

fn string(s: &str) -> Vec<u8> {
    let mut out = u32::try_from(s.len())
        .expect("short")
        .to_le_bytes()
        .to_vec();
    out.extend(s.as_bytes());
    out
}

pub fn record(opcode: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![opcode];
    out.extend(u64::try_from(body.len()).expect("fits").to_le_bytes());
    out.extend(body);
    out
}

pub fn header() -> Vec<u8> {
    record(0x01, &[string(""), string("hand")].concat())
}

pub fn schema(id: u16, name: &str, encoding: &str, data: &[u8]) -> Vec<u8> {
    let mut body = id.to_le_bytes().to_vec();
    body.extend(string(name));
    body.extend(string(encoding));
    body.extend(u32::try_from(data.len()).expect("short").to_le_bytes());
    body.extend(data);
    record(0x03, &body)
}

pub fn channel(id: u16, schema_id: u16, topic: &str, encoding: &str) -> Vec<u8> {
    let mut body = id.to_le_bytes().to_vec();
    body.extend(schema_id.to_le_bytes());
    body.extend(string(topic));
    body.extend(string(encoding));
    // No metadata: a map of no bytes.
    body.extend(0u32.to_le_bytes());
    record(0x04, &body)
}

pub fn message(channel: u16, log_time: u64, publish_time: u64, data: &[u8]) -> Vec<u8> {
    let mut body = channel.to_le_bytes().to_vec();
    body.extend(0u32.to_le_bytes());
    body.extend(log_time.to_le_bytes());
    body.extend(publish_time.to_le_bytes());
    body.extend(data);
    record(0x05, &body)
}

/// A chunk of `records` stored as `compression` (`""` or `"zstd"`, or any other name for
/// bytes stored as they are under that name).
pub fn chunk(compression: &str, records: &[u8]) -> Vec<u8> {
    let stored = match compression {
        "zstd" => zstd::encode_all(records, 3).expect("compressed"),
        _ => records.to_vec(),
    };
    let mut body = 0u64.to_le_bytes().to_vec();
    body.extend(u64::MAX.to_le_bytes());
    body.extend(u64::try_from(records.len()).expect("fits").to_le_bytes());
    body.extend(0u32.to_le_bytes());
    body.extend(string(compression));
    body.extend(u64::try_from(stored.len()).expect("fits").to_le_bytes());
    body.extend(stored);
    record(0x06, &body)
}

/// A file of `records` after the magic and a header, cut off before any summary.
pub fn cut_off(records: &[Vec<u8>]) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    out.extend(header());
    for record in records {
        out.extend(record);
    }
    out
}
