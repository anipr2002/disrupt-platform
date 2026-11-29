//! Writes small ULog files by hand, to try what PX4 never writes.

/// A ULog file being written: the header, then messages added in order.
#[derive(Debug, Clone)]
pub struct Ulog {
    pub bytes: Vec<u8>,
}

impl Default for Ulog {
    fn default() -> Self {
        let mut bytes = b"ULog\x01\x12\x35".to_vec();
        bytes.push(1);
        bytes.extend(0u64.to_le_bytes());
        Self { bytes }
    }
}

impl Ulog {
    /// A message of `kind` holding `body`.
    pub fn message(mut self, kind: u8, body: &[u8]) -> Self {
        self.bytes
            .extend(u16::try_from(body.len()).expect("short").to_le_bytes());
        self.bytes.push(kind);
        self.bytes.extend(body);
        self
    }

    /// The flag bits message, which must come first.
    pub fn flags(self, incompatible: [u8; 8], appended: [u64; 3]) -> Self {
        let mut body = vec![0; 8];
        body.extend(incompatible);
        for offset in appended {
            body.extend(offset.to_le_bytes());
        }
        self.message(b'B', &body)
    }

    pub fn format(self, text: &str) -> Self {
        self.message(b'F', text.as_bytes())
    }

    pub fn subscribe(self, multi: u8, id: u16, name: &str) -> Self {
        let mut body = vec![multi];
        body.extend(id.to_le_bytes());
        body.extend(name.as_bytes());
        self.message(b'A', &body)
    }

    /// A sample on subscription `id`: its time in microseconds, then `rest`.
    pub fn sample(self, id: u16, micros: u64, rest: &[u8]) -> Self {
        let mut body = id.to_le_bytes().to_vec();
        body.extend(micros.to_le_bytes());
        body.extend(rest);
        self.message(b'D', &body)
    }

    pub fn log(self, level: u8, micros: u64, text: &str) -> Self {
        let mut body = vec![level];
        body.extend(micros.to_le_bytes());
        body.extend(text.as_bytes());
        self.message(b'L', &body)
    }

    pub fn tagged(self, level: u8, tag: u16, micros: u64, text: &str) -> Self {
        let mut body = vec![level];
        body.extend(tag.to_le_bytes());
        body.extend(micros.to_le_bytes());
        body.extend(text.as_bytes());
        self.message(b'C', &body)
    }

    /// The length so far, where the next message would start.
    pub fn len(&self) -> u64 {
        self.bytes.len() as u64
    }
}
