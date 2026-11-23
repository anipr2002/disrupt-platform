//! Where a few signals went together over a stretch of time, thinned to what a view
//! can draw: for a rover's path, which needs each moment's x and y together, not each
//! signal's range on its own as a plot does.

use crate::{Engine, EngineError, SignalId, lock};
use std::sync::PoisonError;

/// Most signals one path may follow.
pub const MAX_PATH_SIGNALS: usize = 8;
/// Most points one path may hold.
pub const MAX_PATH_POINTS: usize = 16_384;

/// One moment of a path.
#[derive(Debug, Clone, PartialEq)]
pub struct PathPoint {
    /// When, by the first signal's sample, in nanoseconds since 1970.
    pub t_ns: i64,
    /// Each signal's value then, in the order asked: the first signal's own sample,
    /// and the others' newest at or before it. `NaN` for a gap or for nothing yet.
    pub values: Vec<f64>,
}

impl Engine {
    /// Where `signals` went from `t0_ns` to `t1_ns`, both included, as at most about
    /// `points` moments: the window is cut into `points` equal stretches, and from
    /// each the first signal's newest sample is taken, with the other signals' values
    /// at its time. A gap within a stretch is kept as a moment of its own, so a path
    /// breaks where the signal did. A stretch where the first signal has no sample
    /// gives no moment.
    ///
    /// Costs a scan of the first signal's samples in the window and a search in each
    /// other signal per moment.
    pub fn path(
        &self,
        signals: &[SignalId],
        t0_ns: i64,
        t1_ns: i64,
        points: usize,
    ) -> Result<Vec<PathPoint>, EngineError> {
        if t1_ns < t0_ns {
            return Err(EngineError::InvalidQuery(
                "a path must not end before it starts",
            ));
        }
        if points == 0 || points > MAX_PATH_POINTS {
            return Err(EngineError::InvalidQuery(
                "a path must have between 1 and 16384 points",
            ));
        }
        let Some((&first, rest)) = signals.split_first() else {
            return Err(EngineError::InvalidQuery("a path must follow a signal"));
        };
        if signals.len() > MAX_PATH_SIGNALS {
            return Err(EngineError::InvalidQuery("too many signals in one path"));
        }
        let series = self.series.read().unwrap_or_else(PoisonError::into_inner);
        let ring = |id: SignalId| {
            series
                .get(id.0 as usize)
                .map(|entry| &entry.ring)
                .ok_or(EngineError::UnknownSignal(id))
        };
        // One ring locked at a time, so two paths can never wait on each other.
        let picks = lock(ring(first)?).picks(t0_ns, t1_ns, points);
        let mut path: Vec<PathPoint> = picks
            .iter()
            .map(|sample| PathPoint {
                t_ns: sample.t_ns,
                values: vec![sample.value],
            })
            .collect();
        for &id in rest {
            let stored = lock(ring(id)?);
            for point in &mut path {
                let value = stored.value_at(point.t_ns).map_or(f64::NAN, |s| s.value);
                point.values.push(value);
            }
        }
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An engine with signals x and y, appended together at `times`.
    fn engine_with(times: &[i64], xs: &[f64], ys: &[f64]) -> (Engine, SignalId, SignalId) {
        let engine = Engine::new(1000);
        let x = engine.register("rover/pose/x", "mm");
        let y = engine.register("rover/pose/y", "mm");
        engine.append(x, times, xs).expect("x appends");
        engine.append(y, times, ys).expect("y appends");
        (engine, x, y)
    }

    #[test]
    fn path_should_pair_each_moment_of_x_with_y_then() {
        let (engine, x, y) = engine_with(&[10, 20, 30], &[1.0, 2.0, 3.0], &[-1.0, -2.0, -3.0]);

        let path = engine.path(&[x, y], 0, 100, 100).expect("a path");

        assert_eq!(
            path,
            [
                PathPoint {
                    t_ns: 10,
                    values: vec![1.0, -1.0]
                },
                PathPoint {
                    t_ns: 20,
                    values: vec![2.0, -2.0]
                },
                PathPoint {
                    t_ns: 30,
                    values: vec![3.0, -3.0]
                },
            ]
        );
    }

    #[test]
    fn path_should_keep_the_newest_sample_of_each_stretch() {
        let times: Vec<i64> = (0..100).collect();
        let xs: Vec<f64> = (0..100).map(f64::from).collect();
        let (engine, x, y) = engine_with(&times, &xs, &xs);

        let path = engine.path(&[x, y], 0, 99, 4).expect("a path");

        let at: Vec<i64> = path.iter().map(|p| p.t_ns).collect();
        assert_eq!(at, [24, 49, 74, 99]);
    }

    #[test]
    fn path_should_keep_a_gap_inside_a_stretch() {
        let (engine, x, y) = engine_with(
            &[0, 1, 2, 3],
            &[1.0, f64::NAN, 3.0, 4.0],
            &[1.0, f64::NAN, 3.0, 4.0],
        );

        let path = engine.path(&[x, y], 0, 3, 1).expect("a path");

        assert_eq!(path.len(), 2);
        assert!(path[0].values[0].is_nan());
        assert_eq!(path[1].t_ns, 3);
    }

    #[test]
    fn path_should_give_nan_for_a_signal_with_nothing_yet() {
        let engine = Engine::new(10);
        let x = engine.register("x", "mm");
        let theta = engine.register("theta", "°");
        engine.append(x, &[5], &[1.0]).expect("x appends");
        engine.append(theta, &[9], &[90.0]).expect("theta appends");

        let path = engine.path(&[x, theta], 0, 10, 10).expect("a path");

        assert_eq!(path.len(), 1);
        assert!(path[0].values[1].is_nan());
    }

    #[test]
    fn path_should_leave_out_what_is_outside_the_window() {
        let (engine, x, y) = engine_with(&[1, 50, 99], &[1.0, 2.0, 3.0], &[0.0; 3]);

        let path = engine.path(&[x, y], 40, 60, 10).expect("a path");

        assert_eq!(path.iter().map(|p| p.t_ns).collect::<Vec<_>>(), [50]);
    }

    #[test]
    fn path_should_reject_a_window_that_ends_before_it_starts() {
        let (engine, x, y) = engine_with(&[1], &[1.0], &[1.0]);

        assert!(engine.path(&[x, y], 10, 5, 10).is_err());
    }

    #[test]
    fn path_should_reject_no_points() {
        let (engine, x, y) = engine_with(&[1], &[1.0], &[1.0]);

        assert!(engine.path(&[x, y], 0, 5, 0).is_err());
    }

    #[test]
    fn path_should_reject_no_signals() {
        let engine = Engine::new(10);

        assert!(engine.path(&[], 0, 5, 10).is_err());
    }

    #[test]
    fn path_should_reject_an_unknown_signal() {
        let (engine, x, _) = engine_with(&[1], &[1.0], &[1.0]);

        assert!(matches!(
            engine.path(&[x, SignalId(99)], 0, 5, 10),
            Err(EngineError::UnknownSignal(SignalId(99)))
        ));
    }

    #[test]
    fn path_should_hold_no_more_points_than_the_window_has_nanoseconds() {
        let (engine, x, y) = engine_with(&[0, 1, 2], &[1.0, 2.0, 3.0], &[0.0; 3]);

        let path = engine.path(&[x, y], 0, 2, 1000).expect("a path");

        assert_eq!(path.len(), 3);
    }
}
