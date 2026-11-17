//! Alerts: watching a connected machine's signal for going above or below a value,
//! and marking an episode each time it does.
//!
//! An alert is of one machine, by its address, and is kept in a file beside the
//! recordings, so it is still watching after the app is closed and opened again. It
//! is watched only while that machine is connected, from the samples that arrive
//! after it was set or the machine connected, never from ones already there.
//!
//! What an alert finds is an [`Episode`](crate::Episode) marked by [`ALERT`], so it
//! shows wherever episodes do, and the recording that holds it is not deleted to make
//! room. The stretch starts at the first sample past the value. It ends at the first
//! sample back, but only once the signal has stayed back for [`QUIET_NS`]: a signal
//! chattering around the value makes one episode, not hundreds. So an episode is
//! marked that long after the signal comes back, and one cut short by the machine
//! disconnecting is marked then, as far as it was seen to go.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use disrupt_engine::{Engine, SignalId};
use serde::{Deserialize, Serialize};

use crate::RecordError;
use crate::episodes::Mark;
use crate::find::{Side, Wanted};

const FILE: &str = "alerts.json";
const UNREADABLE: &str = "alerts.unreadable.json";
/// How many samples of a signal are looked at in one go.
const BATCH: usize = 10_000;

/// The most alerts kept, over every machine.
pub const MOST_ALERTS: usize = 50;
/// Who marks the episodes an alert finds.
pub const ALERT: &str = "alert";
/// How long a signal must stay back on the other side before its stretch is ended.
pub const QUIET_NS: i64 = 1_000_000_000;

/// A signal of one machine to watch for going above or below a value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Alert {
    /// Its number. Never given to another alert, even once this one is deleted.
    pub id: u64,
    /// The address of the machine watched.
    pub machine: String,
    /// The signal's name, such as `motor1/current`.
    pub signal: String,
    /// The side of `value` that trips it.
    pub side: Side,
    /// The value each sample is compared with.
    pub value: f64,
}

impl Alert {
    fn wanted(&self) -> Wanted {
        Wanted {
            signal: self.signal.clone(),
            side: self.side,
            value: self.value,
        }
    }
}

/// An alert, and whether its signal is past the value now.
#[derive(Debug, Clone, PartialEq)]
pub struct Watching {
    /// The alert.
    pub alert: Alert,
    /// When the signal went past the value, if it is there now and the machine is
    /// connected.
    pub since_ns: Option<i64>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Journal {
    next_id: u64,
    alerts: Vec<Alert>,
}

/// A stretch an alert saw from start to end.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Tripped {
    t0_ns: i64,
    t1_ns: i64,
    extreme: f64,
}

/// A stretch that has started and not yet ended.
#[derive(Debug, Clone, Copy)]
struct Open {
    t0_ns: i64,
    extreme: f64,
    /// The last sample past the value.
    last_ns: i64,
    /// The first sample back since then, while the signal has stayed back.
    back_ns: Option<i64>,
}

/// Follows one signal's samples, in order of time, for one alert.
#[derive(Debug, Default)]
struct Watch {
    open: Option<Open>,
}

impl Watch {
    /// Takes the next sample. Gives the stretch that has just been seen to end.
    fn sample(&mut self, wanted: &Wanted, t_ns: i64, value: f64) -> Option<Tripped> {
        if wanted.holds(value) {
            match &mut self.open {
                Some(open) => {
                    open.extreme = wanted.further(open.extreme, value);
                    open.last_ns = t_ns;
                    open.back_ns = None;
                }
                None => {
                    self.open = Some(Open {
                        t0_ns: t_ns,
                        extreme: value,
                        last_ns: t_ns,
                        back_ns: None,
                    });
                }
            }
            return None;
        }
        let open = self.open.as_mut()?;
        let back_ns = *open.back_ns.get_or_insert(t_ns);
        if t_ns.saturating_sub(back_ns) < QUIET_NS {
            return None;
        }
        let tripped = Tripped {
            t0_ns: open.t0_ns,
            t1_ns: back_ns,
            extreme: open.extreme,
        };
        self.open = None;
        Some(tripped)
    }

    /// Ends the stretch under way, as far as it was seen to go, when no more samples
    /// will come. A single sample past the value, with none after, is no stretch.
    fn end(&mut self) -> Option<Tripped> {
        let open = self.open.take()?;
        let t1_ns = open.back_ns.unwrap_or(open.last_ns);
        (t1_ns > open.t0_ns).then_some(Tripped {
            t0_ns: open.t0_ns,
            t1_ns,
            extreme: open.extreme,
        })
    }

    fn since(&self) -> Option<i64> {
        self.open.map(|open| open.t0_ns)
    }
}

/// An alert being watched on the machine connected.
struct Live {
    signal: SignalId,
    /// The next sample to look at.
    cursor: u64,
    unit: String,
    watch: Watch,
}

#[derive(Default)]
struct State {
    journal: Journal,
    live: HashMap<u64, Live>,
}

/// A number as it is said in an episode's name: up to six decimals, none it does
/// not need.
fn plain(value: f64) -> String {
    let text = format!("{value:.6}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text.is_empty() || text == "-" {
        "0".to_owned()
    } else {
        text.to_owned()
    }
}

fn with_unit(value: f64, unit: &str) -> String {
    if unit.is_empty() {
        plain(value)
    } else {
        format!("{} {unit}", plain(value))
    }
}

/// The episode to mark for a stretch `alert` saw.
fn mark_of(alert: &Alert, unit: &str, tripped: Tripped) -> Mark {
    let (side, furthest) = match alert.side {
        Side::Above => ("above", "peak"),
        Side::Below => ("below", "lowest"),
    };
    Mark {
        machine: alert.machine.clone(),
        name: format!("{} {side} {}", alert.signal, with_unit(alert.value, unit)),
        note: format!("{furthest} {}", with_unit(tripped.extreme, unit)),
        by: ALERT.to_owned(),
        t0_ns: tripped.t0_ns,
        t1_ns: tripped.t1_ns,
    }
}

/// The alerts kept beside the recordings, and how each stands on the machine
/// connected.
pub(crate) struct Alerts {
    path: PathBuf,
    state: Mutex<State>,
}

impl Alerts {
    /// Reads the alerts kept in `folder`. A file that cannot be read is moved aside,
    /// so the alerts set from now on do not write over it. Blocks.
    pub(crate) fn load(folder: &Path) -> Self {
        let path = folder.join(FILE);
        let mut journal = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice::<Journal>(&bytes).unwrap_or_else(|error| {
                let aside = folder.join(UNREADABLE);
                tracing::warn!(
                    path = %path.display(),
                    aside = %aside.display(),
                    %error,
                    "the alerts could not be read and were moved aside"
                );
                let _ = std::fs::rename(&path, &aside);
                Journal::default()
            }),
            Err(_) => Journal::default(),
        };
        let used = journal.alerts.iter().map(|a| a.id).max().unwrap_or(0);
        journal.next_id = journal.next_id.max(used + 1);
        Self {
            path,
            state: Mutex::new(State {
                journal,
                live: HashMap::new(),
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Writes the journal to a file beside it first, then moves it into place, so a
    /// crash half way leaves the old one whole.
    fn save(&self, journal: &Journal) -> Result<(), RecordError> {
        let text = serde_json::to_vec_pretty(journal).map_err(|e| {
            RecordError::io(
                &self.path,
                std::io::Error::new(std::io::ErrorKind::InvalidData, e),
            )
        })?;
        let draft = self.path.with_extension("json.tmp");
        std::fs::write(&draft, text).map_err(|e| RecordError::io(&draft, e))?;
        std::fs::rename(&draft, &self.path).map_err(|e| RecordError::io(&self.path, e))
    }

    /// The alerts of `machine`, oldest first, each with whether it is tripped now.
    pub(crate) fn of(&self, machine: &str) -> Vec<Watching> {
        let state = self.state();
        state
            .journal
            .alerts
            .iter()
            .filter(|alert| alert.machine == machine)
            .map(|alert| Watching {
                alert: alert.clone(),
                since_ns: state
                    .live
                    .get(&alert.id)
                    .and_then(|live| live.watch.since()),
            })
            .collect()
    }

    /// Sets an alert on `machine`. One just like it already set is given back as it
    /// is. Blocks while the file is written.
    pub(crate) fn add(&self, machine: &str, wanted: &Wanted) -> Result<Alert, RecordError> {
        if wanted.signal.is_empty() || !wanted.value.is_finite() {
            return Err(RecordError::NoAlert);
        }
        let mut state = self.state();
        let same = state.journal.alerts.iter().find(|alert| {
            alert.machine == machine
                && alert.signal == wanted.signal
                && alert.side == wanted.side
                && alert.value == wanted.value
        });
        if let Some(same) = same {
            return Ok(same.clone());
        }
        if state.journal.alerts.len() >= MOST_ALERTS {
            return Err(RecordError::TooManyAlerts);
        }
        let id = state.journal.next_id;
        let alert = Alert {
            id,
            machine: machine.to_owned(),
            signal: wanted.signal.clone(),
            side: wanted.side,
            value: wanted.value,
        };
        state.journal.next_id = id + 1;
        state.journal.alerts.push(alert.clone());
        if let Err(error) = self.save(&state.journal) {
            // Not kept in memory either, or it would vanish at the next launch.
            state.journal.alerts.pop();
            return Err(error);
        }
        Ok(alert)
    }

    /// Deletes an alert. A stretch it was in the middle of is not marked. Blocks
    /// while the file is written.
    pub(crate) fn delete(&self, id: u64) -> Result<(), RecordError> {
        let mut state = self.state();
        let Some(at) = state.journal.alerts.iter().position(|a| a.id == id) else {
            return Err(RecordError::NoSuchAlert { id });
        };
        let removed = state.journal.alerts.remove(at);
        if let Err(error) = self.save(&state.journal) {
            state.journal.alerts.insert(at, removed);
            return Err(error);
        }
        state.live.remove(&id);
        Ok(())
    }

    /// Looks at the samples that arrived since the last time, for every alert of the
    /// machine connected, and gives the episodes to mark for the stretches that have
    /// ended. With another machine connected, or none, the stretches under way end.
    /// Reads no file.
    pub(crate) fn observe(&self, engine: &Engine, machine: Option<&str>) -> Vec<Mark> {
        let mut state = self.state();
        let State { journal, live } = &mut *state;
        let mut marks = Vec::new();

        live.retain(|id, watched| {
            let alert = journal.alerts.iter().find(|alert| alert.id == *id);
            if alert.is_some_and(|alert| Some(alert.machine.as_str()) == machine) {
                return true;
            }
            if let (Some(alert), Some(tripped)) = (alert, watched.watch.end()) {
                marks.push(mark_of(alert, &watched.unit, tripped));
            }
            false
        });

        let Some(machine) = machine else {
            return marks;
        };
        let mut catalog = None;
        for alert in journal.alerts.iter().filter(|a| a.machine == machine) {
            let watched = match live.entry(alert.id) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => {
                    let signals = catalog.get_or_insert_with(|| engine.catalog());
                    let Some(meta) = signals
                        .iter()
                        .find(|meta| meta.source == machine && meta.name == alert.signal)
                    else {
                        continue;
                    };
                    // From the samples still to come, not the ones already there.
                    let Ok(cursor) = engine.appended(meta.id) else {
                        continue;
                    };
                    entry.insert(Live {
                        signal: meta.id,
                        cursor,
                        unit: meta.unit.clone(),
                        watch: Watch::default(),
                    })
                }
            };
            let wanted = alert.wanted();
            while let Ok(drained) = engine.samples_after(watched.signal, watched.cursor, BATCH) {
                for sample in &drained.samples {
                    if let Some(tripped) = watched.watch.sample(&wanted, sample.t_ns, sample.value)
                    {
                        marks.push(mark_of(alert, &watched.unit, tripped));
                    }
                }
                watched.cursor = drained.next;
                if drained.samples.len() < BATCH {
                    break;
                }
            }
        }
        marks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: i64 = 1_000_000_000;

    fn above(value: f64) -> Wanted {
        Wanted {
            signal: "motor1/current".to_owned(),
            side: Side::Above,
            value,
        }
    }

    /// Every stretch seen to end while taking `samples`.
    fn watch(wanted: &Wanted, samples: &[(i64, f64)]) -> (Vec<Tripped>, Watch) {
        let mut watch = Watch::default();
        let ended = samples
            .iter()
            .filter_map(|&(t_ns, value)| watch.sample(wanted, t_ns, value))
            .collect();
        (ended, watch)
    }

    fn tripped(t0_ns: i64, t1_ns: i64, extreme: f64) -> Tripped {
        Tripped {
            t0_ns,
            t1_ns,
            extreme,
        }
    }

    #[test]
    fn watch_should_end_a_stretch_once_the_signal_has_stayed_back_a_second() {
        let samples = [
            (S, 1.0),
            (2 * S, 3.0),
            (3 * S, 4.0),
            (4 * S, 1.0),
            (5 * S, 1.0),
        ];

        let (ended, _) = watch(&above(2.0), &samples);

        assert_eq!(ended, vec![tripped(2 * S, 4 * S, 4.0)]);
    }

    #[test]
    fn watch_should_not_end_a_stretch_the_moment_the_signal_comes_back() {
        let samples = [(S, 3.0), (2 * S, 1.0), (2 * S + S / 2, 1.0)];

        let (ended, watch) = watch(&above(2.0), &samples);

        assert_eq!((ended, watch.since()), (Vec::new(), Some(S)));
    }

    #[test]
    fn watch_should_make_one_stretch_of_a_signal_chattering_around_the_value() {
        let tenth = S / 10;
        let samples = [
            (S, 3.0),
            (S + tenth, 1.0),
            (S + 2 * tenth, 5.0),
            (S + 3 * tenth, 1.0),
            (S + 4 * tenth, 3.0),
            (S + 5 * tenth, 1.0),
            (3 * S, 1.0),
        ];

        let (ended, _) = watch(&above(2.0), &samples);

        assert_eq!(ended, vec![tripped(S, S + 5 * tenth, 5.0)]);
    }

    #[test]
    fn watch_should_start_a_new_stretch_after_one_has_ended() {
        let samples = [(S, 3.0), (2 * S, 1.0), (4 * S, 1.0), (5 * S, 3.0)];

        let (ended, watch) = watch(&above(2.0), &samples);

        assert_eq!((ended.len(), watch.since()), (1, Some(5 * S)));
    }

    #[test]
    fn watch_should_end_a_stretch_cut_short_at_the_last_sample_past_the_value() {
        let (_, mut watch) = watch(&above(2.0), &[(S, 3.0), (2 * S, 4.0)]);

        assert_eq!(watch.end(), Some(tripped(S, 2 * S, 4.0)));
    }

    #[test]
    fn watch_should_not_make_a_stretch_of_one_sample_cut_short() {
        let (_, mut watch) = watch(&above(2.0), &[(S, 3.0)]);

        assert_eq!(watch.end(), None);
    }

    #[test]
    fn watch_should_treat_a_gap_as_the_signal_coming_back() {
        let samples = [(S, 3.0), (2 * S, f64::NAN), (4 * S, f64::NAN)];

        let (ended, _) = watch(&above(2.0), &samples);

        assert_eq!(ended, vec![tripped(S, 2 * S, 3.0)]);
    }

    #[test]
    fn mark_of_should_name_the_episode_after_what_was_watched_and_note_the_peak() {
        let alert = Alert {
            id: 1,
            machine: "bench:8080".to_owned(),
            signal: "motor1/current".to_owned(),
            side: Side::Above,
            value: 2.0,
        };

        let mark = mark_of(&alert, "A", tripped(10, 20, 2.41));

        assert_eq!(
            (mark.name.as_str(), mark.note.as_str(), mark.by.as_str()),
            ("motor1/current above 2 A", "peak 2.41 A", ALERT)
        );
    }

    #[test]
    fn mark_of_should_note_the_lowest_sample_of_a_stretch_below() {
        let alert = Alert {
            id: 1,
            machine: "bench:8080".to_owned(),
            signal: "battery".to_owned(),
            side: Side::Below,
            value: 11.5,
        };

        let mark = mark_of(&alert, "", tripped(10, 20, -0.25));

        assert_eq!(
            (mark.name.as_str(), mark.note.as_str()),
            ("battery below 11.5", "lowest -0.25")
        );
    }

    #[test]
    fn add_should_give_back_the_alert_already_set_for_the_same_thing() {
        let folder = tempfile::tempdir().expect("temporary folder");
        let alerts = Alerts::load(folder.path());
        let first = alerts.add("bench:8080", &above(2.0)).expect("set");

        let again = alerts.add("bench:8080", &above(2.0)).expect("set");

        assert_eq!((again, alerts.of("bench:8080").len()), (first, 1));
    }

    #[test]
    fn add_should_refuse_a_value_that_is_not_a_number() {
        let folder = tempfile::tempdir().expect("temporary folder");
        let alerts = Alerts::load(folder.path());

        let result = alerts.add("bench:8080", &above(f64::NAN));

        assert!(matches!(result, Err(RecordError::NoAlert)), "{result:?}");
    }

    #[test]
    fn add_should_refuse_more_alerts_than_are_kept() {
        let folder = tempfile::tempdir().expect("temporary folder");
        let alerts = Alerts::load(folder.path());
        for n in 0..MOST_ALERTS {
            alerts
                .add(
                    "bench:8080",
                    &above(f64::from(u8::try_from(n).expect("small"))),
                )
                .expect("set");
        }

        let result = alerts.add("bench:8080", &above(1_000.0));

        assert!(
            matches!(result, Err(RecordError::TooManyAlerts)),
            "{result:?}"
        );
    }

    #[test]
    fn alerts_should_still_be_set_after_the_folder_is_read_again() {
        let folder = tempfile::tempdir().expect("temporary folder");
        let set = Alerts::load(folder.path())
            .add("bench:8080", &above(2.0))
            .expect("set");

        let read = Alerts::load(folder.path()).of("bench:8080");

        assert_eq!(
            read,
            vec![Watching {
                alert: set,
                since_ns: None
            }]
        );
    }

    #[test]
    fn of_should_give_only_the_alerts_of_the_machine_asked_about() {
        let folder = tempfile::tempdir().expect("temporary folder");
        let alerts = Alerts::load(folder.path());
        alerts.add("bench:8080", &above(2.0)).expect("set");
        alerts.add("other:8080", &above(3.0)).expect("set");

        let of: Vec<f64> = alerts
            .of("other:8080")
            .into_iter()
            .map(|watching| watching.alert.value)
            .collect();

        assert_eq!(of, vec![3.0]);
    }

    #[test]
    fn delete_should_refuse_an_alert_that_is_not_there() {
        let folder = tempfile::tempdir().expect("temporary folder");
        let alerts = Alerts::load(folder.path());

        let result = alerts.delete(7);

        assert!(
            matches!(result, Err(RecordError::NoSuchAlert { id: 7 })),
            "{result:?}"
        );
    }

    #[test]
    fn a_number_never_given_again_should_survive_deleting_the_newest_alert() {
        let folder = tempfile::tempdir().expect("temporary folder");
        let alerts = Alerts::load(folder.path());
        let first = alerts.add("bench:8080", &above(2.0)).expect("set");
        alerts.delete(first.id).expect("deleted");

        let second = alerts.add("bench:8080", &above(2.0)).expect("set");

        assert!(second.id > first.id, "{} then {}", first.id, second.id);
    }
}
