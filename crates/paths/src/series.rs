//! Plot's functions over a series of samples: `@delta`, `@derivative`, `@integral` and
//! `@timedelta`, with the functions of one number that may follow them.
//!
//! Each sample is a time in nanoseconds and a value, given in the order Plot draws them.
//! The first sample gives no point, since there is nothing before it. With a filter in the
//! path, only messages that match are samples, so consecutive samples are consecutive
//! matches, as Foxglove's documentation says.
//!
//! `@delta`, `@derivative` and `@timedelta` take each sample against the one just before,
//! whatever it held, and give no point where the result is not a finite number (a
//! derivative over no time, a value that was NaN). `@integral` follows Foxglove's stricter
//! rule: a sample whose value is not finite, whose time is before the last one taken, or
//! that would make the total overflow is skipped, and the next sample is taken against the
//! last one that was not.

use crate::Variables;
use crate::function::{Arith, Function, Scalar, SeriesKind};
use crate::syntax::Then;

/// A function of one number that follows a series function, its operand already read.
#[derive(Debug, Clone, Copy, PartialEq)]
enum After {
    Scalar(Scalar),
    Arith(Arith, f64),
}

/// A series function applied to samples given one at a time, as they arrive.
#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    kind: SeriesKind,
    after: Vec<After>,
    last: Option<(i64, f64)>,
    total: f64,
}

fn seconds(later_ns: i64, earlier_ns: i64) -> f64 {
    (i128::from(later_ns) - i128::from(earlier_ns)) as f64 / 1e9
}

impl Series {
    /// A series function with nothing after it.
    pub fn new(kind: SeriesKind) -> Self {
        Self {
            kind,
            after: Vec::new(),
            last: None,
            total: 0.0,
        }
    }

    /// A series function followed by what a path has after it. Parsing lets only
    /// functions of one number follow a series function; anything else is left out.
    pub(crate) fn with_functions<'a>(
        kind: SeriesKind,
        after: impl Iterator<Item = &'a Then>,
        variables: &Variables,
    ) -> Self {
        let after = after
            .filter_map(|then| match then {
                Then::Call(Function::Scalar(scalar)) => Some(After::Scalar(*scalar)),
                // An operand that is not set makes every point not a number, so none is drawn.
                Then::Call(Function::Arith(arith, operand)) => Some(After::Arith(
                    *arith,
                    operand.value(variables).unwrap_or(f64::NAN),
                )),
                _ => None,
            })
            .collect();
        Self {
            after,
            ..Self::new(kind)
        }
    }

    /// Which series function this is.
    pub fn kind(&self) -> SeriesKind {
        self.kind
    }

    /// Takes the next sample, and gives the point to draw at its time, if there is one.
    /// For `@timedelta` the value is not used.
    pub fn push(&mut self, t_ns: i64, value: f64) -> Option<f64> {
        let y = match self.kind {
            SeriesKind::Delta => {
                let (_, before) = self.last.replace((t_ns, value))?;
                value - before
            }
            SeriesKind::Derivative => {
                let (t0, before) = self.last.replace((t_ns, value))?;
                (value - before) / seconds(t_ns, t0)
            }
            SeriesKind::TimeDelta => {
                let (t0, _) = self.last.replace((t_ns, value))?;
                seconds(t_ns, t0)
            }
            SeriesKind::Integral => {
                if !value.is_finite() {
                    return None;
                }
                let Some((t0, before)) = self.last else {
                    self.last = Some((t_ns, value));
                    self.total = 0.0;
                    return None;
                };
                if t_ns < t0 {
                    return None;
                }
                let total = self.total + (value + before) / 2.0 * seconds(t_ns, t0);
                if !total.is_finite() {
                    return None;
                }
                self.total = total;
                self.last = Some((t_ns, value));
                total
            }
        };
        let y = self.after.iter().fold(y, |y, after| match after {
            After::Scalar(scalar) => scalar.apply(y),
            After::Arith(arith, operand) => arith.apply(y, *operand),
        });
        y.is_finite().then_some(y)
    }

    /// Forgets every sample, as Plot does when it clears its data after a seek; the next
    /// sample starts the series again (and an integral from 0).
    pub fn reset(&mut self) {
        self.last = None;
        self.total = 0.0;
    }

    /// Takes samples in order and gives the points to draw, each at its sample's time.
    pub fn run(&mut self, samples: &[(i64, f64)]) -> Vec<(i64, f64)> {
        samples
            .iter()
            .filter_map(|&(t, value)| self.push(t, value).map(|y| (t, y)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Path;
    use disrupt_decode::Value;

    const S: i64 = 1_000_000_000;

    fn run(kind: SeriesKind, samples: &[(i64, f64)]) -> Vec<(i64, f64)> {
        Series::new(kind).run(samples)
    }

    #[test]
    fn delta_should_give_the_change_from_the_sample_before() {
        assert_eq!(
            run(SeriesKind::Delta, &[(0, 1.0), (S, 4.0), (2 * S, 2.0)]),
            [(S, 3.0), (2 * S, -2.0)]
        );
    }

    #[test]
    fn derivative_should_divide_by_the_seconds_between_samples() {
        assert_eq!(
            run(SeriesKind::Derivative, &[(0, 1.0), (S / 2, 4.0), (S, 4.0)]),
            [(S / 2, 6.0), (S, 0.0)]
        );
    }

    #[test]
    fn derivative_should_give_no_point_over_no_time() {
        assert_eq!(
            run(SeriesKind::Derivative, &[(S, 1.0), (S, 2.0), (2 * S, 3.0)]),
            [(2 * S, 1.0)]
        );
    }

    #[test]
    fn timedelta_should_give_the_seconds_between_samples_whatever_the_values() {
        assert_eq!(
            run(
                SeriesKind::TimeDelta,
                &[(0, f64::NAN), (S / 4, f64::NAN), (S, 0.0)]
            ),
            [(S / 4, 0.25), (S, 0.75)]
        );
    }

    #[test]
    fn delta_should_take_a_nan_sample_as_the_one_before_the_next() {
        assert_eq!(
            run(
                SeriesKind::Delta,
                &[(0, 1.0), (S, f64::NAN), (2 * S, 3.0), (3 * S, 4.0)]
            ),
            [(3 * S, 1.0)]
        );
    }

    #[test]
    fn integral_should_add_trapezoids_from_zero_and_plot_nothing_at_first() {
        assert_eq!(
            run(SeriesKind::Integral, &[(0, 0.0), (S, 2.0), (3 * S, 2.0)]),
            [(S, 1.0), (3 * S, 5.0)]
        );
    }

    #[test]
    fn integral_should_take_a_sample_at_the_same_time_as_the_last_and_go_on_from_it() {
        // No time between them, so no area; the next trapezoid starts from the new value.
        assert_eq!(
            run(
                SeriesKind::Integral,
                &[(0, 1.0), (S, 1.0), (S, 5.0), (2 * S, 5.0)]
            ),
            [(S, 1.0), (S, 1.0), (2 * S, 6.0)]
        );
    }

    #[test]
    fn integral_should_skip_a_value_that_is_not_finite_and_keep_the_last_taken() {
        assert_eq!(
            run(
                SeriesKind::Integral,
                &[(0, 2.0), (S, f64::NAN), (2 * S, 2.0)]
            ),
            [(2 * S, 4.0)]
        );
    }

    #[test]
    fn integral_should_skip_a_sample_from_before_the_last_one_taken() {
        assert_eq!(
            run(SeriesKind::Integral, &[(S, 2.0), (0, 2.0), (2 * S, 2.0)]),
            [(2 * S, 2.0)]
        );
    }

    #[test]
    fn integral_should_skip_a_sample_that_would_overflow_the_total() {
        assert_eq!(
            run(
                SeriesKind::Integral,
                &[(0, f64::MAX), (S, f64::MAX), (2 * S, 0.0)]
            ),
            [(2 * S, f64::MAX)]
        );
    }

    #[test]
    fn integral_should_skip_a_first_sample_that_is_not_finite() {
        assert_eq!(
            run(
                SeriesKind::Integral,
                &[(0, f64::INFINITY), (S, 2.0), (2 * S, 2.0)]
            ),
            [(2 * S, 2.0)]
        );
    }

    #[test]
    fn reset_should_start_again_from_nothing() {
        let mut series = Series::new(SeriesKind::Integral);
        series.run(&[(0, 1.0), (S, 1.0)]);
        series.reset();
        assert_eq!(series.run(&[(5 * S, 3.0), (6 * S, 3.0)]), [(6 * S, 3.0)]);
    }

    #[test]
    fn series_from_a_path_should_apply_the_functions_after_it() {
        let path = Path::parse("/foo.value.@derivative.@abs.@mul($k)").unwrap();
        let mut vars = Variables::new();
        vars.insert("k".into(), Value::Int(10));
        let mut series = path.series(&vars).unwrap();
        assert_eq!(series.kind(), SeriesKind::Derivative);
        assert_eq!(series.run(&[(0, 4.0), (S, 1.0)]), [(S, 30.0)]);
    }

    #[test]
    fn series_from_a_path_should_give_no_points_when_an_operand_is_unset() {
        let path = Path::parse("/foo.value.@delta.@mul($k)").unwrap();
        let mut series = path.series(&Variables::new()).unwrap();
        assert!(series.run(&[(0, 4.0), (S, 1.0)]).is_empty());
    }

    #[test]
    fn with_functions_should_leave_out_what_is_not_a_function_of_one_number() {
        let after = [
            Then::Field(std::sync::Arc::from("x")),
            Then::Call(Function::Norm),
            Then::Call(Function::Scalar(Scalar::Negative)),
        ];
        let mut series = Series::with_functions(SeriesKind::Delta, after.iter(), &Variables::new());
        assert_eq!(series.run(&[(0, 1.0), (S, 4.0)]), [(S, -3.0)]);
    }

    #[test]
    fn series_should_be_none_for_a_path_without_a_series_function() {
        assert!(
            Path::parse("/foo.value.@abs")
                .unwrap()
                .series(&Variables::new())
                .is_none()
        );
    }

    #[test]
    fn seconds_should_not_overflow_across_the_whole_range() {
        assert!(seconds(i64::MAX, i64::MIN) > 0.0);
    }
}
