//! The other end of Disrupt's sampler, `disrupt:robot:sampler`, which runs in our
//! module beside viam-server, reads components on the machine many times a second and
//! times each reading there (see `modules/robot/sampler`).
//!
//! Like the access service it is a generic service, found by asking each one
//! `{"disrupt": "hello"}`; it answers with `sampler` set. Batches are fetched with
//! `{"disrupt": "samples", "after": n}`. Times arrive by the machine's clock, which is
//! put on this computer's with [`Clock`], so they line up with everything else.

use std::collections::VecDeque;

use crate::MachineError;
use crate::client::Client;
use crate::command;

const SERVICE: &str = "viam.service.generic.v1.GenericService";

/// A sampler on the machine: which components it reads, and how often.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sampling {
    /// The service's name in the machine's configuration.
    pub service: String,
    /// The components it reads, which this app then does not read itself.
    pub components: Vec<String>,
    /// How many times a second it reads them.
    pub rate_hz: u32,
    /// Samples lost since it was found, because this app fell further behind than the
    /// sampler keeps.
    pub dropped: u64,
}

/// One signal's samples in a batch, with times by the machine's clock.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Series {
    /// `motor1/position`.
    pub(crate) name: String,
    /// Empty when the sampler leaves it to this app, as for a sensor's readings.
    pub(crate) unit: String,
    pub(crate) times_ns: Vec<i64>,
    /// NaN where the component did not answer.
    pub(crate) values: Vec<f64>,
}

/// What one `samples` request brought back.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Batch {
    /// The machine's clock as it answered.
    pub(crate) now_ns: i64,
    /// The number to ask after next time.
    pub(crate) next: u64,
    /// Samples lost because they were overwritten before this app asked.
    pub(crate) dropped: u64,
    pub(crate) series: Vec<Series>,
    /// Components that failed to answer the last time they were read, and why.
    pub(crate) problems: Vec<(String, String)>,
}

fn protocol(what: &serde_json::Value) -> MachineError {
    MachineError::Protocol {
        what: format!("the sampler's reply {what}"),
    }
}

/// A time given as text, as the sampler gives every time in nanoseconds since 1970.
fn time(value: Option<&serde_json::Value>) -> Option<i64> {
    value?.as_str()?.parse().ok()
}

/// A whole number carried as a JSON number, exact for any count below 2^53.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "counts of samples, whole and far below 2^53"
)]
fn count(value: Option<&serde_json::Value>) -> Option<u64> {
    value?.as_f64().filter(|n| *n >= 0.0).map(|n| n as u64)
}

/// What the service called `service` said to `hello`, or `None` when it is not a sampler.
pub(crate) fn parse_hello(service: &str, reply: &serde_json::Value) -> Option<Sampling> {
    reply.get("sampler")?.as_f64()?;
    let components = reply
        .get("components")?
        .as_array()?
        .iter()
        .filter_map(|c| c.as_str().map(str::to_owned))
        .collect();
    // Whole hertz: a rate the sampler was given as a number of reads a second.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a rate of at most a few thousand a second, rounded"
    )]
    let rate_hz = reply.get("rate_hz")?.as_f64()?.round().max(0.0) as u32;
    Some(Sampling {
        service: service.to_owned(),
        components,
        rate_hz,
        dropped: 0,
    })
}

/// The batch in a `samples` reply.
pub(crate) fn parse_batch(reply: &serde_json::Value) -> Result<Batch, MachineError> {
    let now_ns = time(reply.get("now_ns")).ok_or_else(|| protocol(reply))?;
    let next = count(reply.get("next")).ok_or_else(|| protocol(reply))?;
    let dropped = count(reply.get("dropped")).unwrap_or(0);
    let problems = reply
        .get("problems")
        .and_then(serde_json::Value::as_object)
        .map(|problems| {
            problems
                .iter()
                .filter_map(|(c, why)| Some((c.clone(), why.as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default();
    let listed = reply
        .get("signals")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| protocol(reply))?;
    let mut series = Vec::with_capacity(listed.len());
    if !listed.is_empty() {
        let t0 = time(reply.get("t0_ns")).ok_or_else(|| protocol(reply))?;
        for one in listed {
            let name = one.get("name").and_then(serde_json::Value::as_str);
            let dt = one.get("dt_ns").and_then(serde_json::Value::as_array);
            let values = one.get("values").and_then(serde_json::Value::as_array);
            let (Some(name), Some(dt), Some(values)) = (name, dt, values) else {
                return Err(protocol(reply));
            };
            if dt.len() != values.len() {
                return Err(protocol(reply));
            }
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a whole number of nanoseconds within one batch, far below 2^53"
            )]
            let times_ns = dt
                .iter()
                .map(|d| d.as_f64().map(|d| t0 + d as i64))
                .collect::<Option<Vec<i64>>>()
                .ok_or_else(|| protocol(reply))?;
            series.push(Series {
                name: name.to_owned(),
                unit: one
                    .get("unit")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                times_ns,
                // A component that did not answer is sent as null: a gap.
                values: values
                    .iter()
                    .map(|v| v.as_f64().unwrap_or(f64::NAN))
                    .collect(),
            });
        }
    }
    Ok(Batch {
        now_ns,
        next,
        dropped,
        series,
        problems,
    })
}

async fn ask(
    client: &Client,
    service: &str,
    request: serde_json::Value,
) -> Result<serde_json::Value, MachineError> {
    command::do_command(client, SERVICE, service, command::to_struct(&request)?).await
}

/// Asks the generic service `service` whether it is Disrupt's sampler. `None` for any
/// other service, or one that does not answer.
pub(crate) async fn hello(client: &Client, service: &str) -> Option<Sampling> {
    let reply = ask(client, service, serde_json::json!({ "disrupt": "hello" }))
        .await
        .ok()?;
    parse_hello(service, &reply)
}

/// Every sample after the one numbered `after`.
pub(crate) async fn samples(
    client: &Client,
    service: &str,
    after: u64,
) -> Result<Batch, MachineError> {
    // A count as a JSON number, exact for any count below 2^53.
    #[expect(
        clippy::cast_precision_loss,
        reason = "a count of samples, far below 2^53"
    )]
    let after = after as f64;
    let reply = ask(
        client,
        service,
        serde_json::json!({ "disrupt": "samples", "after": after }),
    )
    .await?;
    parse_batch(&reply)
}

/// How many recent exchanges [`Clock`] chooses from.
const EXCHANGES: usize = 32;

/// Puts the machine's clock on this computer's.
///
/// Each exchange with the sampler says what its clock read at some moment between
/// asking and hearing back. Taking that moment as halfway is wrong by at most half the
/// round trip, so of the recent exchanges the one with the shortest round trip is
/// trusted, as NTP does. On one computer the offset is close to zero; between two it is
/// however far apart their clocks are.
#[derive(Debug, Default)]
pub(crate) struct Clock {
    recent: VecDeque<(i64, i64)>,
}

impl Clock {
    /// Counts one exchange: asked at `sent_ns` and answered at `received_ns` by this
    /// computer's clock, with the machine's clock reading `machine_ns` in between.
    pub(crate) fn observe(&mut self, sent_ns: i64, received_ns: i64, machine_ns: i64) {
        let round_trip = received_ns.saturating_sub(sent_ns).max(0);
        let offset = (sent_ns + round_trip / 2).saturating_sub(machine_ns);
        if self.recent.len() == EXCHANGES {
            self.recent.pop_front();
        }
        self.recent.push_back((round_trip, offset));
    }

    /// What to add to a time by the machine's clock to put it on this computer's;
    /// `None` before any exchange.
    pub(crate) fn offset_ns(&self) -> Option<i64> {
        self.recent
            .iter()
            .min_by_key(|(round_trip, _)| *round_trip)
            .map(|(_, offset)| *offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_hello_should_read_the_components_and_rate() {
        let reply = json!({ "sampler": 1, "components": ["motor1", "enc1"], "rate_hz": 1000 });

        assert_eq!(
            parse_hello("sampler", &reply),
            Some(Sampling {
                service: "sampler".into(),
                components: vec!["motor1".into(), "enc1".into()],
                rate_hz: 1000,
                dropped: 0,
            })
        );
    }

    #[test]
    fn parse_hello_should_not_take_the_access_service_for_a_sampler() {
        let reply = json!({ "disrupt": { "version": 1, "editable": true } });

        assert_eq!(parse_hello("disrupt", &reply), None);
    }

    #[test]
    fn parse_batch_should_put_each_sample_at_its_distance_from_the_first() {
        let reply = json!({
            "now_ns": "1794958973999000000",
            "next": 4,
            "dropped": 0,
            "problems": {},
            "t0_ns": "1794958973967991123",
            "signals": [
                { "name": "motor1/position", "unit": "rev", "dt_ns": [0, 1000000], "values": [1.5, 2.5] }
            ]
        });

        let batch = parse_batch(&reply).expect("a batch");

        assert_eq!(
            (batch.now_ns, batch.next, &batch.series[0].times_ns),
            (
                1_794_958_973_999_000_000,
                4,
                &vec![1_794_958_973_967_991_123, 1_794_958_973_968_991_123]
            )
        );
        assert_eq!(batch.series[0].values, vec![1.5, 2.5]);
    }

    #[test]
    fn parse_batch_should_read_a_null_as_a_gap() {
        let reply = json!({
            "now_ns": "10", "next": 2, "dropped": 0, "problems": { "motor1": "busy" },
            "t0_ns": "0",
            "signals": [ { "name": "motor1/power", "unit": "", "dt_ns": [0, 5], "values": [0.5, null] } ]
        });

        let batch = parse_batch(&reply).expect("a batch");

        assert!(batch.series[0].values[1].is_nan());
        assert_eq!(batch.problems, vec![("motor1".into(), "busy".into())]);
    }

    #[test]
    fn parse_batch_should_accept_an_empty_batch_without_a_first_time() {
        let reply =
            json!({ "now_ns": "10", "next": 7, "dropped": 3, "problems": {}, "signals": [] });

        let batch = parse_batch(&reply).expect("a batch");

        assert_eq!((batch.next, batch.dropped, batch.series.len()), (7, 3, 0));
    }

    #[test]
    fn parse_batch_should_refuse_times_and_values_that_do_not_pair_up() {
        let reply = json!({
            "now_ns": "10", "next": 2, "dropped": 0, "problems": {}, "t0_ns": "0",
            "signals": [ { "name": "m/p", "unit": "", "dt_ns": [0], "values": [1, 2] } ]
        });

        assert!(parse_batch(&reply).is_err());
    }

    #[test]
    fn clock_should_trust_the_exchange_with_the_shortest_round_trip() {
        let mut clock = Clock::default();
        // Machine 1 000 ns behind; a slow exchange whose answer came late suggests 9 000.
        clock.observe(10_000, 30_000, 11_000);
        clock.observe(50_000, 50_200, 49_100);

        assert_eq!(clock.offset_ns(), Some(1_000));
    }

    #[test]
    fn clock_should_say_nothing_before_any_exchange() {
        assert_eq!(Clock::default().offset_ns(), None);
    }

    #[test]
    fn clock_should_forget_exchanges_older_than_the_recent_ones() {
        let mut clock = Clock::default();
        clock.observe(0, 0, -5_000);
        for i in 1..=EXCHANGES as i64 {
            clock.observe(i * 1_000, i * 1_000 + 100, i * 1_000 + 50);
        }

        assert_eq!(clock.offset_ns(), Some(0));
    }
}
