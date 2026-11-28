//! Counting what each topic of a source delivered and what it lost, so that nothing is lost
//! silently.
//!
//! Neither foxglove_bridge says exactly what it drops: the ROS 2 bridge drops the oldest
//! messages for a slow client and tells it nothing, and the ROS 1 bridge sends a warning
//! with no count at most every 2.5 s (`docs/learnings.md`, 2026-11-28). ROS drops too, in
//! its own subscription queues, before any bridge sees a message. So loss has to be found
//! in what arrives.
//!
//! A [`Ledger`] takes every message as it arrives, by topic, with its time, its size and,
//! when the message carries one, its sequence number. It keeps a [`Tally`] per topic and
//! says what it found, as it finds it ([`Finding`]):
//!
//! - [`Finding::Missing`]: sequence numbers were skipped. Exact: this many messages were
//!   sent and did not arrive, between these two times.
//! - [`Finding::Late`]: a message counted missing arrived after all, later than one sent
//!   after it, and is taken off the missing count. The findings therefore always add up:
//!   what [`Finding::Missing`] reported, less what [`Finding::Late`] took back, less what
//!   [`Finding::SequenceUnusable`] withdrew, is the tally's `missing`.
//! - [`Finding::Quiet`]: a topic went quiet for much longer than its usual period. Not
//!   proof of loss, since a publisher may have paused, so it is never counted as lost; it
//!   says how many messages the usual rate would have brought.
//! - [`Finding::Restarted`]: a sequence went back and carried on from there, as when a
//!   publisher restarts. Nothing is counted lost. A single step back is not enough: the
//!   next message must carry on from the lower number, or the step was a stray duplicate.
//! - [`Finding::SequenceUnusable`]: a topic's sequence numbers keep going back, or a large
//!   share of its messages arrive late, as when several publishers share it, so they are
//!   ignored from then on and said to be. What they had counted missing is withdrawn: two
//!   publishers counting separately look like thousands of lost messages before they look
//!   like two publishers.
//!
//! Messages do arrive out of order: about 1% of a 1 kHz topic through foxglove_bridge on
//! ROS 2, some more than a hundred places late. A message that arrives after its number
//! was counted missing is taken off the missing count, for the last [`HOLES_KEPT`] numbers
//! counted missing on each topic. The crate does no I/O and knows nothing of sources: where the sequence
//! number comes from (ROS 1's `header.seq`, a counter field a person names) is the
//! caller's business.

use std::collections::{BTreeSet, HashMap};

/// How many of a topic's most recent missing numbers are remembered, so that a message
/// arriving late can be taken off the missing count.
pub const HOLES_KEPT: usize = 4_096;
/// How many intervals between messages make a topic's usual period known.
const INTERVALS: usize = 16;
/// A topic is quiet when its gap is this many times its usual period...
const QUIET_FACTOR: u64 = 10;
/// ...and at least this long, so a topic at 1 kHz is not called quiet for 10 ms of jitter.
const QUIET_FLOOR_NS: u64 = 50_000_000;
/// This many restarts among a topic's last [`RESTART_SPAN`] messages make its sequence
/// unusable.
const RESTARTS_TO_GIVE_UP: usize = 3;
const RESTART_SPAN: u64 = 100;
/// This many late messages among a topic's last [`RESTART_SPAN`] mean its numbers are not
/// one publisher's: through foxglove_bridge about one in a hundred arrives late.
const LATE_TO_GIVE_UP: usize = 20;

/// A caller's id for a topic.
pub type TopicId = u64;

/// What a topic has delivered and lost so far.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tally {
    /// Messages that arrived.
    pub received: u64,
    /// Their bytes.
    pub bytes: u64,
    /// Messages known to have been sent and not to have arrived, by their sequence numbers.
    pub missing: u64,
    /// Messages that arrived after a later one.
    pub late: u64,
    /// Messages that arrived twice.
    pub duplicates: u64,
    /// Times the sequence started again.
    pub restarts: u64,
    /// Stretches in which the topic went quiet.
    pub quiet: u64,
    /// Whether the topic's sequence numbers are still believed.
    pub sequence_usable: bool,
    /// The first and last time a message arrived, in nanoseconds.
    pub span: Option<(u64, u64)>,
}

/// Something a [`Ledger`] found when a message arrived.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Finding {
    /// Sequence numbers `first ..= last` were skipped: sent, and not arrived.
    Missing {
        /// The topic.
        topic: TopicId,
        /// The first number skipped.
        first: u64,
        /// The last number skipped.
        last: u64,
        /// When the message before them arrived, in nanoseconds.
        after_ns: u64,
        /// When the message after them arrived.
        before_ns: u64,
    },
    /// Message `sequence`, counted missing, arrived after all at `at_ns`.
    Late {
        /// The topic.
        topic: TopicId,
        /// Its number.
        sequence: u64,
        /// When it arrived.
        at_ns: u64,
    },
    /// The topic went quiet from `from_ns` to `to_ns`, against a usual period of
    /// `period_ns`; at that rate about `expected` messages would have come.
    Quiet {
        /// The topic.
        topic: TopicId,
        /// When its last message before the silence arrived.
        from_ns: u64,
        /// When the next one arrived.
        to_ns: u64,
        /// Its usual period, the median of its recent intervals.
        period_ns: u64,
        /// How many messages the usual rate would have brought in between.
        expected: u64,
    },
    /// The sequence went from `from` back to `to`, as when a publisher restarts.
    Restarted {
        /// The topic.
        topic: TopicId,
        /// When.
        at_ns: u64,
        /// The number before.
        from: u64,
        /// The number after.
        to: u64,
    },
    /// The topic's sequence numbers keep going back, so they are ignored from now on, and
    /// the `withdrawn` messages they had counted missing are no longer counted.
    SequenceUnusable {
        /// The topic.
        topic: TopicId,
        /// When this was decided.
        at_ns: u64,
        /// How many messages had been counted missing, and no longer are.
        withdrawn: u64,
    },
}

#[derive(Debug, Default)]
struct Topic {
    tally: Tally,
    last_sequence: Option<u64>,
    last_ns: Option<u64>,
    /// Numbers counted missing that may yet arrive late.
    holes: BTreeSet<u64>,
    intervals: [u64; INTERVALS],
    interval_count: usize,
    /// The `received` count at each recent restart.
    recent_restarts: Vec<u64>,
    /// The `received` count at each recent late message.
    recent_late: Vec<u64>,
    /// A step back not yet known to be a restart, with when it arrived.
    step_back: Option<(u64, u64)>,
}

/// Counts what each topic delivered and what it lost.
#[derive(Debug, Default)]
pub struct Ledger {
    topics: HashMap<TopicId, Topic>,
}

impl Ledger {
    /// An empty ledger.
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes one message that arrived on `topic` at `time_ns` (its log time), `bytes`
    /// long, with its sequence number if it carries one. Returns what that showed, which
    /// is nothing for nearly every message.
    pub fn receive(
        &mut self,
        topic: TopicId,
        time_ns: u64,
        bytes: usize,
        sequence: Option<u64>,
    ) -> Vec<Finding> {
        let state = self.topics.entry(topic).or_insert_with(|| Topic {
            tally: Tally {
                sequence_usable: true,
                ..Tally::default()
            },
            ..Topic::default()
        });
        let mut findings = Vec::new();
        state.tally.received += 1;
        state.tally.bytes += bytes as u64;
        state.tally.span = Some(match state.tally.span {
            Some((first, last)) => (first.min(time_ns), last.max(time_ns)),
            None => (time_ns, time_ns),
        });

        if let Some(finding) = state.quiet(topic, time_ns) {
            findings.push(finding);
        }
        if let Some(sequence) = sequence.filter(|_| state.tally.sequence_usable) {
            findings.extend(state.sequence(topic, time_ns, sequence));
        }
        findings
    }

    /// What `topic` has delivered and lost so far, if anything has arrived on it.
    pub fn tally(&self, topic: TopicId) -> Option<&Tally> {
        self.topics.get(&topic).map(|t| &t.tally)
    }

    /// Every topic's tally.
    pub fn tallies(&self) -> impl Iterator<Item = (TopicId, &Tally)> {
        self.topics.iter().map(|(id, t)| (*id, &t.tally))
    }
}

impl Topic {
    fn quiet(&mut self, topic: TopicId, time_ns: u64) -> Option<Finding> {
        let last = self
            .last_ns
            .replace(time_ns.max(self.last_ns.unwrap_or(0)))?;
        // A message stamped earlier than the last says nothing about silence.
        let gap = time_ns.checked_sub(last)?;
        let finding = (self.interval_count >= INTERVALS)
            .then(|| self.usual_period())
            .filter(|&period| period > 0 && gap > (period * QUIET_FACTOR).max(QUIET_FLOOR_NS))
            .map(|period| {
                self.tally.quiet += 1;
                Finding::Quiet {
                    topic,
                    from_ns: last,
                    to_ns: time_ns,
                    period_ns: period,
                    expected: gap / period - 1,
                }
            });
        // A silence is not the topic's usual interval, so it does not teach the period.
        if finding.is_none() {
            self.intervals[self.interval_count % INTERVALS] = gap;
            self.interval_count += 1;
        }
        finding
    }

    fn usual_period(&self) -> u64 {
        let mut intervals = self.intervals;
        intervals.sort_unstable();
        intervals[INTERVALS / 2]
    }

    fn sequence(&mut self, topic: TopicId, time_ns: u64, sequence: u64) -> Vec<Finding> {
        let Some(last) = self.last_sequence else {
            self.last_sequence = Some(sequence);
            return Vec::new();
        };
        let mut findings = Vec::new();
        // A step back waits for this message to say what it was.
        if let Some((back, back_ns)) = self.step_back.take() {
            if sequence > back && sequence <= back + RESTART_SPAN && sequence < last {
                findings.extend(self.restart(topic, back_ns, last, back));
                return findings
                    .into_iter()
                    .chain(self.sequence(topic, time_ns, sequence))
                    .collect();
            }
            self.tally.duplicates += 1;
        }
        if sequence > last {
            if sequence > last + 1 {
                let (first, end) = (last + 1, sequence - 1);
                self.tally.missing += end - first + 1;
                let kept = (HOLES_KEPT as u64).min(end - first + 1);
                self.holes.extend(end + 1 - kept..=end);
                while self.holes.len() > HOLES_KEPT {
                    self.holes.pop_first();
                }
                findings.push(Finding::Missing {
                    topic,
                    first,
                    last: end,
                    after_ns: self.previous_time(time_ns),
                    before_ns: time_ns,
                });
            }
            self.last_sequence = Some(sequence);
        } else if self.holes.remove(&sequence) {
            self.tally.missing -= 1;
            self.tally.late += 1;
            findings.push(Finding::Late {
                topic,
                sequence,
                at_ns: time_ns,
            });
            let now = self.tally.received;
            self.recent_late
                .retain(|&at| now.saturating_sub(at) < RESTART_SPAN);
            self.recent_late.push(now);
            if self.recent_late.len() >= LATE_TO_GIVE_UP {
                findings.push(self.give_up(topic, time_ns));
            }
        } else if sequence == last {
            self.tally.duplicates += 1;
        } else {
            self.step_back = Some((sequence, time_ns));
        }
        findings
    }

    fn restart(&mut self, topic: TopicId, at_ns: u64, from: u64, to: u64) -> Vec<Finding> {
        self.tally.restarts += 1;
        self.holes.clear();
        self.last_sequence = Some(to);
        let mut findings = vec![Finding::Restarted {
            topic,
            at_ns,
            from,
            to,
        }];
        let now = self.tally.received;
        self.recent_restarts
            .retain(|&at| now.saturating_sub(at) < RESTART_SPAN);
        self.recent_restarts.push(now);
        if self.recent_restarts.len() >= RESTARTS_TO_GIVE_UP {
            findings.push(self.give_up(topic, at_ns));
        }
        findings
    }

    fn give_up(&mut self, topic: TopicId, at_ns: u64) -> Finding {
        self.tally.sequence_usable = false;
        self.tally.late = 0;
        self.holes.clear();
        Finding::SequenceUnusable {
            topic,
            at_ns,
            withdrawn: std::mem::take(&mut self.tally.missing),
        }
    }

    /// When the message before this one arrived; `quiet` has already moved `last_ns` on,
    /// so this is worked back from the newest interval.
    fn previous_time(&self, time_ns: u64) -> u64 {
        match self.interval_count {
            0 => time_ns,
            n => time_ns.saturating_sub(self.intervals[(n - 1) % INTERVALS]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    /// Feeds `sequences` on topic 1, one every 10 ms, and returns every finding.
    fn feed(ledger: &mut Ledger, sequences: &[u64]) -> Vec<Finding> {
        sequences
            .iter()
            .enumerate()
            .flat_map(|(i, &s)| ledger.receive(1, i as u64 * 10 * MS, 100, Some(s)))
            .collect()
    }

    #[test]
    fn receive_should_count_every_message_and_its_bytes() {
        let mut ledger = Ledger::new();
        feed(&mut ledger, &[1, 2, 3]);
        let tally = ledger.tally(1).unwrap();
        assert_eq!(
            (tally.received, tally.bytes, tally.missing, tally.span),
            (3, 300, 0, Some((0, 20 * MS)))
        );
    }

    #[test]
    fn receive_should_count_skipped_sequence_numbers_exactly() {
        let mut ledger = Ledger::new();

        let findings = feed(&mut ledger, &[1, 2, 6, 7, 9]);

        assert_eq!(ledger.tally(1).unwrap().missing, 4);
        assert_eq!(
            findings,
            vec![
                Finding::Missing {
                    topic: 1,
                    first: 3,
                    last: 5,
                    after_ns: 10 * MS,
                    before_ns: 20 * MS
                },
                Finding::Missing {
                    topic: 1,
                    first: 8,
                    last: 8,
                    after_ns: 30 * MS,
                    before_ns: 40 * MS
                },
            ]
        );
    }

    #[test]
    fn receive_should_take_a_late_message_off_the_missing_count() {
        let mut ledger = Ledger::new();
        feed(&mut ledger, &[1, 2, 4, 3, 5]);
        let tally = ledger.tally(1).unwrap();
        assert_eq!((tally.missing, tally.late, tally.duplicates), (0, 1, 0));
    }

    #[test]
    fn receive_should_count_a_repeated_message_as_a_duplicate() {
        let mut ledger = Ledger::new();
        feed(&mut ledger, &[1, 2, 2, 3]);
        let tally = ledger.tally(1).unwrap();
        assert_eq!((tally.missing, tally.duplicates), (0, 1));
    }

    #[test]
    fn receive_should_treat_a_step_back_that_carries_on_as_a_restart_and_count_nothing_lost() {
        let mut ledger = Ledger::new();

        let findings = feed(&mut ledger, &[500, 501, 0, 1, 2]);

        let tally = ledger.tally(1).unwrap();
        assert_eq!((tally.missing, tally.restarts), (0, 1));
        assert_eq!(
            findings,
            vec![Finding::Restarted {
                topic: 1,
                at_ns: 20 * MS,
                from: 501,
                to: 0
            }]
        );
    }

    #[test]
    fn receive_should_count_a_stray_old_number_as_a_duplicate_not_a_restart() {
        let mut ledger = Ledger::new();

        let findings = feed(&mut ledger, &[500, 501, 7, 502, 503]);

        let tally = ledger.tally(1).unwrap();
        assert_eq!((tally.missing, tally.restarts, tally.duplicates), (0, 0, 1));
        assert!(findings.is_empty(), "{findings:?}");
    }

    #[test]
    fn receive_should_take_a_message_hundreds_of_places_late_off_the_missing_count() {
        let mut ledger = Ledger::new();
        let mut order: Vec<u64> = (1..=1_000).collect();
        // Message 200 arrives after 900.
        order.retain(|&s| s != 200);
        order.insert(899, 200);

        let findings = feed(&mut ledger, &order);

        let tally = ledger.tally(1).unwrap();
        assert_eq!((tally.missing, tally.late, tally.restarts), (0, 1, 0));
        assert_eq!(
            findings,
            vec![
                Finding::Missing {
                    topic: 1,
                    first: 200,
                    last: 200,
                    // 199 arrives 199th, at 1,980 ms; 201 next, at 1,990 ms.
                    after_ns: 1_980 * MS,
                    before_ns: 1_990 * MS
                },
                Finding::Late {
                    topic: 1,
                    sequence: 200,
                    at_ns: 8_990 * MS
                },
            ]
        );
    }

    #[test]
    fn receive_should_stop_believing_sequences_that_two_publishers_interleave() {
        let mut ledger = Ledger::new();
        // Two publishers, one counting from 1, the other from 1,000.
        let interleaved: Vec<u64> = (0..40).flat_map(|i| [1 + i, 1_000 + i]).collect();

        let findings = feed(&mut ledger, &interleaved);

        let tally = ledger.tally(1).unwrap();
        assert!(!tally.sequence_usable);
        // Each low number fills a hole the high publisher's jump left, so the low publisher
        // looks like a stream of late messages until there are too many to believe.
        assert!(
            findings
                .iter()
                .any(|f| matches!(f, Finding::SequenceUnusable { topic: 1, withdrawn, .. } if *withdrawn > 0)),
            "{findings:?}"
        );
        assert_eq!(tally.missing, 0);
        feed(&mut ledger, &[5_000, 9_000]);
        assert_eq!(ledger.tally(1).unwrap().missing, 0);
    }

    #[test]
    fn receive_should_say_a_topic_went_quiet_once_its_usual_period_is_known() {
        let mut ledger = Ledger::new();
        let mut findings = Vec::new();
        for i in 0..=INTERVALS as u64 {
            findings.extend(ledger.receive(7, i * 10 * MS, 8, None));
        }
        let last = INTERVALS as u64 * 10 * MS;

        findings.extend(ledger.receive(7, last + 500 * MS, 8, None));

        assert_eq!(
            findings,
            vec![Finding::Quiet {
                topic: 7,
                from_ns: last,
                to_ns: last + 500 * MS,
                period_ns: 10 * MS,
                expected: 49
            }]
        );
        assert_eq!(ledger.tally(7).unwrap().missing, 0);
    }

    #[test]
    fn receive_should_not_call_a_topic_quiet_before_its_period_is_known() {
        let mut ledger = Ledger::new();
        ledger.receive(7, 0, 8, None);
        ledger.receive(7, 10 * MS, 8, None);
        assert!(ledger.receive(7, 5_000 * MS, 8, None).is_empty());
    }

    #[test]
    fn receive_should_not_call_jitter_on_a_fast_topic_quiet() {
        let mut ledger = Ledger::new();
        for i in 0..100 {
            ledger.receive(3, i * MS, 8, None);
        }
        // 20 ms on a 1 kHz topic is twenty periods but under the floor.
        assert!(ledger.receive(3, 119 * MS, 8, None).is_empty());
    }

    #[test]
    fn receive_should_keep_topics_apart() {
        let mut ledger = Ledger::new();
        ledger.receive(1, 0, 1, Some(1));
        ledger.receive(2, 0, 1, Some(100));
        ledger.receive(1, 1, 1, Some(2));
        ledger.receive(2, 1, 1, Some(101));
        assert_eq!(ledger.tally(1).unwrap().missing, 0);
        assert_eq!(ledger.tally(2).unwrap().missing, 0);
        assert_eq!(ledger.tallies().count(), 2);
    }
}
