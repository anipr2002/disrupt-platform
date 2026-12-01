//! How often a topic's messages arrive, from when this app received them.
//!
//! A rate is the messages of the last [`WINDOW_NS`], counted between the first and the
//! last of them: `n` messages span `n - 1` gaps. So a topic just subscribed to has a rate
//! once its second message is in, and one that stops falls to none once its last message
//! is a window old, rather than dwindling. Times are this computer's, as received: a
//! bridge that holds messages back and sends them in a burst shows the burst.
//!
//! What arrives in the first [`SETTLE_NS`] after subscribing is not counted. A latched or
//! transient-local topic (`/rosout` on ROS 2 keeps a thousand) is sent its stored history
//! in one burst on subscribing, which would read as tens of thousands a second.
//!
//! Nor is a burst in the first [`REPLAY_NS`]: messages arriving back to back (each
//! within [`BURST_GAP_NS`] of the last) for less than [`BURST_NS`], after nothing for
//! [`QUIET_NS`]. A bridge's reader is sent each publisher's stored history as it finds
//! that publisher, which can be a second or more after subscribing, and one such burst
//! alone in a window read as up to a million a second. A steady topic is never quiet that
//! long between messages, or arrives back to back for longer, so its rate is kept however
//! fast. A slow topic whose messages come in pairs (two publishers on one clock) looks
//! like bursts, so bursts are left out only while stored history can still arrive.

use std::collections::VecDeque;

/// How far back a rate looks.
pub const WINDOW_NS: i64 = 5_000_000_000;

/// The most arrival times kept per topic. At more than 800 messages a second these
/// cover less than the window, which still gives the rate exactly: it is counted
/// between the first and last kept.
pub const MOST_KEPT: usize = 4096;

/// How long after subscribing arrivals are not counted: a topic's stored history comes
/// in this time.
pub const SETTLE_NS: i64 = 300_000_000;

/// Arrivals closer than this run together.
pub const BURST_GAP_NS: i64 = 50_000_000;

/// A run of arrivals shorter than this, after [`QUIET_NS`] of nothing, is a burst.
pub const BURST_NS: i64 = 100_000_000;

/// How long a topic must have been silent for a short run after it to be a burst.
pub const QUIET_NS: i64 = 250_000_000;

/// How long after subscribing a burst is taken for stored history.
pub const REPLAY_NS: i64 = 5_000_000_000;

/// When the recent messages of one topic arrived.
#[derive(Debug, Clone, Default)]
pub struct Rate {
    times: VecDeque<i64>,
    /// The arrival before the first kept, if one was counted, to tell whether the first
    /// kept came after a quiet spell.
    before: Option<i64>,
    /// Arrivals before this are a topic's history replayed on subscribing.
    counted_from: i64,
    /// Bursts arriving before this are a topic's history replayed on subscribing.
    replayed_until: i64,
}

impl Rate {
    /// Starts counting again for a subscription made at `t_ns`, leaving out what
    /// arrives in the first [`SETTLE_NS`].
    pub fn subscribed(&mut self, t_ns: i64) {
        self.clear();
        self.counted_from = t_ns.saturating_add(SETTLE_NS);
        self.replayed_until = t_ns.saturating_add(REPLAY_NS);
    }

    /// Notes a message received at `t_ns`. Times go forward; one earlier than the last
    /// (a clock stepped back) starts the count again.
    pub fn push(&mut self, t_ns: i64) {
        if t_ns < self.counted_from {
            return;
        }
        if self.times.back().is_some_and(|&last| t_ns < last) {
            self.clear();
        }
        if self.times.len() == MOST_KEPT {
            self.before = self.times.pop_front();
        }
        self.times.push_back(t_ns);
        while self
            .times
            .front()
            .is_some_and(|&first| t_ns - first > WINDOW_NS)
        {
            self.before = self.times.pop_front();
        }
    }

    /// Messages a second at `now_ns`, or `None` while fewer than two arrived within the
    /// window.
    pub fn per_second(&self, now_ns: i64) -> Option<f64> {
        let first = self.times.iter().position(|&t| now_ns - t <= WINDOW_NS)?;
        let mut count = 0_usize;
        let mut oldest = None;
        let mut newest = None;
        let mut previous = if first == 0 {
            self.before
        } else {
            Some(self.times[first - 1])
        };
        let mut start = first;
        while start < self.times.len() {
            let mut end = start + 1;
            while end < self.times.len() && self.times[end] - self.times[end - 1] < BURST_GAP_NS {
                end += 1;
            }
            let (from, to) = (self.times[start], self.times[end - 1]);
            let quiet_before = previous.is_none_or(|before| from - before >= QUIET_NS);
            let burst = from < self.replayed_until
                && end - start >= 2
                && to - from < BURST_NS
                && quiet_before;
            if !burst {
                count += end - start;
                oldest.get_or_insert(from);
                newest = Some(to);
            }
            previous = Some(to);
            start = end;
        }
        let (oldest, newest) = (oldest?, newest?);
        if count < 2 || newest <= oldest {
            return None;
        }
        Some((count - 1) as f64 / ((newest - oldest) as f64 / 1e9))
    }

    /// Forgets every arrival, as when a topic is no longer subscribed to.
    pub fn clear(&mut self) {
        self.times.clear();
        self.before = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: i64 = 1_000_000;

    fn every(rate: &mut Rate, from: i64, step: i64, count: usize) -> i64 {
        let mut t = from;
        for _ in 0..count {
            rate.push(t);
            t += step;
        }
        t - step
    }

    #[test]
    fn per_second_should_count_gaps_between_the_messages_of_the_window() {
        let mut rate = Rate::default();
        let last = every(&mut rate, 0, 100 * MS, 11);

        assert_eq!(rate.per_second(last), Some(10.0));
    }

    #[test]
    fn per_second_should_be_none_with_one_message() {
        let mut rate = Rate::default();
        rate.push(5 * MS);

        assert_eq!(rate.per_second(5 * MS), None);
    }

    #[test]
    fn per_second_should_be_none_once_the_last_message_is_a_window_old() {
        let mut rate = Rate::default();
        let last = every(&mut rate, 0, 100 * MS, 11);

        assert_eq!(rate.per_second(last + WINDOW_NS + 1), None);
    }

    #[test]
    fn per_second_should_leave_out_messages_older_than_the_window() {
        let mut rate = Rate::default();
        // Ten a second for a while, then two a second: only the window counts.
        let last = every(&mut rate, 0, 100 * MS, 50);
        let last = every(&mut rate, last + 500 * MS, 500 * MS, 12);

        assert_eq!(rate.per_second(last), Some(2.0));
    }

    #[test]
    fn push_should_keep_at_most_the_most_kept() {
        let mut rate = Rate::default();
        let last = every(&mut rate, 0, MS, MOST_KEPT + 100);

        assert_eq!(rate.times.len(), MOST_KEPT);
        let per_second = rate.per_second(last).expect("a rate");
        assert!((per_second - 1000.0).abs() < 1e-9, "{per_second}");
    }

    #[test]
    fn push_should_start_again_when_the_clock_steps_back() {
        let mut rate = Rate::default();
        every(&mut rate, 10_000 * MS, 100 * MS, 5);
        rate.push(0);

        assert_eq!(rate.times.len(), 1);
    }

    #[test]
    fn subscribed_should_leave_out_the_history_replayed_at_once() {
        let mut rate = Rate::default();
        rate.subscribed(0);
        // A thousand stored messages within a few milliseconds, then two a second.
        every(&mut rate, MS, 5_000, 1000);
        let last = every(&mut rate, 500 * MS, 500 * MS, 5);

        assert_eq!(rate.per_second(last), Some(2.0));
    }

    #[test]
    fn per_second_should_leave_out_a_history_burst_after_a_quiet_spell() {
        let mut rate = Rate::default();
        rate.subscribed(0);
        // A publisher found late: its stored history, after nothing for a second, as
        // `/rosout` arrived from the Jazzy bridge.
        for t in [1000, 1000, 1000] {
            rate.push(t * MS);
        }
        rate.push(1018 * MS);
        rate.push(1019 * MS);
        rate.push(1020 * MS);

        assert_eq!(rate.per_second(2500 * MS), None);
    }

    #[test]
    fn per_second_should_leave_out_a_burst_between_steady_messages() {
        let mut rate = Rate::default();
        rate.subscribed(-SETTLE_NS);
        let last = every(&mut rate, 0, 500 * MS, 5);
        // Held back and let go at once, 400 ms after the last.
        every(&mut rate, last + 400 * MS, 1_000, 1000);
        let last = every(&mut rate, last + 500 * MS, 500 * MS, 4);

        assert_eq!(rate.per_second(last), Some(2.0));
    }

    #[test]
    fn per_second_should_count_a_thousand_a_second_arriving_twenty_at_a_time() {
        let mut rate = Rate::default();
        rate.subscribed(-SETTLE_NS);
        let mut t = 0;
        for _ in 0..250 {
            t += 20 * MS;
            every(&mut rate, t, 1_000, 20);
        }
        let last = t + 19_000;

        let per_second = rate.per_second(last).expect("a rate");
        assert!((per_second - 1000.0).abs() < 10.0, "{per_second}");
    }

    #[test]
    fn per_second_should_count_a_fast_topic_after_a_quiet_spell() {
        let mut rate = Rate::default();
        rate.subscribed(0);
        // Its first message a second after subscribing.
        let last = every(&mut rate, 1000 * MS, MS, 1001);

        let per_second = rate.per_second(last).expect("a rate");
        assert!((per_second - 1000.0).abs() < 1e-9, "{per_second}");
    }

    #[test]
    fn per_second_should_count_pairs_arriving_together_once_history_is_over() {
        let mut rate = Rate::default();
        rate.subscribed(-REPLAY_NS);
        // Two publishers a second on one clock.
        for second in 0..5 {
            rate.push(second * 1000 * MS);
            rate.push(second * 1000 * MS + MS);
        }

        assert_eq!(rate.per_second(4001 * MS), Some(9.0 / 4.001));
    }

    #[test]
    fn clear_should_forget_every_arrival() {
        let mut rate = Rate::default();
        let last = every(&mut rate, 0, 100 * MS, 5);
        rate.clear();

        assert_eq!(rate.per_second(last), None);
    }
}
