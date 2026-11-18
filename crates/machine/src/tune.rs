//! Tuning a motor's control loop, on a machine this app runs from a configuration file.
//!
//! viam-server runs the loop of an encoded `gpio` motor itself (see `learnings.md`). Its
//! gains live only in the configuration, as `control_parameters`, so they are read and
//! changed there; viam-server rebuilds the motor when the file changes. A step asks
//! the motor for a speed from rest, holds it, stops it, and measures from the motor's
//! position how it got there (see `disrupt_engine::step`). Auto-tune is viam-server's:
//! all-zero gains make it tune the loop when it builds the motor.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use disrupt_engine::Sample;
use disrupt_engine::step::{self, Measures, Speed};
use serde_json::Value;

use crate::connector::Stops;
use crate::{Command, Connector, MachineError};

/// Where the stops stood when a step was asked for. A stop asked for after that ends
/// the step, even one that comes before the step has sent anything.
pub struct StopMark {
    stops: tokio::sync::watch::Receiver<Stops>,
    before: (u64, u64),
}

/// A control loop's gains.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gains {
    /// Proportional.
    pub p: f64,
    /// Integral.
    pub i: f64,
    /// Derivative.
    pub d: f64,
}

impl Gains {
    /// All zero: what asks viam-server to tune the loop itself.
    pub const TUNE: Self = Self {
        p: 0.0,
        i: 0.0,
        d: 0.0,
    };
}

/// How a step went.
#[derive(Debug, Clone, PartialEq)]
pub struct StepRun {
    /// When the speed was asked for, nanoseconds since 1970.
    pub from_ns: i64,
    /// When the motor was told to stop.
    pub until_ns: i64,
    /// The motor's speed from a little before the step to a little after, in
    /// revolutions a minute.
    pub speeds: Vec<Speed>,
    /// What the speed did, measured over the step.
    pub measures: Measures,
    /// Whether the motor's position was read on the machine by Disrupt's sampler and
    /// timed there, rather than read by this app; the speed was measured over
    /// [`step::SAMPLED_WINDOW_NS`] if so, and [`step::POLLED_WINDOW_NS`] if not.
    pub sampled: bool,
}

/// How long before the step the speeds start, to show the motor at rest.
const BEFORE: Duration = Duration::from_millis(200);
/// How long after the stop the speeds run on, to show it coming to rest.
const AFTER: Duration = Duration::from_millis(500);
/// The longest a step may be held.
pub const LONGEST_STEP: Duration = Duration::from_secs(30);
/// How long viam-server may take to rebuild a motor after its gains change. It took
/// about half a second when measured.
const REBUILD: Duration = Duration::from_secs(5);
/// How long auto-tune may take. A motor's tune is a step of up to 5 s and a relay
/// test of 4 s.
const TUNING: Duration = Duration::from_secs(60);

fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn bad(reason: impl Into<String>) -> MachineError {
    MachineError::BadConfig {
        reason: reason.into(),
    }
}

/// The component called `motor` in `config`, a machine's configuration as JSON.
fn motor_in<'a>(config: &'a mut Value, motor: &str) -> Result<&'a mut Value, MachineError> {
    config
        .get_mut("components")
        .and_then(Value::as_array_mut)
        .and_then(|all| {
            all.iter_mut()
                .find(|c| c.get("name").and_then(Value::as_str) == Some(motor))
        })
        .ok_or_else(|| bad(format!("{motor} is not in the configuration")))
}

fn parse(config: &str) -> Result<Value, MachineError> {
    serde_json::from_str(config).map_err(|e| bad(format!("the configuration is not JSON: {e}")))
}

/// The gains of `motor`'s control loop in `config`, or `None` when it has no loop.
pub fn gains_in(config: &str, motor: &str) -> Result<Option<Gains>, MachineError> {
    let mut config = parse(config)?;
    let found = motor_in(&mut config, motor)?;
    let Some(parameters) = found.pointer("/attributes/control_parameters") else {
        return Ok(None);
    };
    let gain = |name: &str| parameters.get(name).and_then(Value::as_f64).unwrap_or(0.0);
    Ok(Some(Gains {
        p: gain("p"),
        i: gain("i"),
        d: gain("d"),
    }))
}

/// `config` with `motor`'s gains set to `gains`, keeping everything else as it was,
/// laid out two spaces to a level.
pub fn with_gains(config: &str, motor: &str, gains: Gains) -> Result<String, MachineError> {
    let mut config = parse(config)?;
    let found = motor_in(&mut config, motor)?;
    let attributes = found
        .as_object_mut()
        .ok_or_else(|| bad(format!("{motor} is not a component")))?
        .entry("attributes")
        .or_insert_with(|| Value::Object(serde_json::Map::new()));
    let attributes = attributes
        .as_object_mut()
        .ok_or_else(|| bad(format!("{motor}'s attributes are not an object")))?;
    let parameters = attributes
        .entry("control_parameters")
        .or_insert_with(|| Value::Object(serde_json::Map::new()));
    let parameters = parameters
        .as_object_mut()
        .ok_or_else(|| bad(format!("{motor}'s control_parameters are not an object")))?;
    for (name, value) in [("p", gains.p), ("i", gains.i), ("d", gains.d)] {
        let number = serde_json::Number::from_f64(value)
            .ok_or_else(|| bad(format!("{name} must be a number")))?;
        parameters.insert(name.to_owned(), Value::Number(number));
    }
    serde_json::to_string_pretty(&config).map_err(|e| bad(e.to_string()))
}

/// Gains as viam-server's auto-tune reports them: `{"p": …, "i": …, "d": …, …}`.
fn tuned(text: &str) -> Option<Gains> {
    let value: Value = serde_json::from_str(text).ok()?;
    let gain = |name: &str| value.get(name).and_then(Value::as_f64);
    Some(Gains {
        p: gain("p")?,
        i: gain("i")?,
        d: gain("d").unwrap_or(0.0),
    })
}

impl Connector {
    /// The gains of `motor`'s control loop, or `None` when it has none.
    pub async fn gains(&self, motor: &str) -> Result<Option<Gains>, MachineError> {
        let (_, config) = self.config().await?;
        gains_in(&config, motor)
    }

    /// Sets `motor`'s gains in the configuration, and waits until viam-server has
    /// rebuilt the motor with them.
    pub async fn set_gains(&self, motor: &str, gains: Gains) -> Result<(), MachineError> {
        let (_, config) = self.config().await?;
        if gains_in(&config, motor)? == Some(gains) {
            return Ok(());
        }
        let saved_at = now_ns();
        self.save_config(&with_gains(&config, motor, gains)?)
            .await?;
        self.rebuilt(motor, saved_at).await
    }

    /// Waits for viam-server's log to say it rebuilt `motor` after `since_ns`.
    async fn rebuilt(&self, motor: &str, since_ns: i64) -> Result<(), MachineError> {
        let resource = format!("rdk:component:motor/{motor}");
        let deadline = tokio::time::Instant::now() + REBUILD;
        while tokio::time::Instant::now() < deadline {
            let (entries, _) = self.logs(since_ns, i64::MAX, crate::LOG_CAPACITY);
            let rebuilding = entries.iter().any(|entry| {
                entry.message.starts_with("Now rebuilding resource")
                    && entry
                        .fields
                        .as_deref()
                        .and_then(|f| serde_json::from_str::<Value>(f).ok())
                        .and_then(|f| f.get("resource").and_then(Value::as_str).map(str::to_owned))
                        .as_deref()
                        == Some(resource.as_str())
            });
            if rebuilding {
                // Rebuilding a motor takes a few milliseconds once begun.
                tokio::time::sleep(Duration::from_millis(300)).await;
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Err(MachineError::TimedOut {
            what: format!("waiting for viam-server to rebuild {motor}"),
        })
    }

    /// Marks where the stops stand for a step of `motor` asked for now. Take it when
    /// the step is asked for, before anything else is awaited, so a stop asked for
    /// after the step always ends it.
    pub fn mark_stops(&self, motor: &str) -> StopMark {
        let mut stops = self.stops();
        let before = stops.borrow_and_update().of(motor);
        StopMark { stops, before }
    }

    /// Asks `motor` for `rpm` from rest, holds it for `hold`, stops it, and measures how
    /// it went from its position. A stop asked for meanwhile ends the step at once,
    /// with [`MachineError::Stopped`].
    pub async fn step(
        &self,
        motor: &str,
        rpm: f64,
        hold: Duration,
    ) -> Result<StepRun, MachineError> {
        let mark = self.mark_stops(motor);
        self.step_marked(mark, motor, rpm, hold).await
    }

    /// [`Connector::step`], counting stops from `mark`.
    pub async fn step_marked(
        &self,
        mark: StopMark,
        motor: &str,
        rpm: f64,
        hold: Duration,
    ) -> Result<StepRun, MachineError> {
        if !(rpm.is_finite() && rpm != 0.0) {
            return Err(MachineError::InvalidCommand {
                reason: "a step needs a speed other than 0".to_owned(),
            });
        }
        if hold.is_zero() || hold > LONGEST_STEP {
            return Err(MachineError::InvalidCommand {
                reason: format!(
                    "a step is held for more than 0 and at most {} s",
                    LONGEST_STEP.as_secs()
                ),
            });
        }
        let StopMark { mut stops, before } = mark;
        let stopped =
            |stops: &tokio::sync::watch::Receiver<Stops>| stops.borrow().of(motor) != before;
        let from_ns = now_ns();
        let step_stopped = || MachineError::Stopped {
            method: "the step".to_owned(),
        };
        self.command(motor, &Command::MotorRpm { rpm })
            .await
            .map_err(|e| match e {
                MachineError::Stopped { .. } => step_stopped(),
                e => e,
            })?;
        let held = tokio::time::sleep(hold);
        tokio::pin!(held);
        let ended = loop {
            if stopped(&stops) {
                break true;
            }
            tokio::select! {
                () = &mut held => break false,
                changed = stops.changed() => {
                    if changed.is_err() {
                        break true;
                    }
                }
            }
        };
        if ended {
            // The stop may have reached viam-server before the speed did.
            let _ = self.command(motor, &Command::Stop).await;
            return Err(step_stopped());
        }
        let until_ns = now_ns();
        self.command(motor, &Command::Stop).await?;
        tokio::time::sleep(AFTER).await;

        let positions = self.positions(
            motor,
            from_ns - BEFORE.as_nanos() as i64,
            until_ns + AFTER.as_nanos() as i64,
        )?;
        let sampled = self.is_sampled(motor);
        let window = if sampled {
            step::SAMPLED_WINDOW_NS
        } else {
            step::POLLED_WINDOW_NS
        };
        let speeds = step::speeds(&positions, window);
        let measures = step::measure(&speeds, rpm, from_ns, until_ns, window);
        Ok(StepRun {
            from_ns,
            until_ns,
            speeds,
            measures,
            sampled,
        })
    }

    /// Whether Disrupt's sampler on the machine reads `component`, so its readings are
    /// timed there.
    pub fn is_sampled(&self, component: &str) -> bool {
        self.status()
            .sampling
            .is_some_and(|s| s.components.iter().any(|c| c == component))
    }

    /// The positions of `motor` read from `t0_ns` to `t1_ns`.
    fn positions(&self, motor: &str, t0_ns: i64, t1_ns: i64) -> Result<Vec<Sample>, MachineError> {
        let address = self.status().address.ok_or(MachineError::NotConnected)?;
        let name = format!("{motor}/position");
        let engine = self.engine();
        let signal = engine
            .catalog()
            .into_iter()
            .find(|s| s.source == address && s.name == name)
            .ok_or_else(|| MachineError::InvalidCommand {
                reason: format!("{motor} has no position to measure a step by"),
            })?;
        engine
            .samples_between(signal.id, t0_ns, t1_ns, 100_000)
            .map_err(|e| MachineError::Protocol {
                what: e.to_string(),
            })
    }

    /// Has viam-server tune `motor`'s loop itself, then puts the gains it found into
    /// the configuration. The motor moves while it is tuned, and a stop does not end a
    /// tune: only stopping viam-server does.
    pub async fn auto_tune(&self, motor: &str) -> Result<Gains, MachineError> {
        let (_, config) = self.config().await?;
        if gains_in(&config, motor)?.is_none() {
            return Err(MachineError::InvalidCommand {
                reason: format!("{motor} has no control loop to tune"),
            });
        }
        let saved_at = now_ns();
        self.save_config(&with_gains(&config, motor, Gains::TUNE)?)
            .await?;
        self.rebuilt(motor, saved_at).await?;
        let deadline = tokio::time::Instant::now() + TUNING;
        let found = loop {
            let answer = self
                .do_command(motor, &serde_json::json!({ "get_tuned_pid": true }))
                .await?;
            if let Some(gains) = answer
                .get("get_tuned_pid")
                .and_then(Value::as_str)
                .and_then(tuned)
            {
                break gains;
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(MachineError::TimedOut {
                    what: format!("waiting for viam-server to tune {motor}"),
                });
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        };
        self.set_gains(motor, found).await?;
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = r#"{
  "network": { "bind_address": "localhost:8080" },
  "components": [
    { "name": "board1", "api": "rdk:component:board", "model": "rdk:builtin:fake" },
    { "name": "motor1", "api": "rdk:component:motor", "model": "rdk:builtin:gpio",
      "attributes": { "board": "board1", "control_parameters": { "p": 0.1, "i": 0.5, "d": 0 } } },
    { "name": "motor2", "api": "rdk:component:motor", "model": "rdk:builtin:gpio",
      "attributes": { "board": "board1" } }
  ]
}"#;

    #[test]
    fn gains_in_should_read_a_motors_control_parameters() {
        assert_eq!(
            gains_in(CONFIG, "motor1"),
            Ok(Some(Gains {
                p: 0.1,
                i: 0.5,
                d: 0.0
            }))
        );
    }

    #[test]
    fn gains_in_should_find_no_loop_on_a_motor_without_one() {
        assert_eq!(gains_in(CONFIG, "motor2"), Ok(None));
    }

    #[test]
    fn gains_in_should_refuse_a_motor_not_in_the_configuration() {
        assert!(gains_in(CONFIG, "motor9").is_err());
    }

    #[test]
    fn with_gains_should_change_only_the_gains() {
        let gains = Gains {
            p: 0.2,
            i: 0.7,
            d: 0.01,
        };

        let changed = with_gains(CONFIG, "motor1", gains).expect("changes");

        let mut before: Value = serde_json::from_str(CONFIG).expect("JSON");
        let after: Value = serde_json::from_str(&changed).expect("JSON");
        before["components"][1]["attributes"]["control_parameters"] =
            serde_json::json!({ "p": 0.2, "i": 0.7, "d": 0.01 });
        assert_eq!(after, before);
    }

    #[test]
    fn with_gains_should_give_a_motor_a_loop_it_did_not_have() {
        let changed = with_gains(CONFIG, "motor2", Gains::TUNE).expect("changes");

        assert_eq!(gains_in(&changed, "motor2"), Ok(Some(Gains::TUNE)));
    }

    #[test]
    fn with_gains_should_keep_the_order_of_keys() {
        let changed = with_gains(CONFIG, "motor1", Gains::TUNE).expect("changes");

        assert!(
            changed.find("\"network\"") < changed.find("\"components\""),
            "{changed}"
        );
    }

    #[test]
    fn tuned_should_read_the_gains_viam_server_reports() {
        assert_eq!(
            tuned(r#"{"p": 0.089, "i": 0.597, "d": 0, "type": ""}"#),
            Some(Gains {
                p: 0.089,
                i: 0.597,
                d: 0.0
            })
        );
    }

    #[test]
    fn tuned_should_find_nothing_before_the_tune_is_done() {
        assert_eq!(tuned(""), None);
    }
}
