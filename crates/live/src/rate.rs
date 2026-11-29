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

/// When the recent messages of one topic arrived.
#[derive(Debug, Clone, Default)]
pub struct Rate {
    times: VecDeque<i64>,
    /// Arrivals before this are a topic's history replayed on subscribing.
    counted_from: i64,
}

impl Rate {
    /// Starts counting again for a subscription made at `t_ns`, leaving out what
    /// arrives in the first [`SETTLE_NS`].
    pub fn subscribed(&mut self, t_ns: i64) {
        self.times.clear();
        self.counted_from = t_ns.saturating_add(SETTLE_NS);
    }

    /// Notes a message received at `t_ns`. Times go forward; one earlier than the last
    /// (a clock stepped back) starts the count again.
    pub fn push(&mut self, t_ns: i64) {
        if t_ns < self.counted_from {
            return;
        }
        if self.times.back().is_some_and(|&last| t_ns < last) {
            self.times.clear();
        }
        if self.times.len() == MOST_KEPT {
            self.times.pop_front();
        }
        self.times.push_back(t_ns);
        while self
            .times
            .front()
            .is_some_and(|&first| t_ns - first > WINDOW_NS)
        {
            self.times.pop_front();
        }
    }

    /// Messages a second at `now_ns`, or `None` while fewer than two arrived within the
    /// window.
    pub fn per_second(&self, now_ns: i64) -> Option<f64> {
        let first = self.times.iter().position(|&t| now_ns - t <= WINDOW_NS)?;
        let count = self.times.len() - first;
        let oldest = self.times[first];
        let newest = *self.times.back()?;
        if count < 2 || newest <= oldest {
            return None;
        }
        Some((count - 1) as f64 / ((newest - oldest) as f64 / 1e9))
    }

    /// Forgets every arrival, as when a topic is no longer subscribed to.
    pub fn clear(&mut self) {
        self.times.clear();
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
    fn clear_should_forget_every_arrival() {
        let mut rate = Rate::default();
        let last = every(&mut rate, 0, 100 * MS, 5);
        rate.clear();

        assert_eq!(rate.per_second(last), None);
    }
}
