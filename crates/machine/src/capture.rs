//! Taking every camera's pictures on its own, while a machine is connected.
//!
//! Each camera has a loop of its own that asks it for a picture over and over, keeps
//! each one (see the `pictures` module) and so has it written into the recording. It
//! runs whether or not anyone is looking, so a camera nobody was watching still shows
//! what it saw when the operator scrolls back to the moment something went wrong.
//!
//! A camera nobody shows is taken [`KEPT_PER_SECOND`] times a second, enough to see
//! what happened at a moment to a tenth of a second without loading the robot's
//! computer or the disk with pictures nobody may look at. A camera shown live, on
//! Control or under the plots, is taken as fast as it answers, up to
//! [`SHOWN_PER_SECOND`]. Shown through a vision service, it is taken through that
//! service instead, with what the service found in each picture.
//!
//! A renderer showing a camera live asks for the newest picture newer than the one it
//! has ([`crate::Connector::next_picture`]) and is answered as soon as there is one, so
//! a picture reaches the screen as soon after it was taken as the loop allows, and a
//! renderer that falls behind skips pictures rather than queueing them.
//!
//! # When a picture was taken
//!
//! viam-server's cameras say when they took each picture (`captured_at`), by the
//! machine's clock. That is used, put on this computer's clock with the offset the
//! machine's sampler measured when it runs there, and otherwise as it is, since a
//! machine on this computer, or one kept in time by NTP, shares this computer's
//! clock. A time that cannot be right, later than the answer arrived or long before
//! the picture was asked for, says the clocks differ, and then the picture is timed
//! halfway between asking and hearing back, as every reading is.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use tokio::sync::Notify;

use crate::MachineError;
use crate::connector::Current;

/// Pictures a second each camera is taken at while nothing shows it.
pub const KEPT_PER_SECOND: f64 = 10.0;
/// Pictures a second a camera shown live is taken at, at most. A slower camera gives
/// what it can.
pub const SHOWN_PER_SECOND: f64 = 30.0;
/// How long a camera counts as shown after something last asked for it live.
pub(crate) const SHOWN_FOR: Duration = Duration::from_secs(1);
/// How long a request for a camera's next picture waits for one before giving up.
pub const LIVE_PATIENCE: Duration = Duration::from_secs(3);
/// How long to wait before asking a camera again after it failed to answer.
const AFTER_A_FAILURE: Duration = Duration::from_secs(1);
/// How long before it was asked for a camera may say a picture was taken and be
/// believed: a slow camera's exposure, readout and queue, with room to spare.
const OLDEST_BELIEVED_NS: i64 = 5_000_000_000;
/// How long after its answer arrived a camera may say a picture was taken and be
/// believed, the picture then being timed as it arrived: a machine's clock a little
/// ahead of this computer's.
const NEWEST_BELIEVED_NS: i64 = 1_000_000_000;

/// When a picture was taken, on this computer's clock, from when it was asked for and
/// when the answer arrived, both on this computer's clock, and the time the camera gave
/// for it, if any, by the machine's clock, which `offset_ns` puts on this computer's.
pub(crate) fn taken_at(
    asked_ns: i64,
    answered_ns: i64,
    captured_ns: Option<i64>,
    offset_ns: i64,
) -> i64 {
    let midpoint = asked_ns + (answered_ns - asked_ns) / 2;
    let Some(captured) = captured_ns.map(|t| t.saturating_add(offset_ns)) else {
        return midpoint;
    };
    let believed = asked_ns.saturating_sub(OLDEST_BELIEVED_NS)
        ..=answered_ns.saturating_add(NEWEST_BELIEVED_NS);
    if believed.contains(&captured) {
        captured.min(answered_ns)
    } else {
        midpoint
    }
}

/// Which cameras are shown live, how each is taken, and why the last try failed.
pub(crate) struct Watches {
    cameras: Mutex<HashMap<String, Watch>>,
    /// Bumped whenever a picture is kept or a camera fails or recovers, so a request
    /// waiting for a picture, or the recorder, wakes.
    events: tokio::sync::watch::Sender<u64>,
}

#[derive(Default)]
struct Watch {
    shown_until: Option<Instant>,
    /// The vision service to take pictures through while shown.
    through: Option<String>,
    /// Why the last try failed, until one succeeds.
    problem: Option<MachineError>,
    /// Wakes the camera's loop when it is newly shown, to go faster at once.
    wake: Arc<Notify>,
}

/// How a camera's loop takes its next picture.
pub(crate) struct Pace {
    /// The time from one picture to the next.
    pub(crate) every: Duration,
    /// The vision service to take it through, if any.
    pub(crate) through: Option<String>,
    /// Notified when the camera is newly shown.
    pub(crate) wake: Arc<Notify>,
}

impl Default for Watches {
    fn default() -> Self {
        Self {
            cameras: Mutex::new(HashMap::new()),
            events: tokio::sync::watch::Sender::new(0),
        }
    }
}

impl Watches {
    fn cameras(&self) -> std::sync::MutexGuard<'_, HashMap<String, Watch>> {
        self.cameras.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Notes that `camera` is shown live now, through the vision service `through` if
    /// one is named, and wakes its loop if that changes how it is taken.
    pub(crate) fn show(&self, camera: &str, through: Option<&str>) {
        self.show_at(camera, through, Instant::now());
    }

    fn show_at(&self, camera: &str, through: Option<&str>, now: Instant) {
        let mut cameras = self.cameras();
        let watch = cameras.entry(camera.to_owned()).or_default();
        let was_shown = watch.shown_until.is_some_and(|until| until > now);
        let changed = !was_shown || watch.through.as_deref() != through;
        watch.shown_until = Some(now + SHOWN_FOR);
        watch.through = through.map(str::to_owned);
        if changed {
            watch.wake.notify_one();
        }
    }

    /// How `camera` is to be taken next.
    pub(crate) fn pace(&self, camera: &str) -> Pace {
        self.pace_at(camera, Instant::now())
    }

    fn pace_at(&self, camera: &str, now: Instant) -> Pace {
        let mut cameras = self.cameras();
        let watch = cameras.entry(camera.to_owned()).or_default();
        let shown = watch.shown_until.is_some_and(|until| until > now);
        Pace {
            every: Duration::from_secs_f64(
                1.0 / if shown {
                    SHOWN_PER_SECOND
                } else {
                    KEPT_PER_SECOND
                },
            ),
            through: if shown { watch.through.clone() } else { None },
            wake: Arc::clone(&watch.wake),
        }
    }

    /// Notes how the last try to take `camera` went: `None` when it gave a picture.
    pub(crate) fn tried(&self, camera: &str, problem: Option<MachineError>) {
        let changed = {
            let mut cameras = self.cameras();
            let watch = cameras.entry(camera.to_owned()).or_default();
            let changed = watch.problem != problem;
            watch.problem = problem;
            changed
        };
        if changed {
            self.bump();
        }
    }

    /// Why the last try to take `camera` failed, until one succeeds.
    pub(crate) fn problem(&self, camera: &str) -> Option<MachineError> {
        self.cameras().get(camera).and_then(|w| w.problem.clone())
    }

    /// Wakes everything waiting for a picture.
    pub(crate) fn bump(&self) {
        self.events.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// Changes whenever a picture is kept or a camera fails or recovers.
    pub(crate) fn events(&self) -> tokio::sync::watch::Receiver<u64> {
        self.events.subscribe()
    }

    /// Forgets every camera, as another machine is connected to.
    pub(crate) fn clear(&self) {
        self.cameras().clear();
        self.bump();
    }
}

/// Takes `camera`'s pictures for as long as the task runs: the connection drops it.
pub(crate) async fn capture_forever(current: Current, camera: String) {
    let mut last: Option<Instant> = None;
    loop {
        let pace = current.watches().pace(&camera);
        if let Some(last) = last {
            tokio::select! {
                () = tokio::time::sleep_until((last + pace.every).into()) => {}
                // Shown now: how fast to go has changed, so it is worked out again.
                () = pace.wake.notified() => continue,
            }
        }
        last = Some(Instant::now());
        let taken = match pace.through {
            Some(service) => crate::vision::look_now(&current, &camera, &service)
                .await
                .map(drop),
            None => current.take(&camera, None).await.map(drop),
        };
        match taken {
            Ok(()) => current.watches().tried(&camera, None),
            Err(problem) => {
                current.watches().tried(&camera, Some(problem));
                tokio::time::sleep(AFTER_A_FAILURE).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASKED: i64 = 10_000_000_000;
    const ANSWERED: i64 = ASKED + 40_000_000;

    #[test]
    fn a_picture_should_be_timed_when_the_camera_says_it_was_taken() {
        let captured = ASKED - 150_000_000;

        assert_eq!(taken_at(ASKED, ANSWERED, Some(captured), 0), captured);
    }

    #[test]
    fn a_picture_with_no_time_of_its_own_should_be_timed_halfway() {
        assert_eq!(taken_at(ASKED, ANSWERED, None, 0), ASKED + 20_000_000);
    }

    #[test]
    fn the_cameras_time_should_be_put_on_this_computers_clock() {
        let machine_behind = 2_000_000_000;
        let captured = ASKED + 10_000_000 - machine_behind;

        assert_eq!(
            taken_at(ASKED, ANSWERED, Some(captured), machine_behind),
            ASKED + 10_000_000
        );
    }

    #[test]
    fn a_time_long_before_asking_should_not_be_believed() {
        let captured = ASKED - OLDEST_BELIEVED_NS - 1;

        assert_eq!(
            taken_at(ASKED, ANSWERED, Some(captured), 0),
            ASKED + 20_000_000
        );
    }

    #[test]
    fn a_time_after_the_answer_should_be_believed_only_a_little() {
        let a_little = ANSWERED + 300_000_000;
        let too_far = ANSWERED + NEWEST_BELIEVED_NS + 1;

        assert_eq!(
            (
                taken_at(ASKED, ANSWERED, Some(a_little), 0),
                taken_at(ASKED, ANSWERED, Some(too_far), 0)
            ),
            (ANSWERED, ASKED + 20_000_000)
        );
    }

    #[test]
    fn a_camera_should_go_faster_while_shown() {
        let watches = Watches::default();
        let before = watches.pace("cam1").every;

        watches.show("cam1", None);

        assert_eq!(
            (before, watches.pace("cam1").every),
            (
                Duration::from_secs_f64(1.0 / KEPT_PER_SECOND),
                Duration::from_secs_f64(1.0 / SHOWN_PER_SECOND)
            )
        );
        assert_eq!(
            watches.pace("cam2").every,
            Duration::from_secs_f64(1.0 / KEPT_PER_SECOND)
        );
    }

    #[test]
    fn a_camera_should_be_taken_through_a_service_only_while_shown_through_it() {
        let watches = Watches::default();
        let start = Instant::now();
        watches.show_at("cam1", Some("finder"), start);
        let shown = watches.pace_at("cam1", start).through;
        let after = watches.pace_at("cam1", start + SHOWN_FOR).through;

        watches.show_at("cam1", None, start);

        assert_eq!(
            (shown, after, watches.pace_at("cam1", start).through),
            (Some("finder".to_owned()), None, None)
        );
    }

    #[test]
    fn a_camera_should_slow_down_once_no_longer_shown() {
        let watches = Watches::default();
        let start = Instant::now();
        watches.show_at("cam1", None, start);

        assert_eq!(
            watches.pace_at("cam1", start + SHOWN_FOR).every,
            Duration::from_secs_f64(1.0 / KEPT_PER_SECOND)
        );
    }

    #[test]
    fn showing_a_camera_should_wake_its_loop_once() {
        let watches = Watches::default();
        let wake = watches.pace("cam1").wake;

        watches.show("cam1", None);
        let first = futures_now(wake.notified());
        // Already shown: nothing about how it is taken changed.
        watches.show("cam1", None);
        let again = futures_now(wake.notified());
        watches.show("cam1", Some("finder"));
        let through = futures_now(wake.notified());

        assert_eq!((first, again, through), (true, false, true));
    }

    #[test]
    fn a_problem_should_last_until_a_picture_is_taken() {
        let watches = Watches::default();
        let events = watches.events();

        watches.tried("cam1", Some(MachineError::NotConnected));
        let failing = watches.problem("cam1");
        watches.tried("cam1", None);

        assert_eq!(
            (failing, watches.problem("cam1")),
            (Some(MachineError::NotConnected), None)
        );
        assert!(events.has_changed().unwrap_or(false));
    }

    /// Whether `future` is ready at once.
    fn futures_now(future: impl std::future::Future<Output = ()>) -> bool {
        let mut future = std::pin::pin!(future);
        let waker = std::task::Waker::noop();
        let mut context = std::task::Context::from_waker(waker);
        future.as_mut().poll(&mut context).is_ready()
    }
}
