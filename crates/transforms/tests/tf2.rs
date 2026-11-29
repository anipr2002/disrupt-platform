//! Replays the cases tf2 answered (`fixtures/tf2_cases.json`, made by
//! `fixtures/tf2_cases.py` with `tf2_ros.Buffer` in ROS 2 Jazzy) and checks every answer
//! here against tf2's: the same transform to 1e-9, the same stamp to the nanosecond, the
//! same exception, and for a time outside a history, the same times in its message, which
//! says which frame tf2 blamed.

use disrupt_transforms::{Buffer, Kind, LookupError, MAX_PER_FRAME, Transform, TransformStamped};
use serde_json::Value;

const S: f64 = 1e9;

fn cases() -> Value {
    let text = include_str!("../fixtures/tf2_cases.json");
    serde_json::from_str(text).unwrap_or(Value::Null)
}

fn numbers<const N: usize>(value: &Value) -> [f64; N] {
    let mut out = [f64::NAN; N];
    if let Some(items) = value.as_array() {
        for (o, v) in out.iter_mut().zip(items) {
            *o = v.as_f64().unwrap_or(f64::NAN);
        }
    }
    out
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

fn int(value: &Value, key: &str) -> i64 {
    value[key].as_i64().unwrap_or(i64::MIN)
}

/// The exception tf2 raises for this error, as the fixture names it.
fn kind(error: &LookupError) -> &'static str {
    match error {
        LookupError::Loop { .. } => "Loop",
        other => other.tf2_kind(),
    }
}

/// The times an extrapolation error's message gives, as tf2 prints them (`%.6f` seconds):
/// the time asked for, and the stamp that was there instead.
fn times(error: &LookupError) -> Option<(String, String)> {
    let show = |ns: i64| format!("{:.6}", ns as f64 / S);
    match error {
        LookupError::AfterHistory {
            requested, latest, ..
        } => Some((show(requested.0), show(latest.0))),
        LookupError::BeforeHistory {
            requested,
            earliest,
            ..
        } => Some((show(requested.0), show(earliest.0))),
        LookupError::OnlyOneStamp {
            requested, only, ..
        } => Some((show(requested.0), show(only.0))),
        _ => None,
    }
}

/// The two times in tf2's message: "... at time A, but only time B ...", "Requested time A
/// but the latest data is at time B", "Requested time A but the earliest data is at time B".
fn message_times(message: &str) -> Option<(String, String)> {
    let mut found = message.split("time ").skip(1).map(|rest| {
        rest.chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
            .collect::<String>()
    });
    Some((found.next()?, found.next()?))
}

fn same_turn(a: [f64; 4], b: [f64; 4]) -> bool {
    let close = |s: f64| a.iter().zip(b).all(|(x, y)| (x - s * y).abs() < 1e-9);
    close(1.0) || close(-1.0)
}

/// What differs between an answer here and tf2's, if anything.
fn compare(ours: Result<(Transform, i64), LookupError>, tf2: &Value) -> Option<String> {
    match (ours, tf2.get("error").and_then(Value::as_str)) {
        (Ok((t, stamp)), None) => {
            let (want_t, want_q) = (numbers::<3>(&tf2["t"]), numbers::<4>(&tf2["q"]));
            let near = t
                .translation
                .iter()
                .zip(want_t)
                .all(|(a, b)| (a - b).abs() < 1e-9);
            if !near || !same_turn(t.rotation, want_q) {
                return Some(format!("got {t:?}, tf2 gave {want_t:?} {want_q:?}"));
            }
            (stamp != int(tf2, "stamp"))
                .then(|| format!("stamped {stamp}, tf2 stamped {}", int(tf2, "stamp")))
        }
        (Ok((t, _)), Some(error)) => Some(format!("got {t:?}, tf2 raised {error}")),
        (Err(e), None) => Some(format!("got {e}, tf2 answered")),
        (Err(e), Some(error)) => {
            if kind(&e) != error {
                return Some(format!("got {} ({e}), tf2 raised {error}", kind(&e)));
            }
            let message = tf2["message"].as_str()?;
            let (ours, theirs) = (times(&e), message_times(message));
            (ours != theirs).then(|| format!("got {e}, tf2 said {message}"))
        }
    }
}

#[test]
fn every_lookup_should_give_what_tf2_gave() {
    let cases = cases();
    let cases = cases["cases"].as_array().cloned().unwrap_or_default();
    assert!(cases.len() >= 30, "the fixture holds {} cases", cases.len());

    let (mut checked, mut answered) = (0, 0);
    let mut wrong = Vec::new();
    for (index, case) in cases.iter().enumerate() {
        let window = case["cache_s"].as_i64().unwrap_or(10) * 1_000_000_000;
        let mut buffer = Buffer::with_window(window, MAX_PER_FRAME);
        for (step, event) in case["events"].as_array().into_iter().flatten().enumerate() {
            let tf2 = &event["tf2"];
            let ours = if let Some(t) = event.get("insert") {
                let transform = TransformStamped {
                    parent: text(t, "parent").to_owned(),
                    child: text(t, "child").to_owned(),
                    stamp: int(t, "stamp"),
                    transform: Transform::new(numbers(&t["t"]), numbers(&t["q"])),
                };
                let kind = if t["static"].as_bool() == Some(true) {
                    Kind::Static
                } else {
                    Kind::Dynamic
                };
                // tf2 says nothing of a refusal; what it kept shows in the lookups.
                let _ = buffer.insert(&transform, kind);
                continue;
            } else if let Some(q) = event.get("lookup") {
                buffer
                    .lookup(text(q, "target"), text(q, "source"), int(q, "time"))
                    .map(|l| (l.transform, l.stamp))
            } else if let Some(q) = event.get("through") {
                buffer
                    .lookup_through(
                        text(q, "target"),
                        int(q, "target_time"),
                        text(q, "source"),
                        int(q, "source_time"),
                        text(q, "fixed"),
                    )
                    .map(|l| (l.transform, l.stamp))
            } else if let Some(q) = event.get("common") {
                match buffer.latest_common_time(text(q, "target"), text(q, "source")) {
                    Ok(stamp) if tf2.get("error").is_none() => {
                        checked += 1;
                        answered += 1;
                        if stamp != int(tf2, "stamp") {
                            wrong.push(format!(
                                "case {index} step {step}: common time {stamp}, tf2 {}",
                                int(tf2, "stamp")
                            ));
                        }
                        continue;
                    }
                    Ok(stamp) => Ok((Transform::IDENTITY, stamp)),
                    Err(e) => Err(e),
                }
            } else {
                continue;
            };
            checked += 1;
            answered += usize::from(ours.is_ok());
            if let Some(why) = compare(ours, tf2) {
                wrong.push(format!("case {index} step {step}: {event}\n  {why}"));
            }
        }
    }

    assert!(
        wrong.is_empty(),
        "{} of {checked} differ from tf2:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    assert!(
        checked > 1500 && answered > 400,
        "{checked} checked, {answered} answered"
    );
}
