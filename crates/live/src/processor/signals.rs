//! Signals: what a panel draws of the engine's signals, sized to what it shows, so a
//! panel that plots (Plot, and later State Transitions) needs only its own processors and
//! never the data link itself. The signals are those the `plot` processor reads paths
//! into; this answers frames and readings of them, as the data link's own `frame` and
//! `read` requests do.
//!
//! Asked `{"frame":{"signals":[3,4],"span_ns":10000000000,"buckets":600,"t1_ns":"…"}}`,
//! it answers with a frame of those signals, as bytes laid out as
//! [`disrupt_engine::wire`] says (its request id 0): at most one min/max pair per bucket,
//! over the `span_ns` before `t1_ns`, or before the newest sample of those signals when
//! `t1_ns` is left out. Asked `{"read":{"signals":[3],"t0_ns":"…","t1_ns":"…"}}`, it
//! answers `{"readings":[{"signal","at_start","at_end","summary"}]}`, as the data link's
//! `read` does, at full precision.

use std::sync::Arc;

use disrupt_engine::{Engine, Query, SignalId, Window, wire};
use serde::Deserialize;
use serde_json::{Value as Json, json};

use super::{Answer, Asked, Context, Processor};

/// The signals' processor.
pub(crate) struct Signals {
    engine: Arc<Engine>,
}

pub(crate) fn make(context: &Context) -> Arc<dyn Processor> {
    Arc::new(Signals {
        engine: Arc::clone(&context.engine),
    })
}

#[derive(Deserialize)]
struct FrameQuestion {
    signals: Vec<u32>,
    span_ns: i64,
    buckets: u32,
    #[serde(default)]
    t1_ns: Option<String>,
}

#[derive(Deserialize)]
struct ReadQuestion {
    signals: Vec<u32>,
    t0_ns: String,
    t1_ns: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Question {
    Frame { frame: FrameQuestion },
    Read { read: ReadQuestion },
}

fn nanoseconds(text: &str, name: &str) -> Result<i64, String> {
    text.parse::<i64>()
        .map_err(|_| format!("{name} must be a whole number in a string"))
}

fn sample(sample: Option<disrupt_engine::Sample>) -> Json {
    match sample {
        Some(sample) => json!({ "t_ns": sample.t_ns.to_string(), "value": sample.value }),
        None => Json::Null,
    }
}

impl Processor for Signals {
    fn take(&self, _: &[super::Message]) {}

    fn ask(&self, asked: &Asked<'_>) -> Result<Answer, String> {
        let question: Question = serde_json::from_value(asked.body.clone()).map_err(|_| {
            "ask for {\"frame\":{\"signals\",\"span_ns\",\"buckets\"}} or {\"read\":{\"signals\",\"t0_ns\",\"t1_ns\"}}"
                .to_string()
        })?;
        match question {
            Question::Frame { frame } => {
                if frame.span_ns <= 0 {
                    return Err("span_ns must be more than 0".to_string());
                }
                let window = match frame.t1_ns.as_deref() {
                    Some(t1) => {
                        let t1_ns = nanoseconds(t1, "t1_ns")?;
                        Window::Range {
                            t0_ns: t1_ns.saturating_sub(frame.span_ns),
                            t1_ns,
                        }
                    }
                    None => Window::Latest {
                        span_ns: frame.span_ns,
                    },
                };
                let query = Query {
                    signals: frame.signals.into_iter().map(SignalId).collect(),
                    window,
                    buckets: frame.buckets,
                };
                let shown = self.engine.query(&query).map_err(|e| e.to_string())?;
                Ok(Answer::Binary(wire::encode_frame(0, &shown)))
            }
            Question::Read { read } => {
                let t0_ns = nanoseconds(&read.t0_ns, "t0_ns")?;
                let t1_ns = nanoseconds(&read.t1_ns, "t1_ns")?;
                let signals: Vec<SignalId> = read.signals.into_iter().map(SignalId).collect();
                let readings = self
                    .engine
                    .read(&signals, t0_ns, t1_ns)
                    .map_err(|e| e.to_string())?;
                let readings: Vec<Json> = readings
                    .into_iter()
                    .map(|reading| {
                        json!({
                            "signal": reading.id.0,
                            "at_start": sample(reading.at_start),
                            "at_end": sample(reading.at_end),
                            "summary": reading.summary.map(|s| json!({
                                "count": s.count,
                                "min": s.min,
                                "max": s.max,
                                "mean": s.mean,
                            })),
                        })
                    })
                    .collect();
                Ok(Answer::Json(json!({ "readings": readings })))
            }
        }
    }
}
