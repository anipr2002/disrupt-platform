//! Pacing a move for an arm whose driver ignores the speed limit (see `drivers.rs`).
//!
//! Such a driver takes a joint target as a setpoint and lets its motors pull the joint
//! there as fast as they will: the Unitree G1's arms under their community driver do,
//! and a 30° jog then snaps in about a tenth of a second whatever limit was sent. So
//! this app moves the setpoint itself. It lays the move out as the arm would if it kept
//! to the limit (between each pair of waypoints every joint goes straight, all arriving
//! together, the one that goes furthest speeding up at the limit's acceleration to its
//! speed and slowing to rest at the waypoint), and sends where that puts the joints
//! every [`STEP_EVERY`], with `MoveToJointPositions`, one call at a time.
//!
//! - The setpoint never moves faster than the limit. Each step advances the layout by
//!   the time since the last was sent, but never by more than [`LONGEST_STEP`], so a
//!   step that takes long to answer (a slow link, the driver taking the arms over) slows
//!   the move rather than making the next step a jump. Steps can reach the arm less
//!   evenly than they leave: one that is late arrives closer to the next. So each step
//!   also gives up as much time as the last one's round trip took beyond the quickest
//!   round trip of the move, which is at most how much later than usual that one
//!   arrived, if the quickest was as quick both ways.
//! - A stop ends the pacing before the next step: the arm holds at the last setpoint
//!   sent, which is at most one step on, a fifth of a degree at 10 °/s.
//! - A lost connection ends it the same way. Nothing is sent after it, so the arm holds
//!   where the last step left it: no step depends on another arriving.
//! - The waypoints are exactly the plan's, so what runs is the path shown.
//!
//! Nothing here touches the machine: [`run`] is handed the call that sends a step, so
//! the layout and the loop are tested without one.

use std::future::Future;
use std::time::Duration;

use tokio::time::{Instant, MissedTickBehavior};

use crate::MachineError;
use crate::limit::MoveLimit;

/// How often a step is sent: as often as the G1's driver writes its motors' setpoints.
pub const STEP_EVERY: Duration = Duration::from_millis(20);
/// The most of the move one step may stand for, however long since the last.
pub(crate) const LONGEST_STEP: Duration = Duration::from_millis(40);

/// A move of one joint's worth of distance at most `speed`, speeding up and slowing
/// down at `accel`: how far along it is at a time.
#[derive(Debug, Clone, Copy)]
struct Trapezoid {
    distance: f64,
    speed: f64,
    accel: f64,
}

impl Trapezoid {
    /// How long speeding up takes, and the top speed reached.
    fn ramp(&self) -> (f64, f64) {
        if self.distance * self.accel >= self.speed * self.speed {
            (self.speed / self.accel, self.speed)
        } else {
            let t = (self.distance / self.accel).sqrt();
            (t, self.accel * t)
        }
    }

    fn duration(&self) -> f64 {
        if self.distance <= 0.0 {
            return 0.0;
        }
        let (ramp, top) = self.ramp();
        2.0 * ramp + (self.distance - top * ramp) / top
    }

    /// How far along, from 0 to 1, at `t` seconds.
    fn fraction(&self, t: f64) -> f64 {
        let total = self.duration();
        if total <= 0.0 || t >= total {
            return 1.0;
        }
        let (ramp, top) = self.ramp();
        let covered = if t < ramp {
            0.5 * self.accel * t * t
        } else if t < total - ramp {
            0.5 * top * ramp + top * (t - ramp)
        } else {
            let left = total - t;
            self.distance - 0.5 * self.accel * left * left
        };
        (covered / self.distance).clamp(0.0, 1.0)
    }
}

/// One straight move between two waypoints.
#[derive(Debug, Clone)]
struct Stretch {
    from: Vec<f64>,
    to: Vec<f64>,
    profile: Trapezoid,
}

/// A move through waypoints laid out at a speed limit: where the joints are at each
/// moment of it.
#[derive(Debug, Clone)]
pub(crate) struct Paced {
    stretches: Vec<Stretch>,
}

impl Paced {
    /// Lays out a move through `waypoints`, the first where the arm stands, each in
    /// the arm's own units, no faster than `limit`.
    pub(crate) fn new(waypoints: &[Vec<f64>], limit: MoveLimit) -> Self {
        let stretches = waypoints
            .windows(2)
            .map(|pair| {
                let (from, to) = (&pair[0], &pair[1]);
                let distance = from
                    .iter()
                    .zip(to)
                    .map(|(a, b)| (b - a).abs())
                    .fold(0.0, f64::max);
                Stretch {
                    from: from.clone(),
                    to: to.clone(),
                    profile: Trapezoid {
                        distance,
                        speed: limit.speed_deg_s,
                        accel: limit.accel_deg_s2,
                    },
                }
            })
            .collect();
        Self { stretches }
    }

    /// How long the move takes, unhurried by slow answers, in seconds.
    pub(crate) fn duration(&self) -> f64 {
        self.stretches.iter().map(|s| s.profile.duration()).sum()
    }

    /// Where the joints are `t` seconds into the move.
    pub(crate) fn at(&self, mut t: f64) -> Vec<f64> {
        for stretch in &self.stretches {
            let d = stretch.profile.duration();
            if t < d {
                let f = stretch.profile.fraction(t);
                return stretch
                    .from
                    .iter()
                    .zip(&stretch.to)
                    .map(|(a, b)| a + (b - a) * f)
                    .collect();
            }
            t -= d;
        }
        self.stretches
            .last()
            .map(|s| s.to.clone())
            .unwrap_or_default()
    }
}

/// The setpoints a move through `waypoints` at `limit` is sent as, one every
/// [`STEP_EVERY`] with every answer prompt: for checking a pace without a machine.
pub fn steps_of(waypoints: &[Vec<f64>], limit: MoveLimit) -> Vec<Vec<f64>> {
    let paced = Paced::new(waypoints, limit);
    let total = paced.duration();
    let every = STEP_EVERY.as_secs_f64();
    let mut steps = Vec::new();
    let mut t = 0.0;
    loop {
        t = (t + every).min(total);
        steps.push(paced.at(t));
        if t >= total {
            return steps;
        }
    }
}

/// Sends `paced` as steps with `send`, one at a time, every [`STEP_EVERY`], and
/// finishes once the last waypoint is sent. Before each step it asks `halted`, and
/// ends with [`MachineError::Stopped`] once that says yes, sending nothing more. A
/// step that fails ends the move with its error.
pub(crate) async fn run<F, Fut>(
    paced: &Paced,
    method: &str,
    halted: impl Fn() -> bool,
    mut send: F,
) -> Result<(), MachineError>
where
    F: FnMut(Vec<f64>) -> Fut,
    Fut: Future<Output = Result<(), MachineError>>,
{
    let total = paced.duration();
    let mut ticker = tokio::time::interval(STEP_EVERY);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    // The first tick is at once, and the move starts from it.
    ticker.tick().await;
    let mut last = Instant::now();
    // How much longer the last step's round trip was than the quickest seen in this
    // move: at most how much later than usual it reached the arm, which brings the
    // next step that much closer to it there.
    let mut late = Duration::ZERO;
    let mut quickest: Option<Duration> = None;
    let mut t = 0.0;
    loop {
        ticker.tick().await;
        let now = Instant::now();
        let since = now.duration_since(last).saturating_sub(late);
        t = (t + since.min(LONGEST_STEP).as_secs_f64()).min(total);
        last = now;
        if halted() {
            return Err(MachineError::Stopped {
                method: method.to_owned(),
            });
        }
        send(paced.at(t)).await?;
        let round_trip = now.elapsed();
        let fastest = *quickest.get_or_insert(round_trip);
        quickest = Some(fastest.min(round_trip));
        late = round_trip.saturating_sub(fastest.min(round_trip));
        if t >= total {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    fn limit(speed: f64) -> MoveLimit {
        MoveLimit::new(speed).unwrap()
    }

    /// The fastest any joint's setpoint goes between consecutive steps, a step being
    /// [`STEP_EVERY`] apart, in units a second.
    fn fastest(steps: &[Vec<f64>]) -> f64 {
        steps
            .windows(2)
            .flat_map(|pair| pair[0].iter().zip(&pair[1]).map(|(a, b)| (b - a).abs()))
            .fold(0.0, f64::max)
            / STEP_EVERY.as_secs_f64()
    }

    #[test]
    fn steps_should_never_move_a_joint_faster_than_the_limit() {
        let waypoints = vec![
            vec![0.0, 0.0, 0.0],
            vec![30.0, -10.0, 5.0],
            vec![-20.0, 40.0, 5.0],
        ];
        let steps = steps_of(&waypoints, limit(10.0));
        assert!(fastest(&steps) <= 10.0 + 1e-9, "{}", fastest(&steps));
    }

    #[test]
    fn steps_should_reach_the_top_speed_on_a_long_move() {
        let steps = steps_of(&[vec![0.0], vec![30.0]], limit(10.0));
        assert!(fastest(&steps) > 9.9, "{}", fastest(&steps));
    }

    #[test]
    fn steps_should_pass_through_every_waypoint_and_end_on_the_last() {
        let waypoints = vec![vec![0.0, 0.0], vec![4.0, 2.0], vec![4.0, 10.0]];
        let paced = Paced::new(&waypoints, limit(10.0));
        let first = paced.stretches[0].profile.duration();
        let at = paced.at(first);
        assert!(
            (at[0] - 4.0).abs() < 1e-9 && (at[1] - 2.0).abs() < 1e-9,
            "{at:?}"
        );
        let steps = steps_of(&waypoints, limit(10.0));
        assert_eq!(steps.last(), Some(&vec![4.0, 10.0]));
    }

    #[test]
    fn steps_should_go_straight_between_waypoints_with_every_joint_arriving_together() {
        let paced = Paced::new(&[vec![0.0, 0.0], vec![20.0, -10.0]], limit(10.0));
        for i in 0..20 {
            let at = paced.at(paced.duration() * f64::from(i) / 20.0);
            assert!((at[1] + at[0] / 2.0).abs() < 1e-9, "{at:?}");
        }
    }

    #[test]
    fn a_move_should_take_as_long_as_its_limit_says() {
        // 90° at 10 °/s with 20 °/s²: half a second up, half down, 8.5 s between.
        let paced = Paced::new(&[vec![0.0], vec![90.0]], limit(10.0));
        assert!(
            (paced.duration() - 9.5).abs() < 1e-9,
            "{}",
            paced.duration()
        );
        // 2° never reaches the top speed: a triangle of two halves of sqrt(2 / 20) s.
        let short = Paced::new(&[vec![0.0], vec![2.0]], limit(10.0));
        assert!((short.duration() - 2.0 * 0.1f64.sqrt()).abs() < 1e-9);
    }

    #[test]
    fn a_waypoint_where_the_arm_already_is_should_take_no_time() {
        let paced = Paced::new(&[vec![5.0], vec![5.0]], limit(10.0));
        assert_eq!(paced.duration(), 0.0);
        assert_eq!(
            steps_of(&[vec![5.0], vec![5.0]], limit(10.0)),
            vec![vec![5.0]]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn run_should_send_every_step_and_end_on_the_last_waypoint() {
        let paced = Paced::new(&[vec![0.0], vec![1.0]], limit(10.0));
        let sent = Arc::new(Mutex::new(Vec::new()));
        let into = sent.clone();
        run(
            &paced,
            "MoveToJointPositions",
            || false,
            move |step| {
                into.lock().unwrap().push(step);
                async { Ok(()) }
            },
        )
        .await
        .unwrap();
        let sent = sent.lock().unwrap();
        assert_eq!(sent.last(), Some(&vec![1.0]));
        assert!(sent.len() >= 2, "{sent:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn run_should_send_nothing_more_once_halted() {
        let paced = Paced::new(&[vec![0.0], vec![90.0]], limit(10.0));
        let count = Arc::new(AtomicUsize::new(0));
        let counted = count.clone();
        let seen = count.clone();
        let outcome = run(
            &paced,
            "MoveToJointPositions",
            move || seen.load(Ordering::SeqCst) >= 5,
            move |_| {
                counted.fetch_add(1, Ordering::SeqCst);
                async { Ok(()) }
            },
        )
        .await;
        assert!(
            matches!(outcome, Err(MachineError::Stopped { .. })),
            "{outcome:?}"
        );
        assert_eq!(count.load(Ordering::SeqCst), 5);
    }

    #[tokio::test(start_paused = true)]
    async fn run_should_end_with_a_steps_error() {
        let paced = Paced::new(&[vec![0.0], vec![90.0]], limit(10.0));
        let outcome = run(
            &paced,
            "MoveToJointPositions",
            || false,
            |_| async {
                Err(MachineError::Call {
                    method: "MoveToJointPositions".to_owned(),
                    reason: "joint out of range".to_owned(),
                })
            },
        )
        .await;
        assert!(
            matches!(outcome, Err(MachineError::Call { .. })),
            "{outcome:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_answer_should_slow_the_move_rather_than_make_the_next_step_a_jump() {
        let paced = Paced::new(&[vec![0.0], vec![90.0]], limit(10.0));
        let sent = Arc::new(Mutex::new(Vec::<f64>::new()));
        let into = sent.clone();
        let outcome = run(
            &paced,
            "MoveToJointPositions",
            || false,
            move |step| {
                let into = into.clone();
                async move {
                    let n = {
                        let mut sent = into.lock().unwrap();
                        sent.push(step[0]);
                        sent.len()
                    };
                    // The fifth step takes a second to be answered.
                    if n == 5 {
                        tokio::time::sleep(Duration::from_secs(1)).await;
                    }
                    if n >= 12 {
                        return Err(MachineError::Stopped {
                            method: String::new(),
                        });
                    }
                    Ok(())
                }
            },
        )
        .await;
        assert!(outcome.is_err());
        let sent = sent.lock().unwrap();
        let biggest = sent.windows(2).map(|w| w[1] - w[0]).fold(0.0, f64::max);
        // At most 40 ms of the move in one step, at most 10 °/s: 0.4°.
        assert!(
            biggest <= 10.0 * LONGEST_STEP.as_secs_f64() + 1e-9,
            "{sent:?}"
        );
    }
}
