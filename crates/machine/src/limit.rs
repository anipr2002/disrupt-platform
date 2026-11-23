//! How fast an arm may go when it runs a plan: a ceiling on every joint's speed and
//! acceleration, kept for each machine and sent with every run.
//!
//! Every run of a plan hands the arm `MoveThroughJointPositions` with `options` set to
//! this limit (see `motion.rs`), whoever runs it, so nothing runs a plan at whatever its
//! driver defaults to. The operator sets the limit for each machine; an agent may ask
//! for slower, never faster ([`MoveLimit::slower`]).
//!
//! The limit is a request to the arm's driver, and a driver may ignore it:
//! viam-server 1.16.0's own fake and simulated arms do, the Universal Robots driver
//! honours it, the uFactory driver honours a single speed and acceleration
//! (`docs/learnings.md`, 2026-11-23). It is not a safety function: the controller's own
//! limits and stops are.
//!
//! A limit is kept only while the app runs. Every machine starts at
//! [`DEFAULT_SPEED`], so a limit raised for one session never outlives it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use serde::Serialize;

use crate::MachineError;
use crate::proto::viam::component::arm;

/// The speed limit every machine starts at, in degrees a second for each joint.
///
/// Slow enough for a first session beside an industrial arm. A joint one metre from the
/// tool turns it at about 175 mm/s at this speed, under the 250 mm/s that ISO 10218
/// allows a robot in manual reduced speed; a 90° turn takes nine seconds, time enough to
/// see it go wrong and press Stop.
pub const DEFAULT_SPEED: f64 = 10.0;
/// A joint's acceleration limit, as a multiple of its speed limit, per second: every
/// joint reaches its top speed in half a second, and slows from it in as long.
pub const ACCELERATION_PER_SPEED: f64 = 2.0;
/// The lowest speed limit there may be, in degrees a second.
pub const SLOWEST: f64 = 0.1;
/// The highest speed limit there may be, in degrees a second: the top speed of the
/// fastest joints of small industrial arms.
pub const FASTEST: f64 = 180.0;

/// The fastest any joint of an arm may go on a run.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct MoveLimit {
    /// Degrees a second.
    pub speed_deg_s: f64,
    /// Degrees a second squared: [`ACCELERATION_PER_SPEED`] times the speed.
    pub accel_deg_s2: f64,
}

impl Default for MoveLimit {
    fn default() -> Self {
        Self::at(DEFAULT_SPEED)
    }
}

impl MoveLimit {
    fn at(speed_deg_s: f64) -> Self {
        Self {
            speed_deg_s,
            accel_deg_s2: speed_deg_s * ACCELERATION_PER_SPEED,
        }
    }

    /// A limit of `speed_deg_s` degrees a second. Fails unless it is from [`SLOWEST`] to
    /// [`FASTEST`].
    pub fn new(speed_deg_s: f64) -> Result<Self, MachineError> {
        if !(SLOWEST..=FASTEST).contains(&speed_deg_s) {
            return Err(MachineError::InvalidCommand {
                reason: format!(
                    "a speed limit must be from {SLOWEST} to {FASTEST} °/s, not {speed_deg_s}"
                ),
            });
        }
        Ok(Self::at(speed_deg_s))
    }

    /// This limit, or a slower one when `asked` is slower. Asking for faster keeps this
    /// one: what the operator set is never exceeded. Fails when `asked` is no speed at
    /// all, or below [`SLOWEST`].
    pub fn slower(self, asked: Option<f64>) -> Result<Self, MachineError> {
        match asked {
            None => Ok(self),
            Some(speed) if speed >= self.speed_deg_s => Ok(self),
            Some(speed) => Self::new(speed),
        }
    }

    /// What the arm is sent: both ceilings, for every joint alike.
    pub(crate) fn options(self) -> arm::v1::MoveOptions {
        arm::v1::MoveOptions {
            max_vel_degs_per_sec: Some(self.speed_deg_s),
            max_acc_degs_per_sec2: Some(self.accel_deg_s2),
            ..Default::default()
        }
    }
}

/// The limit set for each machine, by its address, shared with the futures a connector
/// hands out.
#[derive(Clone, Default)]
pub(crate) struct Limits(Arc<Mutex<HashMap<String, MoveLimit>>>);

impl Limits {
    /// The limit for the machine at `address`: the one set, or the default.
    pub(crate) fn of(&self, address: &str) -> MoveLimit {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(address)
            .copied()
            .unwrap_or_default()
    }

    /// Sets the limit for the machine at `address`.
    pub(crate) fn set(&self, address: &str, limit: MoveLimit) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(address.to_owned(), limit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_should_be_ten_degrees_a_second_reached_in_half_a_second() {
        let limit = MoveLimit::default();

        assert_eq!(limit.speed_deg_s, 10.0);
        assert_eq!(limit.accel_deg_s2, 20.0);
    }

    #[test]
    fn new_should_refuse_a_speed_above_the_fastest() {
        assert!(matches!(
            MoveLimit::new(FASTEST + 1.0),
            Err(MachineError::InvalidCommand { .. })
        ));
    }

    #[test]
    fn new_should_refuse_a_speed_below_the_slowest() {
        assert!(MoveLimit::new(0.0).is_err());
        assert!(MoveLimit::new(-5.0).is_err());
    }

    #[test]
    fn new_should_refuse_a_speed_that_is_not_a_number() {
        assert!(MoveLimit::new(f64::NAN).is_err());
        assert!(MoveLimit::new(f64::INFINITY).is_err());
    }

    #[test]
    fn new_should_set_the_acceleration_from_the_speed() {
        let limit = MoveLimit::new(25.0).expect("a speed in range");

        assert_eq!(limit.accel_deg_s2, 50.0);
    }

    #[test]
    fn slower_should_keep_the_limit_when_asked_for_faster() {
        let limit = MoveLimit::new(10.0).expect("a speed in range");

        assert_eq!(limit.slower(Some(90.0)).expect("kept"), limit);
    }

    #[test]
    fn slower_should_lower_the_limit_when_asked_for_slower() {
        let limit = MoveLimit::new(10.0).expect("a speed in range");

        let slower = limit.slower(Some(4.0)).expect("slower");

        assert_eq!(slower.speed_deg_s, 4.0);
        assert_eq!(slower.accel_deg_s2, 8.0);
    }

    #[test]
    fn slower_should_refuse_a_speed_that_is_no_speed() {
        let limit = MoveLimit::default();

        assert!(limit.slower(Some(0.0)).is_err());
        assert!(limit.slower(Some(f64::NAN)).is_err());
    }

    #[test]
    fn options_should_carry_both_ceilings_for_every_joint() {
        let options = MoveLimit::new(12.5).expect("a speed in range").options();

        assert_eq!(options.max_vel_degs_per_sec, Some(12.5));
        assert_eq!(options.max_acc_degs_per_sec2, Some(25.0));
        assert!(options.max_vel_degs_per_sec_joints.is_empty());
        assert_eq!(options.max_tcp_speed, None);
    }

    #[test]
    fn limits_should_keep_one_for_each_machine() {
        let limits = Limits::default();
        let fast = MoveLimit::new(40.0).expect("a speed in range");

        limits.set("abb.local:8080", fast);

        assert_eq!(limits.of("abb.local:8080"), fast);
        assert_eq!(limits.of("rover.local:8080"), MoveLimit::default());
    }
}
