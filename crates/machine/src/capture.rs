//! Taking every camera's pictures on its own, while a machine is connected and
//! something wants them.
//!
//! Each camera has a loop of its own that asks it for a picture over and over, keeps
//! each one (see the `pictures` module) and so has it written into the recording.
//!
//! A machine on this computer, reached at a loopback address, has every camera taken
//! whether or not anyone is looking, so a camera nobody was watching still shows what
//! it saw when the operator scrolls back to the moment something went wrong: there is
//! no link to fill. Over a network a camera is taken only while something wants it,
//! since each picture crosses the same radio as the commands and readings, and a
//! robot's cameras can fill Wi-Fi by themselves: while a renderer shows it live, while a panel says it has
//! it on screen ([`crate::Viewer`]), or while a recording by hand is on
//! ([`crate::Connector::record_cameras`]), which records every camera. Otherwise its
//! loop waits, asking nothing, until one of those wakes it.
//!
//! A camera taken but not shown live is taken [`KEPT_PER_SECOND`] times a second,
//! enough to see what happened at a moment to a tenth of a second without loading the
//! robot's computer or the disk with pictures nobody may look at. A camera shown live,
//! on Control or under the plots, is taken as fast as it answers, up to
//! [`SHOWN_PER_SECOND`]. Shown through a vision service, it is taken through that
//! service instead, with what the service found in each picture.
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use tokio::sync::Notify;

use crate::MachineError;
use crate::connector::Current;

/// Pictures a second each camera is taken at while it is wanted but not shown live.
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

/// Which cameras are wanted and shown live, how each is taken, and why the last try
/// failed.
pub(crate) struct Watches {
    cameras: Mutex<Cameras>,
    /// Bumped whenever a picture is kept or a camera fails or recovers, so a request
    /// waiting for a picture, or the recorder, wakes.
    events: tokio::sync::watch::Sender<u64>,
}

/// What wants each camera taken.
#[derive(Default)]
struct Cameras {
    each: HashMap<String, Watch>,
    /// The cameras each viewer, such as one renderer's connection, has on screen.
    on_screen: HashMap<u64, HashSet<String>>,
    /// Set while the machine is on this computer: every camera is taken.
    nearby: bool,
    /// Set while a recording by hand is on: every camera is taken.
    recording: bool,
}

impl Cameras {
    /// Whether `camera` is to be taken at all at `now`.
    fn wanted(&self, camera: &str, now: Instant) -> bool {
        self.nearby
            || self.recording
            || self.on_screen.values().any(|shown| shown.contains(camera))
            || self.each.get(camera).is_some_and(|watch| watch.shown(now))
    }

    /// Wakes the loop of every camera, to work out again how it is taken.
    fn wake_all(&self) {
        for watch in self.each.values() {
            watch.wake.notify_one();
        }
    }
}

#[derive(Default)]
struct Watch {
    shown_until: Option<Instant>,
    /// The vision service to take pictures through while shown.
    through: Option<String>,
    /// Why the last try failed, until one succeeds.
    problem: Option<MachineError>,
    /// Wakes the camera's loop when it is newly wanted or shown, to go at once.
    wake: Arc<Notify>,
}

impl Watch {
    fn shown(&self, now: Instant) -> bool {
        self.shown_until.is_some_and(|until| until > now)
    }
}

/// How a camera's loop takes its next picture.
pub(crate) struct Pace {
    /// The time from one picture to the next; `None` while nothing wants the camera.
    pub(crate) every: Option<Duration>,
    /// The vision service to take it through, if any.
    pub(crate) through: Option<String>,
    /// Notified when the camera is newly wanted or shown.
    pub(crate) wake: Arc<Notify>,
}

impl Default for Watches {
    fn default() -> Self {
        Self {
            cameras: Mutex::new(Cameras::default()),
            events: tokio::sync::watch::Sender::new(0),
        }
    }
}

impl Watches {
    fn cameras(&self) -> std::sync::MutexGuard<'_, Cameras> {
        self.cameras.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Notes that `camera` is shown live now, through the vision service `through` if
    /// one is named, and wakes its loop if that changes how it is taken. Says whether
    /// the camera was being taken already.
    pub(crate) fn show(&self, camera: &str, through: Option<&str>) -> bool {
        self.show_at(camera, through, Instant::now())
    }

    fn show_at(&self, camera: &str, through: Option<&str>, now: Instant) -> bool {
        let mut cameras = self.cameras();
        let was_wanted = cameras.wanted(camera, now);
        let watch = cameras.each.entry(camera.to_owned()).or_default();
        let was_shown = watch.shown(now);
        let changed = !was_shown || watch.through.as_deref() != through;
        watch.shown_until = Some(now + SHOWN_FOR);
        watch.through = through.map(str::to_owned);
        if changed {
            watch.wake.notify_one();
        }
        was_wanted
    }

    /// Notes that `viewer` has exactly `cameras` on screen, and wakes the loop of each
    /// that was not wanted before.
    pub(crate) fn on_screen(&self, viewer: u64, cameras: HashSet<String>) {
        let mut all = self.cameras();
        let now = Instant::now();
        let newly: Vec<String> = cameras
            .iter()
            .filter(|camera| !all.wanted(camera, now))
            .cloned()
            .collect();
        if cameras.is_empty() {
            all.on_screen.remove(&viewer);
        } else {
            all.on_screen.insert(viewer, cameras);
        }
        for camera in newly {
            all.each.entry(camera).or_default().wake.notify_one();
        }
    }

    /// Forgets what `viewer` had on screen, as it has gone.
    pub(crate) fn forget_viewer(&self, viewer: u64) {
        self.cameras().on_screen.remove(&viewer);
    }

    /// Notes whether the machine is on this computer, where every camera is taken.
    pub(crate) fn set_nearby(&self, nearby: bool) {
        let mut cameras = self.cameras();
        cameras.nearby = nearby;
        if nearby {
            cameras.wake_all();
        }
    }

    /// Whether the machine is on this computer, where every camera is taken.
    pub(crate) fn nearby(&self) -> bool {
        self.cameras().nearby
    }

    /// Notes whether a recording by hand is on, which takes every camera.
    pub(crate) fn set_recording(&self, recording: bool) {
        let mut cameras = self.cameras();
        cameras.recording = recording;
        if recording {
            cameras.wake_all();
        }
    }

    /// How `camera` is to be taken next.
    pub(crate) fn pace(&self, camera: &str) -> Pace {
        self.pace_at(camera, Instant::now())
    }

    fn pace_at(&self, camera: &str, now: Instant) -> Pace {
        let mut cameras = self.cameras();
        let wanted = cameras.wanted(camera, now);
        let watch = cameras.each.entry(camera.to_owned()).or_default();
        let shown = watch.shown(now);
        Pace {
            every: if shown {
                Some(Duration::from_secs_f64(1.0 / SHOWN_PER_SECOND))
            } else if wanted {
                Some(Duration::from_secs_f64(1.0 / KEPT_PER_SECOND))
            } else {
                None
            },
            through: if shown { watch.through.clone() } else { None },
            wake: Arc::clone(&watch.wake),
        }
    }

    /// Notes how the last try to take `camera` went: `None` when it gave a picture.
    pub(crate) fn tried(&self, camera: &str, problem: Option<MachineError>) {
        let changed = {
            let mut cameras = self.cameras();
            let watch = cameras.each.entry(camera.to_owned()).or_default();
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
        self.cameras()
            .each
            .get(camera)
            .and_then(|w| w.problem.clone())
    }

    /// Wakes everything waiting for a picture.
    pub(crate) fn bump(&self) {
        self.events.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// Changes whenever a picture is kept or a camera fails or recovers.
    pub(crate) fn events(&self) -> tokio::sync::watch::Receiver<u64> {
        self.events.subscribe()
    }

    /// Forgets every camera, as another machine is connected to. What viewers have on
    /// screen and whether a recording by hand is on stay: they are of this app, by the
    /// cameras' names, not of the machine.
    pub(crate) fn clear(&self) {
        {
            let mut cameras = self.cameras();
            cameras.each.clear();
            cameras.nearby = false;
        }
        self.bump();
    }
}

/// Takes `camera`'s pictures for as long as the task runs: the connection drops it.
pub(crate) async fn capture_forever(current: Current, camera: String) {
    let mut last: Option<Instant> = None;
    loop {
        let pace = current.watches().pace(&camera);
        let Some(every) = pace.every else {
            // Nothing wants it: nothing is asked of the camera until something does.
            pace.wake.notified().await;
            continue;
        };
        if let Some(last) = last {
            tokio::select! {
                () = tokio::time::sleep_until((last + every).into()) => {}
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

    const KEPT: Option<Duration> = Some(Duration::from_millis(100));
    const SHOWN: Option<Duration> = Some(Duration::from_nanos(33_333_333));

    #[test]
    fn a_camera_nothing_wants_should_not_be_taken() {
        let watches = Watches::default();

        assert_eq!(watches.pace("cam1").every, None);
    }

    #[test]
    fn a_camera_should_go_faster_while_shown() {
        let watches = Watches::default();
        watches.set_nearby(true);
        let before = watches.pace("cam1").every;

        watches.show("cam1", None);

        assert_eq!((before, watches.pace("cam1").every), (KEPT, SHOWN));
        assert_eq!(watches.pace("cam2").every, KEPT);
    }

    #[test]
    fn a_camera_shown_should_be_taken_though_nothing_else_wants_it() {
        let watches = Watches::default();

        watches.show("cam1", None);

        assert_eq!(watches.pace("cam1").every, SHOWN);
    }

    #[test]
    fn every_camera_should_be_taken_on_this_computer() {
        let watches = Watches::default();

        watches.set_nearby(true);

        assert_eq!(watches.pace("cam1").every, KEPT);
    }

    #[test]
    fn a_camera_on_screen_should_be_taken_until_it_is_not() {
        let watches = Watches::default();

        watches.on_screen(1, HashSet::from(["cam1".to_owned()]));
        let on = (watches.pace("cam1").every, watches.pace("cam2").every);
        watches.on_screen(1, HashSet::new());

        assert_eq!((on, watches.pace("cam1").every), ((KEPT, None), None));
    }

    #[test]
    fn a_camera_should_stay_on_screen_while_another_viewer_has_it() {
        let watches = Watches::default();
        watches.on_screen(1, HashSet::from(["cam1".to_owned()]));
        watches.on_screen(2, HashSet::from(["cam1".to_owned()]));

        watches.forget_viewer(1);

        assert_eq!(watches.pace("cam1").every, KEPT);
    }

    #[test]
    fn a_camera_should_stop_being_taken_once_its_viewer_has_gone() {
        let watches = Watches::default();
        watches.on_screen(1, HashSet::from(["cam1".to_owned()]));

        watches.forget_viewer(1);

        assert_eq!(watches.pace("cam1").every, None);
    }

    #[test]
    fn every_camera_should_be_taken_while_a_recording_by_hand_is_on() {
        let watches = Watches::default();

        watches.set_recording(true);
        let recording = watches.pace("cam1").every;
        watches.set_recording(false);

        assert_eq!((recording, watches.pace("cam1").every), (KEPT, None));
    }

    #[test]
    fn another_machine_should_keep_what_is_on_screen_and_recorded() {
        let watches = Watches::default();
        watches.on_screen(1, HashSet::from(["cam1".to_owned()]));
        watches.set_recording(true);
        watches.set_nearby(true);

        watches.clear();
        watches.set_recording(false);

        assert_eq!(
            (watches.pace("cam1").every, watches.pace("cam2").every),
            (KEPT, None)
        );
    }

    #[test]
    fn showing_a_camera_should_say_whether_it_was_taken_already() {
        let watches = Watches::default();
        watches.on_screen(1, HashSet::from(["cam2".to_owned()]));

        let first = watches.show("cam1", None);
        let again = watches.show("cam1", None);

        assert_eq!(
            (first, again, watches.show("cam2", None)),
            (false, true, true)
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
        watches.set_nearby(true);
        let start = Instant::now();
        watches.show_at("cam1", None, start);

        assert_eq!(watches.pace_at("cam1", start + SHOWN_FOR).every, KEPT);
    }

    #[test]
    fn a_camera_should_rest_once_no_longer_shown_and_not_wanted() {
        let watches = Watches::default();
        let start = Instant::now();
        watches.show_at("cam1", None, start);

        assert_eq!(watches.pace_at("cam1", start + SHOWN_FOR).every, None);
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
    fn putting_a_camera_on_screen_should_wake_its_loop_once() {
        let watches = Watches::default();
        let wake = watches.pace("cam1").wake;

        watches.on_screen(1, HashSet::from(["cam1".to_owned()]));
        let first = futures_now(wake.notified());
        // Already wanted: nothing about how it is taken changed.
        watches.on_screen(2, HashSet::from(["cam1".to_owned()]));
        let again = futures_now(wake.notified());

        assert_eq!((first, again), (true, false));
    }

    #[test]
    fn a_recording_by_hand_should_wake_every_loop() {
        let watches = Watches::default();
        let wakes = [watches.pace("cam1").wake, watches.pace("cam2").wake];

        watches.set_recording(true);

        assert!(wakes.iter().all(|wake| futures_now(wake.notified())));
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
