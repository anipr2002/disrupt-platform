//! The Audio panel: a topic's `foxglove.RawAudio` or `foxglove.CompressedAudio` (or
//! their `foxglove_msgs` forms) as 16-bit samples, handed on for the panel to play as they
//! come, and its waveform over the panel's window, thinned to one smallest and largest
//! sample per pixel.
//!
//! **Kept from messages.** Each message's samples, decoded from the formats Foxglove's
//! panel reads: in `RawAudio`, `pcm-s16` (little-endian, interleaved), `g711-alaw` and
//! `g711-ulaw` (ITU-T G.711, expanded to 16 bits); in `CompressedAudio`, `opus`,
//! `mp4a.40.2` (AAC in ADTS frames) and G.726 at each rate and packing, through
//! `disrupt-audio`, one stream a topic, whose rate and channels the bitstream gives.
//! Each topic keeps its newest [`KEEP_NS`] of audio, timed by each message's log time. A
//! message in another format, or one whose bytes do not fill whole frames, is counted
//! and its reason kept. A restart forgets everything, decoders' state too, and starts the
//! counting over, so a seek never plays audio from before it.
//!
//! **Asked** `{"topic":"/mic","after":"41","width":600,"windowSeconds":5}`, it waits up
//! to [`CHANGE_WAIT`] for audio newer than `after`, then answers with the chunks that
//! came since `after` (none when `after` is null: a panel just opened plays what comes
//! from now on, not the past), and the waveform of the window ending at the newest
//! sample. Laid out so, little endian, every part on a four-byte boundary:
//!
//! ```text
//!      0  4  magic        "DAU1"
//!      4  4  JSON length  n
//!      8  n  JSON         UTF-8, zeros to four
//!         4  chunks       c
//!            each         u64 log time (ns), u32 sample rate, u32 channels,
//!                         u32 frames f, i16 × f × channels interleaved, zeros to four
//!         4  columns      w
//!            f32 × 2w     each column's smallest and largest sample, of every
//!                         channel, scaled to −1…1; NaN where the window holds none
//! ```
//!
//! The JSON says `seq` (later answers larger), `restarts`, `sampleRate` and `channels`
//! of the newest chunk (null before any), `messages`, `windowEndNs` (a string, the end
//! of the newest chunk) and `problems`.

use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use disrupt_audio::{Format, Stream};
use disrupt_decode::Value;
use serde::Deserialize;
use serde_json::json;

use crate::problems::{Kind, Level, Problem};

use super::{Answer, Asked, Context, Message, Processor, Restart};

/// The longest a request waits for newer audio.
pub const CHANGE_WAIT: Duration = Duration::from_secs(1);
/// How much audio each topic keeps for its waveform: Foxglove's longest window and more.
const KEEP_NS: u64 = 60_000_000_000;
/// The most columns a waveform is asked for.
const MOST_COLUMNS: usize = 8192;
/// The first four bytes of an answer.
const MAGIC: &[u8; 4] = b"DAU1";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether a schema is raw audio.
pub(crate) fn is_raw_audio(schema: &str) -> bool {
    matches!(
        schema,
        "foxglove.RawAudio"
            | "foxglove::RawAudio"
            | "foxglove_msgs/RawAudio"
            | "foxglove_msgs/msg/RawAudio"
    )
}

/// Whether a schema is compressed audio.
pub(crate) fn is_compressed_audio(schema: &str) -> bool {
    matches!(
        schema,
        "foxglove.CompressedAudio"
            | "foxglove::CompressedAudio"
            | "foxglove_msgs/CompressedAudio"
            | "foxglove_msgs/msg/CompressedAudio"
    )
}

/// G.711 A-law, one byte to a 16-bit sample, as ITU-T G.711 expands it.
pub(crate) fn alaw(byte: u8) -> i16 {
    let a = byte ^ 0x55;
    let exponent = (a >> 4) & 0x07;
    let mantissa = i32::from(a & 0x0f);
    let magnitude = if exponent == 0 {
        (mantissa << 4) + 8
    } else {
        ((mantissa << 4) + 0x108) << (exponent - 1)
    };
    // Sign bit set is positive in A-law.
    let value = if a & 0x80 != 0 { magnitude } else { -magnitude };
    i16::try_from(value).unwrap_or(0)
}

/// G.711 μ-law, one byte to a 16-bit sample, as ITU-T G.711 expands it.
pub(crate) fn ulaw(byte: u8) -> i16 {
    let u = !byte;
    let exponent = (u >> 4) & 0x07;
    let mantissa = i32::from(u & 0x0f);
    let magnitude = (((mantissa << 3) + 0x84) << exponent) - 0x84;
    let value = if u & 0x80 != 0 { -magnitude } else { magnitude };
    i16::try_from(value).unwrap_or(0)
}

/// One message's audio.
#[derive(Debug, Clone, PartialEq)]
struct Chunk {
    seq: u64,
    log_time: u64,
    sample_rate: u32,
    channels: u32,
    /// Interleaved.
    samples: Arc<[i16]>,
}

impl Chunk {
    fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1) as usize
    }

    fn end(&self) -> u64 {
        self.log_time
            + (self.frames() as u64).saturating_mul(1_000_000_000)
                / u64::from(self.sample_rate.max(1))
    }
}

/// A message's text field.
fn text<'a>(message: &'a Value, name: &str) -> Result<&'a str, String> {
    match message.get(name) {
        Some(Value::String(s)) => Ok(s.as_str()),
        _ => Err(format!("`{name}` is missing")),
    }
}

/// A message's `data`: bytes, or in JSON with no schema to say so, an array of numbers.
fn data_of(message: &Value) -> Result<Cow<'_, [u8]>, String> {
    match message.get("data") {
        Some(Value::Bytes(b)) => Ok(Cow::Borrowed(b)),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| {
                v.as_f64()
                    .filter(|n| (0.0..=255.0).contains(n))
                    .map(|n| n as u8)
            })
            .collect::<Option<Vec<u8>>>()
            .map(Cow::Owned)
            .ok_or_else(|| "`data` holds something that is not a byte".into()),
        _ => Err("`data` is not bytes".into()),
    }
}

/// A compressed message's samples, through the topic's stream, made anew when the
/// format changes; or why it has none.
fn decode_compressed(
    message: &Value,
    stream: &mut Option<(String, Stream)>,
) -> Result<(u32, u32, Vec<i16>), String> {
    let format = text(message, "format")?;
    let data = data_of(message)?;
    if stream.as_ref().is_none_or(|(had, _)| had != format) {
        let made = Format::parse(format)
            .and_then(Stream::new)
            .ok_or_else(|| format!("the format \"{format}\" is not played"))?;
        *stream = Some((format.to_string(), made));
    }
    let Some((_, stream)) = stream.as_mut() else {
        return Err("no decoder".into());
    };
    let decoded = stream.decode(&data).map_err(|e| e.to_string())?;
    Ok((decoded.sample_rate, decoded.channels, decoded.samples))
}

/// A raw message's samples, or why it has none.
fn decode(message: &Value) -> Result<(u32, u32, Vec<i16>), String> {
    let text = |name: &str| text(message, name);
    let whole = |name: &str| -> Result<u32, String> {
        message
            .get(name)
            .and_then(Value::as_f64)
            .filter(|v| v.fract() == 0.0 && *v >= 0.0 && *v <= f64::from(u32::MAX))
            .map(|v| v as u32)
            .ok_or_else(|| format!("`{name}` is not a whole number"))
    };
    let format = text("format")?;
    let sample_rate = whole("sample_rate")?;
    let channels = whole("number_of_channels")?;
    if sample_rate == 0 || channels == 0 {
        return Err(format!(
            "{sample_rate} Hz and {channels} channels cannot be played"
        ));
    }
    let data = data_of(message)?;
    let samples: Vec<i16> = match format {
        "pcm-s16" => {
            if !data.len().is_multiple_of(2) {
                return Err(format!("{} bytes are not whole 16-bit samples", data.len()));
            }
            data.as_chunks::<2>()
                .0
                .iter()
                .map(|b| i16::from_le_bytes(*b))
                .collect()
        }
        "g711-alaw" => data.iter().map(|b| alaw(*b)).collect(),
        "g711-ulaw" => data.iter().map(|b| ulaw(*b)).collect(),
        other => return Err(format!("the format \"{other}\" is not played yet")),
    };
    if !samples.len().is_multiple_of(channels as usize) {
        return Err(format!(
            "{} samples are not whole frames of {channels} channels",
            samples.len()
        ));
    }
    Ok((sample_rate, channels, samples))
}

#[derive(Default)]
struct TopicAudio {
    chunks: VecDeque<Chunk>,
    /// The decoder of a topic of compressed audio, with the format it reads.
    stream: Option<(String, Stream)>,
    messages: u64,
    failures: u64,
    last_failure: Option<String>,
}

#[derive(Default)]
struct State {
    seq: u64,
    restarts: u64,
    topics: HashMap<Arc<str>, TopicAudio>,
}

/// The Audio panel's processor.
pub(crate) struct Audio {
    state: Mutex<State>,
    changed: Condvar,
}

pub(crate) fn make(_: &Context) -> Arc<dyn Processor> {
    Arc::new(Audio {
        state: Mutex::new(State::default()),
        changed: Condvar::new(),
    })
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Question {
    topic: String,
    after: Option<String>,
    width: Option<usize>,
    window_seconds: Option<f64>,
}

/// Each column's smallest and largest sample over `from..to`, of every channel, scaled to
/// −1…1, NaN where none falls.
fn waveform(chunks: &VecDeque<Chunk>, from: u64, to: u64, columns: usize) -> Vec<f32> {
    let mut out = vec![f32::NAN; columns * 2];
    if columns == 0 || to <= from {
        return out;
    }
    let span = (to - from) as f64;
    for chunk in chunks {
        if chunk.end() <= from || chunk.log_time >= to {
            continue;
        }
        let channels = chunk.channels.max(1) as usize;
        let step = 1e9 / f64::from(chunk.sample_rate.max(1));
        for (i, frame) in chunk.samples.chunks_exact(channels).enumerate() {
            let t = chunk.log_time as f64 + i as f64 * step;
            if t < from as f64 || t >= to as f64 {
                continue;
            }
            let column = (((t - from as f64) / span) * columns as f64) as usize;
            let column = column.min(columns - 1);
            for sample in frame {
                let v = f32::from(*sample) / 32768.0;
                let (lo, hi) = (column * 2, column * 2 + 1);
                if out[lo].is_nan() || v < out[lo] {
                    out[lo] = v;
                }
                if out[hi].is_nan() || v > out[hi] {
                    out[hi] = v;
                }
            }
        }
    }
    out
}

impl Audio {
    fn wait_for_change(&self, topic: &str, after: Option<u64>) {
        let Some(after) = after else { return };
        let deadline = Instant::now() + CHANGE_WAIT;
        let mut state = lock(&self.state);
        let restarts = state.restarts;
        let newest = |state: &State| {
            state
                .topics
                .get(topic)
                .and_then(|t| t.chunks.back())
                .map_or(0, |c| c.seq)
        };
        while newest(&state) <= after && state.restarts == restarts {
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                return;
            };
            state = self
                .changed
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

impl Processor for Audio {
    fn take(&self, messages: &[Message]) {
        let mut state = lock(&self.state);
        let mut any = false;
        for message in messages {
            let compressed = is_compressed_audio(&message.topic.schema);
            if !compressed && !is_raw_audio(&message.topic.schema) {
                continue;
            }
            any = true;
            state.seq += 1;
            let seq = state.seq;
            let topic = state
                .topics
                .entry(Arc::clone(&message.topic.name))
                .or_default();
            let read = message
                .topic
                .decoder
                .as_ref()
                .map_err(Clone::clone)
                .and_then(|d| d.decode(&message.data).map_err(|e| e.to_string()))
                .and_then(|v| {
                    if compressed {
                        decode_compressed(&v, &mut topic.stream)
                    } else {
                        decode(&v)
                    }
                });
            topic.messages += 1;
            match read {
                Ok((sample_rate, channels, samples)) => {
                    topic.chunks.push_back(Chunk {
                        seq,
                        log_time: message.log_time,
                        sample_rate,
                        channels,
                        samples: samples.into(),
                    });
                    let newest = message.log_time;
                    while topic
                        .chunks
                        .front()
                        .is_some_and(|c| newest.saturating_sub(c.end()) > KEEP_NS)
                    {
                        topic.chunks.pop_front();
                    }
                }
                Err(why) => {
                    topic.failures += 1;
                    topic.last_failure = Some(why);
                }
            }
        }
        drop(state);
        if any {
            self.changed.notify_all();
        }
    }

    fn restart(&self, _: &Restart) {
        let mut state = lock(&self.state);
        state.topics.clear();
        state.restarts += 1;
        state.seq += 1;
        drop(state);
        self.changed.notify_all();
    }

    fn ask(&self, asked: &Asked<'_>) -> Result<Answer, String> {
        let question: Question = serde_json::from_value(asked.body.clone())
            .map_err(|error| format!("malformed question: {error}"))?;
        let after = question
            .after
            .as_deref()
            .map(str::parse::<u64>)
            .transpose()
            .map_err(|_| "after must be a whole number in a string".to_string())?;
        self.wait_for_change(&question.topic, after);
        let columns = question.width.unwrap_or(0).min(MOST_COLUMNS);
        let window_ns = question
            .window_seconds
            .filter(|s| s.is_finite() && *s > 0.0)
            .map_or(5_000_000_000, |s| (s.min(60.0) * 1e9) as u64);

        let state = lock(&self.state);
        let audio = state.topics.get(question.topic.as_str());
        let newest = audio.and_then(|a| a.chunks.back());
        let end = newest.map_or(0, Chunk::end);
        let sent: Vec<&Chunk> = match (after, audio) {
            (Some(after), Some(audio)) => audio.chunks.iter().filter(|c| c.seq > after).collect(),
            _ => Vec::new(),
        };
        let wave = audio.map_or_else(
            || vec![f32::NAN; columns * 2],
            |a| waveform(&a.chunks, end.saturating_sub(window_ns), end, columns),
        );
        let mut problems = Vec::new();
        if let Some(audio) = audio
            && let Some(why) = &audio.last_failure
        {
            problems.push(format!(
                "{} {} could not be played: {why}",
                audio.failures,
                if audio.failures == 1 {
                    "message"
                } else {
                    "messages"
                }
            ));
        }
        let head = json!({
            "seq": state.seq.to_string(),
            "restarts": state.restarts,
            "sampleRate": newest.map(|c| c.sample_rate),
            "channels": newest.map(|c| c.channels),
            "messages": audio.map_or(0, |a| a.messages),
            "windowEndNs": end.to_string(),
            "problems": problems,
        });
        let head = serde_json::to_vec(&head).map_err(|e| e.to_string())?;
        let mut out = Vec::with_capacity(
            16 + head.len()
                + sent.iter().map(|c| c.samples.len() * 2 + 24).sum::<usize>()
                + wave.len() * 4,
        );
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&u32::try_from(head.len()).unwrap_or(u32::MAX).to_le_bytes());
        out.extend_from_slice(&head);
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
        out.extend_from_slice(&u32::try_from(sent.len()).unwrap_or(u32::MAX).to_le_bytes());
        for chunk in sent {
            out.extend_from_slice(&chunk.log_time.to_le_bytes());
            out.extend_from_slice(&chunk.sample_rate.to_le_bytes());
            out.extend_from_slice(&chunk.channels.to_le_bytes());
            out.extend_from_slice(
                &u32::try_from(chunk.frames())
                    .unwrap_or(u32::MAX)
                    .to_le_bytes(),
            );
            for sample in chunk.samples.iter() {
                out.extend_from_slice(&sample.to_le_bytes());
            }
            while !out.len().is_multiple_of(4) {
                out.push(0);
            }
        }
        out.extend_from_slice(&u32::try_from(columns).unwrap_or(u32::MAX).to_le_bytes());
        for v in wave {
            out.extend_from_slice(&v.to_le_bytes());
        }
        Ok(Answer::Binary(out))
    }

    fn problems(&self) -> Vec<Problem> {
        let state = lock(&self.state);
        let mut failed: Vec<(&Arc<str>, &TopicAudio)> = state
            .topics
            .iter()
            .filter(|(_, t)| t.failures > 0)
            .collect();
        failed.sort_by(|a, b| a.0.cmp(b.0));
        failed
            .into_iter()
            .map(|(topic, t)| Problem {
                level: Level::Error,
                kind: Kind::Decoding,
                topic: Some(topic.to_string()),
                message: format!(
                    "{} {} on `{topic}` could not be played: {}",
                    t.failures,
                    if t.failures == 1 {
                        "message"
                    } else {
                        "messages"
                    },
                    t.last_failure.as_deref().unwrap_or("no reason given")
                ),
                count: Some(t.failures),
                from_ns: None,
                until_ns: None,
                action: None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::processor::Why;
    use crate::testing;
    use serde_json::Value as Json;

    fn topic() -> Arc<crate::topic::Topic> {
        testing::json_topic("/mic", "foxglove.RawAudio")
    }

    /// A message of `samples` at 8 kHz, mono, as `format` lays them out.
    fn audio(log_time: u64, format: &str, data: &[u8]) -> Message {
        let message = json!({
            "timestamp": {"sec": 0, "nsec": 0},
            "data": data,
            "format": format,
            "sample_rate": 8000,
            "number_of_channels": 1,
        });
        testing::message(&topic(), log_time, message.to_string().into_bytes())
    }

    fn pcm(samples: &[i16]) -> Vec<u8> {
        samples.iter().flat_map(|s| s.to_le_bytes()).collect()
    }

    /// An answer read back as `DAU1` lays it out.
    struct Read {
        head: Json,
        chunks: Vec<(u64, u32, u32, Vec<i16>)>,
        wave: Vec<f32>,
    }

    fn read(bytes: &[u8]) -> Read {
        assert_eq!(&bytes[..4], MAGIC);
        let u32_at = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4"));
        let n = u32_at(4) as usize;
        let head: Json = serde_json::from_slice(&bytes[8..8 + n]).expect("JSON");
        let mut at = (8 + n).next_multiple_of(4);
        let count = u32_at(at);
        at += 4;
        let mut chunks = Vec::new();
        for _ in 0..count {
            let log_time = u64::from_le_bytes(bytes[at..at + 8].try_into().expect("8"));
            let rate = u32_at(at + 8);
            let channels = u32_at(at + 12);
            let frames = u32_at(at + 16) as usize;
            at += 20;
            let samples = (0..frames * channels as usize)
                .map(|i| i16::from_le_bytes([bytes[at + i * 2], bytes[at + i * 2 + 1]]))
                .collect();
            at = (at + frames * channels as usize * 2).next_multiple_of(4);
            chunks.push((log_time, rate, channels, samples));
        }
        let columns = u32_at(at) as usize;
        at += 4;
        let wave = (0..columns * 2)
            .map(|i| f32::from_le_bytes(bytes[at + i * 4..at + i * 4 + 4].try_into().expect("4")))
            .collect();
        Read { head, chunks, wave }
    }

    #[test]
    fn alaw_should_expand_as_g711_does() {
        // ITU-T G.711's table: 0xD5 is the smallest positive step, 0x55 its negative,
        // 0xAA and 0x2A the largest.
        assert_eq!(alaw(0xd5), 8);
        assert_eq!(alaw(0x55), -8);
        assert_eq!(alaw(0xaa), 32256);
        assert_eq!(alaw(0x2a), -32256);
    }

    #[test]
    fn ulaw_should_expand_as_g711_does() {
        assert_eq!(ulaw(0xff), 0);
        assert_eq!(ulaw(0x7f), 0);
        assert_eq!(ulaw(0x80), 32124);
        assert_eq!(ulaw(0x00), -32124);
        assert_eq!(ulaw(0xfe), 8);
    }

    #[test]
    fn first_answer_should_send_no_past_audio_only_where_it_is() {
        let audio_processor = make(&testing::context(&testing::feed()));
        audio_processor.take(&[audio(1_000_000_000, "pcm-s16", &pcm(&[100; 8]))]);

        let first = read(&testing::ask_binary(
            &*audio_processor,
            json!({"topic": "/mic"}),
        ));

        assert!(first.chunks.is_empty());
        assert_eq!(first.head["sampleRate"], 8000);
        assert_eq!(first.head["messages"], 1);
        assert_eq!(first.head["windowEndNs"], "1001000000");
    }

    #[test]
    fn later_answers_should_send_each_chunk_once_with_its_samples() {
        let audio_processor = make(&testing::context(&testing::feed()));
        audio_processor.take(&[audio(1_000_000_000, "pcm-s16", &pcm(&[1, 2]))]);
        let first = read(&testing::ask_binary(
            &*audio_processor,
            json!({"topic": "/mic"}),
        ));
        let seq = first.head["seq"].as_str().expect("seq").to_string();

        audio_processor.take(&[audio(2_000_000_000, "pcm-s16", &pcm(&[3, -4, 5]))]);
        let next = read(&testing::ask_binary(
            &*audio_processor,
            json!({"topic": "/mic", "after": seq}),
        ));

        assert_eq!(next.chunks, vec![(2_000_000_000, 8000, 1, vec![3, -4, 5])]);
    }

    #[test]
    fn g711_messages_should_be_sent_as_16_bit_samples() {
        let audio_processor = make(&testing::context(&testing::feed()));
        let first = read(&testing::ask_binary(
            &*audio_processor,
            json!({"topic": "/mic"}),
        ));
        let seq = first.head["seq"].as_str().expect("seq").to_string();
        audio_processor.take(&[
            audio(1, "g711-alaw", &[0xd5, 0x2a]),
            audio(2, "g711-ulaw", &[0x80]),
        ]);

        let next = read(&testing::ask_binary(
            &*audio_processor,
            json!({"topic": "/mic", "after": seq}),
        ));

        assert_eq!(next.chunks[0].3, vec![8, -32256]);
        assert_eq!(next.chunks[1].3, vec![32124]);
    }

    #[test]
    fn waveform_should_keep_each_columns_smallest_and_largest_sample() {
        let audio_processor = make(&testing::context(&testing::feed()));
        // A second at 8 kHz: the first half at +0.5, the second half at −0.25.
        let mut samples = vec![16384i16; 4000];
        samples.extend(vec![-8192i16; 4000]);
        audio_processor.take(&[audio(0, "pcm-s16", &pcm(&samples))]);

        let answer = read(&testing::ask_binary(
            &*audio_processor,
            json!({"topic": "/mic", "width": 2, "windowSeconds": 1}),
        ));

        assert_eq!(answer.wave, vec![0.5, 0.5, -0.25, -0.25]);
    }

    #[test]
    fn waveform_should_be_empty_where_the_window_holds_no_audio() {
        let audio_processor = make(&testing::context(&testing::feed()));
        audio_processor.take(&[audio(9_000_000_000, "pcm-s16", &pcm(&[0; 8000]))]);

        let answer = read(&testing::ask_binary(
            &*audio_processor,
            json!({"topic": "/mic", "width": 4, "windowSeconds": 2}),
        ));

        assert!(answer.wave[0].is_nan() && answer.wave[1].is_nan());
        assert_eq!(answer.wave[6..], [0.0, 0.0]);
    }

    #[test]
    fn format_not_read_should_be_a_problem_with_its_name() {
        let audio_processor = make(&testing::context(&testing::feed()));
        audio_processor.take(&[audio(1, "opus", &[1, 2, 3])]);

        let answer = read(&testing::ask_binary(
            &*audio_processor,
            json!({"topic": "/mic"}),
        ));

        assert_eq!(
            answer.head["problems"],
            json!(["1 message could not be played: the format \"opus\" is not played yet"])
        );
        assert_eq!(audio_processor.problems().len(), 1);
    }

    fn compressed_topic() -> Arc<crate::topic::Topic> {
        testing::json_topic("/voice", "foxglove.CompressedAudio")
    }

    /// A `foxglove.CompressedAudio` message, with no rate or channels: its bitstream says.
    fn compressed(log_time: u64, format: &str, data: &[u8]) -> Message {
        let message = json!({
            "timestamp": {"sec": 0, "nsec": 0},
            "data": data,
            "format": format,
        });
        testing::message(
            &compressed_topic(),
            log_time,
            message.to_string().into_bytes(),
        )
    }

    /// The chunks sent for `messages` of `/voice`, after an answer that started the panel.
    fn chunks_of(messages: &[Message]) -> Read {
        let audio_processor = make(&testing::context(&testing::feed()));
        let first = read(&testing::ask_binary(
            &*audio_processor,
            json!({"topic": "/voice"}),
        ));
        audio_processor.take(messages);
        read(&testing::ask_binary(
            &*audio_processor,
            json!({"topic": "/voice", "after": first.head["seq"]}),
        ))
    }

    /// The first `count` packets of one of `disrupt-audio`'s Opus fixtures.
    fn opus_packets(name: &str, count: usize) -> Vec<Vec<u8>> {
        let path = format!(
            "{}/../audio/fixtures/opus-{name}.packets",
            env!("CARGO_MANIFEST_DIR")
        );
        let bytes = std::fs::read(&path).expect("the fixture");
        let mut out = Vec::new();
        let mut at = 0;
        while out.len() < count {
            let len = u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4")) as usize;
            out.push(bytes[at + 4..at + 4 + len].to_vec());
            at += 4 + len;
        }
        out
    }

    #[test]
    fn opus_messages_should_be_sent_as_48_khz_samples_in_the_packets_channels() {
        let packets = opus_packets("stereo", 3);
        let messages: Vec<Message> = packets
            .iter()
            .enumerate()
            .map(|(i, p)| compressed(1_000_000_000 + i as u64 * 20_000_000, "opus", p))
            .collect();

        let answer = chunks_of(&messages);

        assert_eq!(answer.chunks.len(), 3);
        for (_, rate, channels, samples) in &answer.chunks {
            assert_eq!((*rate, *channels), (48_000, 2));
            // 20 ms a packet.
            assert_eq!(samples.len(), 960 * 2);
        }
        assert_eq!(answer.head["sampleRate"], 48_000);
        assert_eq!(answer.head["problems"], json!([]));
    }

    #[test]
    fn g726_messages_should_carry_the_decoders_state_from_one_to_the_next() {
        // The same codewords decoded in one message and in two: the same samples.
        let codes: Vec<u8> = (0..16).map(|i| (i * 37 % 256) as u8).collect();
        let whole = chunks_of(&[compressed(1, "g726-32", &codes)]);
        let split = chunks_of(&[
            compressed(1, "g726-32", &codes[..8]),
            compressed(2, "g726-32", &codes[8..]),
        ]);

        let joined: Vec<i16> = split.chunks.iter().flat_map(|c| c.3.clone()).collect();
        assert_eq!(whole.chunks[0].3, joined);
        assert_eq!(whole.chunks[0].3.len(), 32);
        assert_eq!((whole.chunks[0].1, whole.chunks[0].2), (8_000, 1));
    }

    #[test]
    fn compressed_format_not_named_by_foxglove_should_be_a_problem_with_its_name() {
        let answer = chunks_of(&[compressed(1, "mp3", &[1, 2, 3])]);

        assert!(answer.chunks.is_empty());
        assert_eq!(
            answer.head["problems"],
            json!(["1 message could not be played: the format \"mp3\" is not played"])
        );
    }

    #[test]
    fn compressed_bytes_the_decoder_refuses_should_be_a_problem_and_the_rest_played() {
        let packets = opus_packets("mono", 1);
        let answer = chunks_of(&[
            compressed(1, "mp4a.40.2", &[1, 2, 3, 4, 5, 6, 7, 8]),
            compressed(2, "opus", &packets[0]),
        ]);

        assert_eq!(answer.chunks.len(), 1);
        assert_eq!(answer.chunks[0].2, 1);
        let problems = answer.head["problems"].as_array().expect("problems");
        assert_eq!(problems.len(), 1);
        assert!(
            problems[0]
                .as_str()
                .is_some_and(|p| p.starts_with("1 message could not be played: the AAC frame")),
            "{problems:?}"
        );
    }

    #[test]
    fn restart_should_forget_the_audio_so_a_seek_plays_nothing_from_before() {
        let audio_processor = make(&testing::context(&testing::feed()));
        audio_processor.take(&[audio(1, "pcm-s16", &pcm(&[7; 4]))]);
        let first = read(&testing::ask_binary(
            &*audio_processor,
            json!({"topic": "/mic"}),
        ));

        audio_processor.restart(&Restart {
            why: Why::Seek,
            at_ns: Some(0),
            epoch: 2,
        });
        let after = read(&testing::ask_binary(
            &*audio_processor,
            json!({"topic": "/mic", "after": first.head["seq"]}),
        ));

        assert!(after.chunks.is_empty());
        assert_eq!(after.head["messages"], 0);
        assert_eq!(after.head["restarts"], 1);
    }

    /// An answer with two chunks and a waveform, which the desktop app's reader is tested
    /// against; after a deliberate change, `UPDATE_FIXTURES=1 cargo test -p disrupt-live
    /// fixture`.
    #[test]
    fn answer_should_match_the_fixture_shared_with_the_reader() {
        let audio_processor = make(&testing::context(&testing::feed()));
        let first = read(&testing::ask_binary(
            &*audio_processor,
            json!({"topic": "/mic"}),
        ));
        audio_processor.take(&[
            audio(1_000_000_000, "pcm-s16", &pcm(&[1000, -1000, 3])),
            audio(1_000_375_000, "pcm-s16", &pcm(&[16384, -16384])),
        ]);

        let bytes = testing::ask_binary(
            &*audio_processor,
            json!({"topic": "/mic", "after": first.head["seq"], "width": 2, "windowSeconds": 0.000625}),
        );

        testing::fixture("answers/audio.bin", &bytes);
    }
}
