//! What a control loop did after a step: a motor asked for a speed from rest, and how
//! it got there.
//!
//! The speed comes from the motor's position, by the change over a short window
//! centred on each sample, so it is as exact as the positions and their times allow
//! and needs no speed reading from the machine. The measures are the usual ones, each
//! defined below, so two runs can be compared number by number.

use crate::Sample;

/// The window speed is measured over, centred on each sample, for positions this app
/// reads itself: about ten readings at 50 a second, timed on this computer, so their 45
/// slopes outvote both whole-tick counting and a reading timed late, while a rise of
/// half a second is not blurred much.
pub const POLLED_WINDOW_NS: i64 = 200_000_000;

/// The window for positions read on the machine by Disrupt's sampler, about 1,000 a
/// second and timed there: about fifty readings. No reading is timed late by more than
/// a millisecond, so the window need only outvote whole-tick counting. Chosen by
/// measuring steps of a simulated motor against its true speed (`docs/learnings.md`,
/// 2026-11-18): over 48 steps it put rise within 16 ms and settling within 37 ms of
/// the truth nine times in ten, against 84 ms and 1.6 s for polled readings at 200 ms.
pub const SAMPLED_WINDOW_NS: i64 = 50_000_000;

/// How close to the target counts as settled: 5 % of it, the usual band.
pub const SETTLED_BAND: f64 = 0.05;

/// How a step went.
#[derive(Debug, Clone, PartialEq)]
pub struct Measures {
    /// The speed asked for, in revolutions a minute.
    pub target: f64,
    /// From 10 % to 90 % of the target, in nanoseconds, or `None` if it never got to
    /// 90 %.
    pub rise_ns: Option<i64>,
    /// How far the fastest speed went past the target, as a share of the target; 0
    /// when it never passed it.
    pub overshoot: f64,
    /// From the step to when the speed last entered the band of 5 % around the target
    /// and stayed there, in nanoseconds, or `None` if it was outside the band at the
    /// end.
    pub settling_ns: Option<i64>,
    /// The mean speed over the last quarter of the step, less the target, in
    /// revolutions a minute; `None` when there was no reading then. The last half
    /// window of the step is left out of this and of settling, since speeds there
    /// already see the motor being stopped.
    pub steady_error: Option<f64>,
}

/// A speed at a time, in revolutions a minute.
pub type Speed = Sample;

/// Speeds, in revolutions a minute, from positions in revolutions: at each position
/// sample, the median of the slopes between every two samples within `window_ns`
/// centred on it ([`POLLED_WINDOW_NS`] or [`SAMPLED_WINDOW_NS`]). Positions must be in time order. Samples whose
/// window holds no other sample are left out, as are gaps.
///
/// A median rather than the change between the window's ends, because the times of
/// readings from a machine are taken on this computer: a reading held up on its way
/// lands a few milliseconds from the next, and the change between those two alone
/// would be a spike of speed the motor never had. One reading off by that much moves
/// the median of the slopes not at all.
pub fn speeds(positions: &[Sample], window_ns: i64) -> Vec<Speed> {
    let positions: Vec<Sample> = positions
        .iter()
        .copied()
        .filter(|p| p.value.is_finite())
        .collect();
    let half = window_ns / 2;
    let mut out = Vec::with_capacity(positions.len());
    let (mut first, mut last) = (0, 0);
    let mut slopes = Vec::new();
    for (i, at) in positions.iter().enumerate() {
        while positions[first].t_ns < at.t_ns - half {
            first += 1;
        }
        last = last.max(i);
        while last + 1 < positions.len() && positions[last + 1].t_ns <= at.t_ns + half {
            last += 1;
        }
        let window = &positions[first..=last];
        slopes.clear();
        for (j, a) in window.iter().enumerate() {
            for b in &window[j + 1..] {
                let dt = b.t_ns - a.t_ns;
                if dt > 0 {
                    slopes.push((b.value - a.value) / dt as f64 * 60e9);
                }
            }
        }
        if slopes.is_empty() {
            continue;
        }
        // Selecting the middle rather than sorting: a window of a thousand readings a
        // second holds over a thousand slopes.
        let count = slopes.len();
        let middle = count / 2;
        let (below, &mut upper, _) = slopes.select_nth_unstable_by(middle, f64::total_cmp);
        let value = if count % 2 == 1 {
            upper
        } else {
            let lower = below.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            (lower + upper) / 2.0
        };
        out.push(Sample {
            t_ns: at.t_ns,
            value,
        });
    }
    out
}

/// At most two speeds for each of `columns` equal spans of time between the first and
/// the last: the lowest and the highest, in time order. A step's speeds are drawn in
/// a small chart, which cannot show more, and a long step read a thousand times a
/// second has tens of thousands.
pub fn thin(speeds: &[Speed], columns: usize) -> Vec<Speed> {
    let (Some(first), Some(last)) = (speeds.first(), speeds.last()) else {
        return Vec::new();
    };
    if columns == 0 || speeds.len() <= columns * 2 {
        return speeds.to_vec();
    }
    let span = (last.t_ns - first.t_ns).max(1) as f64;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "a column index from 0 to `columns`, from a share of the span"
    )]
    let column = |s: &Speed| {
        let at = (((s.t_ns - first.t_ns) as f64 / span) * columns as f64) as usize;
        // The last speed starts a column of its own otherwise.
        at.min(columns - 1)
    };
    let mut out = Vec::with_capacity(columns * 2);
    let mut at = 0;
    while at < speeds.len() {
        let this = column(&speeds[at]);
        let mut end = at;
        while end < speeds.len() && column(&speeds[end]) == this {
            end += 1;
        }
        let group = &speeds[at..end];
        let low = group
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.value.total_cmp(&b.1.value));
        let high = group
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.value.total_cmp(&b.1.value));
        if let (Some((i, low)), Some((j, high))) = (low, high) {
            match i.cmp(&j) {
                std::cmp::Ordering::Less => out.extend([*low, *high]),
                std::cmp::Ordering::Greater => out.extend([*high, *low]),
                std::cmp::Ordering::Equal => out.push(*low),
            }
        }
        at = end;
    }
    out
}

/// Measures a step to `target` revolutions a minute that started at `from_ns` and was
/// held until `until_ns`, from the speeds over that time, measured over `window_ns`
/// (0 for speeds known at an instant).
pub fn measure(
    speeds: &[Speed],
    target: f64,
    from_ns: i64,
    until_ns: i64,
    window_ns: i64,
) -> Measures {
    let held: Vec<Speed> = speeds
        .iter()
        .copied()
        .filter(|s| s.t_ns >= from_ns && s.t_ns <= until_ns)
        .collect();
    // As a share of the target, so a step backwards measures like one forwards.
    let share = |s: &Speed| if target == 0.0 { 0.0 } else { s.value / target };

    let reached = |level: f64| held.iter().find(|s| share(s) >= level).map(|s| s.t_ns);
    let rise_ns = match (reached(0.1), reached(0.9)) {
        (Some(low), Some(high)) => Some(high - low),
        _ => None,
    };

    let overshoot = held.iter().map(|s| share(s) - 1.0).fold(0.0_f64, f64::max);

    // A speed is measured over a window centred on it, so one within half a window of
    // the end already sees the motor being stopped; it says nothing of settling.
    let settled_by = until_ns - window_ns / 2;
    let held: Vec<Speed> = held.into_iter().filter(|s| s.t_ns <= settled_by).collect();
    let outside = |s: &Speed| (share(s) - 1.0).abs() > SETTLED_BAND;
    let settling_ns = match held.iter().rposition(outside) {
        None if held.is_empty() => None,
        None => Some(held[0].t_ns - from_ns),
        Some(i) if i + 1 == held.len() => None,
        Some(i) => Some(held[i + 1].t_ns - from_ns),
    };

    let quarter = settled_by - (settled_by - from_ns) / 4;
    let late: Vec<f64> = held
        .iter()
        .filter(|s| s.t_ns >= quarter)
        .map(|s| s.value)
        .collect();
    let steady_error =
        (!late.is_empty()).then(|| late.iter().sum::<f64>() / late.len() as f64 - target);

    Measures {
        target,
        rise_ns,
        overshoot,
        settling_ns,
        steady_error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: i64 = 1_000_000;

    fn sample(t_ms: i64, value: f64) -> Sample {
        Sample {
            t_ns: t_ms * MS,
            value,
        }
    }

    /// Speeds every 20 ms from `speed(t_ms)`.
    fn trace(until_ms: i64, speed: impl Fn(i64) -> f64) -> Vec<Speed> {
        (0..=until_ms / 20)
            .map(|i| sample(i * 20, speed(i * 20)))
            .collect()
    }

    #[test]
    fn speeds_should_turn_steady_turning_into_its_speed() {
        // One revolution a second, read every 20 ms.
        let positions: Vec<Sample> = (0..50).map(|i| sample(i * 20, i as f64 * 0.02)).collect();

        let found = speeds(&positions, POLLED_WINDOW_NS);

        assert!(
            found.iter().all(|s| (s.value - 60.0).abs() < 1e-9),
            "{found:?}"
        );
    }

    #[test]
    fn speeds_should_take_the_median_slope_over_the_window() {
        let positions = [
            sample(0, 0.0),
            sample(20, 0.0),
            sample(40, 0.1),
            sample(60, 0.1),
        ];

        let found = speeds(&positions, POLLED_WINDOW_NS);

        // At 20 ms the window holds all four. Their six slopes, in revolutions a
        // millisecond, are 0, 0, 1/600, 1/400, 1/400 and 1/200; the median is halfway
        // between 1/600 and 1/400, which is 125 rpm.
        assert!((found[1].value - 125.0).abs() < 1e-9, "{found:?}");
    }

    #[test]
    fn speeds_should_not_be_thrown_by_a_reading_timed_late() {
        // One revolution a second, read every 20 ms; the reading taken at 60 ms is
        // timed at 76 ms, as when it is held up on its way.
        let positions: Vec<Sample> = (0..20)
            .map(|i| {
                let t = if i == 3 { 76 } else { i * 20 };
                sample(t, i as f64 * 0.02)
            })
            .collect();

        let found = speeds(&positions, POLLED_WINDOW_NS);

        assert!(
            found.iter().all(|s| (s.value - 60.0).abs() < 6.0),
            "{found:?}"
        );
    }

    #[test]
    fn speeds_should_count_whole_ticks_without_wobbling() {
        // 60 rpm, 1,000 ticks a turn, read every 20 ms: 20 ticks between readings,
        // give or take one as the reading falls between ticks.
        let positions: Vec<Sample> = (0..50)
            .map(|i| {
                let ticks = (i * 20 + if i % 2 == 0 { 0 } else { 1 }) as f64;
                sample(i * 20, ticks / 1000.0)
            })
            .collect();

        let found = speeds(&positions, POLLED_WINDOW_NS);

        assert!(
            found[5..45].iter().all(|s| (s.value - 60.0).abs() < 1.5),
            "{found:?}"
        );
    }

    /// Positions of a motor turning at `rpm`, read every millisecond by an encoder of
    /// 1,000 ticks a turn, from `from_ms` to `to_ms`.
    fn sampled_turning(from_ms: i64, to_ms: i64, rpm: impl Fn(i64) -> f64) -> Vec<Sample> {
        let mut revolutions = 0.0;
        (from_ms..to_ms)
            .map(|t| {
                revolutions += rpm(t) / 60_000.0;
                sample(t, (revolutions * 1000.0_f64).floor() / 1000.0)
            })
            .collect()
    }

    #[test]
    fn speeds_should_hold_steady_from_whole_ticks_read_every_millisecond() {
        // 60 rpm is one tick a millisecond, read as the reading falls between ticks.
        let positions = sampled_turning(0, 1000, |_| 60.0);

        let found = speeds(&positions, SAMPLED_WINDOW_NS);

        assert!(
            found[50..950].iter().all(|s| (s.value - 60.0).abs() < 3.0),
            "{:?}",
            found
                .iter()
                .map(|s| s.value)
                .fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)))
        );
    }

    #[test]
    fn a_fast_rise_should_measure_closer_to_its_own_over_the_sampled_window() {
        // From rest to 60 rpm in 40 ms from 500 ms, held until 1,000 ms: it rises from
        // 10 % to 90 % in 32 ms.
        let rpm = |t: i64| ((t - 500) as f64 * 1.5).clamp(0.0, 60.0);
        let positions = sampled_turning(0, 1200, rpm);
        let rise_ms = |window| {
            let found = measure(
                &speeds(&positions, window),
                60.0,
                500 * MS,
                1000 * MS,
                window,
            );
            found.rise_ns.map_or(f64::NAN, |ns| ns as f64 / 1e6)
        };

        let (sampled, polled) = (rise_ms(SAMPLED_WINDOW_NS), rise_ms(POLLED_WINDOW_NS));
        assert!(
            (sampled - 32.0).abs() < 8.0 && (polled - 32.0).abs() > 20.0,
            "rise over 50 ms {sampled} ms, over 200 ms {polled} ms"
        );
    }

    #[test]
    fn thin_should_keep_the_lowest_and_highest_of_each_column_in_time_order() {
        let speeds: Vec<Speed> = (0..100).map(|i| sample(i, (i % 10) as f64)).collect();

        let thinned = thin(&speeds, 10);

        assert_eq!(thinned.len(), 20);
        assert_eq!((thinned[0], thinned[1]), (sample(0, 0.0), sample(9, 9.0)));
    }

    #[test]
    fn thin_should_keep_a_spike_a_column_wide() {
        let mut speeds: Vec<Speed> = (0..10_000).map(|i| sample(i, 60.0)).collect();
        speeds[5_123].value = 90.0;

        let thinned = thin(&speeds, 300);

        assert!(thinned.len() <= 600, "{}", thinned.len());
        assert!(thinned.iter().any(|s| s.value == 90.0));
    }

    #[test]
    fn thin_should_leave_few_speeds_as_they_are() {
        let speeds: Vec<Speed> = (0..50).map(|i| sample(i * 20, 1.0)).collect();

        assert_eq!(thin(&speeds, 300), speeds);
    }

    #[test]
    fn speeds_should_skip_a_gap() {
        let positions = [sample(0, 0.0), sample(20, f64::NAN), sample(40, 0.04)];

        let found = speeds(&positions, POLLED_WINDOW_NS);

        assert_eq!(found.len(), 2);
    }

    #[test]
    fn speeds_should_give_nothing_for_one_reading() {
        assert_eq!(speeds(&[sample(0, 1.0)], POLLED_WINDOW_NS), Vec::new());
    }

    #[test]
    fn measure_should_time_the_rise_from_10_to_90_percent() {
        // A ramp to 100 rpm over 1 s: 10 % at 100 ms, 90 % at 900 ms.
        let speeds = trace(2000, |t| (t as f64 / 10.0).min(100.0));

        let found = measure(&speeds, 100.0, 0, 2000 * MS, POLLED_WINDOW_NS);

        assert_eq!(found.rise_ns, Some(800 * MS));
    }

    #[test]
    fn measure_should_have_no_rise_when_the_speed_never_gets_near() {
        let speeds = trace(1000, |_| 50.0);

        assert_eq!(
            measure(&speeds, 100.0, 0, 1000 * MS, POLLED_WINDOW_NS).rise_ns,
            None
        );
    }

    #[test]
    fn measure_should_give_overshoot_as_a_share_of_the_target() {
        let speeds = trace(1000, |t| if t == 200 { 125.0 } else { 100.0 });

        let found = measure(&speeds, 100.0, 0, 1000 * MS, POLLED_WINDOW_NS);

        assert!((found.overshoot - 0.25).abs() < 1e-9);
    }

    #[test]
    fn measure_should_give_no_overshoot_when_the_speed_stays_under() {
        let speeds = trace(1000, |t| (t as f64 / 5.0).min(98.0));

        assert_eq!(
            measure(&speeds, 100.0, 0, 1000 * MS, POLLED_WINDOW_NS).overshoot,
            0.0
        );
    }

    #[test]
    fn measure_should_settle_when_the_speed_last_enters_the_band() {
        // Outside the band until 400 ms, inside from 420 ms on.
        let speeds = trace(1000, |t| if t <= 400 { 50.0 } else { 101.0 });

        assert_eq!(
            measure(&speeds, 100.0, 0, 1000 * MS, POLLED_WINDOW_NS).settling_ns,
            Some(420 * MS)
        );
    }

    #[test]
    fn measure_should_not_settle_when_the_speed_leaves_the_band_at_the_end() {
        let speeds = trace(1000, |t| if t >= 900 { 120.0 } else { 100.0 });

        assert_eq!(
            measure(&speeds, 100.0, 0, 1000 * MS, POLLED_WINDOW_NS).settling_ns,
            None
        );
    }

    #[test]
    fn measure_should_give_the_steady_error_over_the_last_quarter() {
        // 100 until 600 ms, then 97: the last quarter of what is measured, from 675 ms
        // to 900 ms, reads 97.
        let speeds = trace(1000, |t| if t < 600 { 100.0 } else { 97.0 });

        let found = measure(&speeds, 100.0, 0, 1000 * MS, POLLED_WINDOW_NS);

        assert!(
            found.steady_error.is_some_and(|e| (e + 3.0).abs() < 1e-9),
            "{found:?}"
        );
    }

    #[test]
    fn measure_should_not_count_the_stop_at_the_end_as_unsettled() {
        // Settled at 100, with the stop already showing in the last 40 ms.
        let speeds = trace(1000, |t| if t >= 960 { 70.0 } else { 100.0 });

        let found = measure(&speeds, 100.0, 0, 1000 * MS, POLLED_WINDOW_NS);

        assert_eq!(
            (found.settling_ns, found.steady_error),
            (Some(0), Some(0.0))
        );
    }

    #[test]
    fn measure_should_judge_settling_up_to_half_its_window_before_the_stop() {
        // Out of the band from 920 ms. Over 200 ms that is within half a window of the
        // stop at 1,000 ms and left out; over 50 ms it is not.
        let speeds = trace(1000, |t| if t >= 920 { 120.0 } else { 100.0 });

        let polled = measure(&speeds, 100.0, 0, 1000 * MS, POLLED_WINDOW_NS);
        let sampled = measure(&speeds, 100.0, 0, 1000 * MS, SAMPLED_WINDOW_NS);

        assert_eq!((polled.settling_ns, sampled.settling_ns), (Some(0), None));
    }

    #[test]
    fn measure_should_treat_a_step_backwards_like_one_forwards() {
        let speeds = trace(2000, |t| -(t as f64 / 10.0).min(100.0));

        let found = measure(&speeds, -100.0, 0, 2000 * MS, POLLED_WINDOW_NS);

        assert_eq!(found.rise_ns, Some(800 * MS));
    }

    #[test]
    fn measure_should_ignore_speeds_outside_the_step() {
        let mut speeds = trace(1000, |_| 100.0);
        speeds.push(sample(1500, 0.0));

        assert_eq!(
            measure(&speeds, 100.0, 0, 1000 * MS, POLLED_WINDOW_NS).settling_ns,
            Some(0)
        );
    }
}
