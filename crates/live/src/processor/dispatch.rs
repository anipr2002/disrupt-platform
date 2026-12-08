//! Each processor's thread, and the queue of what waits for it.
//!
//! The source hands every message to [`Dispatch::deliver`] and goes back to reading: each
//! processor's queue takes it, a clone of its handle and a reference to its bytes, never
//! a copy. Each processor's thread takes everything queued since it last looked and
//! gives it over in one batch. A restart empties every queue of the messages that came
//! before it and is given to each processor between the messages before and after it.
//!
//! A queue holds at most [`MOST_QUEUED_BYTES`] of messages, or [`MOST_QUEUED`] of them.
//! Past that its processor has fallen behind: the newest are left out, counted, and said
//! in Problems (rule 13 of `docs/plan.md`), rather than holding up the source or growing
//! without end.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::problems::{Kind, Level, Problem};

use super::{Answer, Asked, Message, Panel, Processor, Restart};

/// The most bytes of messages that may wait for one processor.
pub const MOST_QUEUED_BYTES: usize = 256 << 20;
/// The most messages that may wait for one processor.
pub const MOST_QUEUED: usize = 200_000;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

enum Item {
    Messages(Vec<Message>),
    Restart(Restart),
}

#[derive(Default)]
struct Waiting {
    items: VecDeque<Item>,
    messages: usize,
    bytes: usize,
    stop: bool,
    /// Whether its processor is taking a batch now.
    busy: bool,
}

struct Queue {
    waiting: Mutex<Waiting>,
    wake: Condvar,
    /// Woken when its processor has taken everything queued.
    idle: Condvar,
    /// Messages left out because the processor had fallen behind.
    dropped: AtomicU64,
}

struct Lane {
    name: &'static str,
    processor: Arc<dyn Processor>,
    queue: Arc<Queue>,
}

/// Every processor, each on a thread of its own. The threads end when this is dropped.
pub(crate) struct Dispatch {
    lanes: Vec<Lane>,
}

impl Dispatch {
    /// Starts a thread for each processor.
    pub(crate) fn start(
        processors: Vec<(&'static str, Arc<dyn Processor>)>,
    ) -> std::io::Result<Self> {
        let mut lanes = Vec::with_capacity(processors.len());
        for (name, processor) in processors {
            let queue = Arc::new(Queue {
                waiting: Mutex::new(Waiting::default()),
                wake: Condvar::new(),
                idle: Condvar::new(),
                dropped: AtomicU64::new(0),
            });
            let working = Arc::clone(&queue);
            let given = Arc::clone(&processor);
            std::thread::Builder::new()
                .name(format!("disrupt-panel-{name}"))
                .spawn(move || work(&working, &*given))?;
            lanes.push(Lane {
                name,
                processor,
                queue,
            });
        }
        Ok(Self { lanes })
    }

    /// Hands messages, in order, to every processor.
    pub(crate) fn deliver(&self, messages: &[Message]) {
        if messages.is_empty() {
            return;
        }
        let bytes: usize = messages.iter().map(|message| message.data.len()).sum();
        for lane in &self.lanes {
            let mut waiting = lock(&lane.queue.waiting);
            if waiting.messages + messages.len() > MOST_QUEUED
                || (waiting.messages > 0 && waiting.bytes + bytes > MOST_QUEUED_BYTES)
            {
                drop(waiting);
                lane.queue
                    .dropped
                    .fetch_add(messages.len() as u64, Ordering::Relaxed);
                continue;
            }
            waiting.messages += messages.len();
            waiting.bytes += bytes;
            waiting.items.push_back(Item::Messages(messages.to_vec()));
            drop(waiting);
            lane.queue.wake.notify_one();
        }
    }

    /// Restarts every processor, dropping the messages that still wait from before. A
    /// restart still waiting is kept, so each processor hears of every one, in order.
    pub(crate) fn restart(&self, restart: &Restart) {
        for lane in &self.lanes {
            let mut waiting = lock(&lane.queue.waiting);
            waiting
                .items
                .retain(|item| matches!(item, Item::Restart(_)));
            waiting.messages = 0;
            waiting.bytes = 0;
            waiting.items.push_back(Item::Restart(restart.clone()));
            drop(waiting);
            lane.queue.wake.notify_one();
        }
    }

    /// Waits, at most `timeout`, until every processor has taken everything handed to
    /// it so far; false if the wait ran out.
    pub(crate) fn settle(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        for lane in &self.lanes {
            let mut waiting = lock(&lane.queue.waiting);
            while (waiting.busy || !waiting.items.is_empty()) && !waiting.stop {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return false;
                }
                waiting = lane
                    .queue
                    .idle
                    .wait_timeout(waiting, left)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
        }
        true
    }

    /// The processor called `name`, if there is one.
    pub(crate) fn find(&self, name: &str) -> Option<Arc<dyn Processor>> {
        self.lanes
            .iter()
            .find(|lane| lane.name == name)
            .map(|lane| Arc::clone(&lane.processor))
    }

    /// Asks the processor called `name`; `None` when there is none.
    pub(crate) fn ask(&self, name: &str, asked: &Asked<'_>) -> Option<Result<Answer, String>> {
        self.find(name).map(|processor| processor.ask(asked))
    }

    /// Tells every processor the panel has gone.
    pub(crate) fn forget(&self, panel: &Panel) {
        for lane in &self.lanes {
            lane.processor.forget(panel);
        }
    }

    /// What every processor says went wrong, and which fell behind.
    pub(crate) fn problems(&self) -> Vec<Problem> {
        let mut out = Vec::new();
        for lane in &self.lanes {
            out.extend(lane.processor.problems());
            let dropped = lane.queue.dropped.load(Ordering::Relaxed);
            if dropped > 0 {
                out.push(Problem {
                    level: Level::Warning,
                    kind: Kind::FellBehind,
                    topic: None,
                    message: format!(
                        "The {} panels fell behind, so {dropped} {} left out of them",
                        lane.name.replace('_', " "),
                        if dropped == 1 {
                            "message was"
                        } else {
                            "messages were"
                        },
                    ),
                    count: Some(dropped),
                    from_ns: None,
                    until_ns: None,
                    action: None,
                });
            }
        }
        out
    }

    /// Forgets what fell behind, for a new source.
    pub(crate) fn clear_problems(&self) {
        for lane in &self.lanes {
            lane.queue.dropped.store(0, Ordering::Relaxed);
        }
    }
}

impl Drop for Dispatch {
    fn drop(&mut self) {
        for lane in &self.lanes {
            lock(&lane.queue.waiting).stop = true;
            lane.queue.wake.notify_one();
        }
    }
}

fn work(queue: &Queue, processor: &dyn Processor) {
    loop {
        let items = {
            let mut waiting = lock(&queue.waiting);
            while waiting.items.is_empty() && !waiting.stop {
                waiting = queue
                    .wake
                    .wait(waiting)
                    .unwrap_or_else(PoisonError::into_inner);
            }
            if waiting.stop {
                return;
            }
            waiting.messages = 0;
            waiting.bytes = 0;
            waiting.busy = true;
            std::mem::take(&mut waiting.items)
        };
        // Runs of messages between restarts are given as one batch each.
        let mut batch: Vec<Message> = Vec::new();
        for item in items {
            match item {
                Item::Messages(messages) => batch.extend(messages),
                Item::Restart(restart) => {
                    if !batch.is_empty() {
                        processor.take(&batch);
                        batch.clear();
                    }
                    processor.restart(&restart);
                }
            }
        }
        if !batch.is_empty() {
            processor.take(&batch);
        }
        let mut waiting = lock(&queue.waiting);
        waiting.busy = false;
        if waiting.items.is_empty() {
            queue.idle.notify_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use bytes::Bytes;

    use super::*;
    use crate::processor::Why;
    use crate::topic::Topic;

    /// Writes down everything it is given, in order.
    #[derive(Default)]
    struct Diary {
        seen: Mutex<Vec<String>>,
        /// Held while a test wants the thread to stay busy.
        gate: Mutex<()>,
    }

    impl Processor for Diary {
        fn take(&self, messages: &[Message]) {
            let _gate = lock(&self.gate);
            let mut seen = lock(&self.seen);
            for message in messages {
                seen.push(format!("{}@{}", message.topic.name, message.log_time));
            }
        }

        fn restart(&self, restart: &Restart) {
            lock(&self.seen).push(format!("restart {}", restart.epoch));
        }

        fn ask(&self, _: &Asked<'_>) -> Result<Answer, String> {
            Ok(Answer::Json(serde_json::json!(lock(&self.seen).len())))
        }
    }

    fn message(topic: &Arc<Topic>, log_time: u64, bytes: usize) -> Message {
        Message {
            topic: Arc::clone(topic),
            log_time,
            received_ns: 0,
            data: Bytes::from(vec![0; bytes]),
        }
    }

    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !done() {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn settle_should_wait_until_every_processor_has_taken_what_it_was_handed() {
        let topic = Arc::new(Topic::new("/a", "json", None));
        let diary = Arc::new(Diary::default());
        let dispatch = Dispatch::start(vec![("diary", Arc::clone(&diary) as Arc<dyn Processor>)])
            .expect("starts");
        let gate = lock(&diary.gate);
        dispatch.deliver(&[message(&topic, 1, 1)]);
        dispatch.deliver(&[message(&topic, 2, 1)]);
        // Held at the gate, it cannot have taken them.
        let held = dispatch.settle(Duration::from_millis(50));
        drop(gate);
        let settled = dispatch.settle(Duration::from_secs(5));
        assert_eq!(
            (held, settled, lock(&diary.seen).clone()),
            (false, true, vec!["/a@1".to_owned(), "/a@2".to_owned()])
        );
    }

    #[test]
    fn deliver_should_give_every_processor_every_message_in_order_off_the_callers_thread() {
        let topic = Arc::new(Topic::new("/a", "json", None));
        let first = Arc::new(Diary::default());
        let second = Arc::new(Diary::default());
        let dispatch = Dispatch::start(vec![
            ("first", Arc::clone(&first) as Arc<dyn Processor>),
            ("second", Arc::clone(&second) as Arc<dyn Processor>),
        ])
        .expect("starts");

        dispatch.deliver(&[message(&topic, 1, 1), message(&topic, 2, 1)]);
        dispatch.deliver(&[message(&topic, 3, 1)]);

        for diary in [&first, &second] {
            until("all three arrive", || lock(&diary.seen).len() == 3);
            assert_eq!(*lock(&diary.seen), ["/a@1", "/a@2", "/a@3"]);
        }
    }

    #[test]
    fn restart_should_drop_what_waits_from_before_and_come_between_before_and_after() {
        let topic = Arc::new(Topic::new("/a", "json", None));
        let diary = Arc::new(Diary::default());
        let dispatch = Dispatch::start(vec![("diary", Arc::clone(&diary) as Arc<dyn Processor>)])
            .expect("starts");
        dispatch.deliver(&[message(&topic, 1, 1)]);
        until("the first arrives", || lock(&diary.seen).len() == 1);

        // Held busy, so what follows waits in the queue.
        let gate = lock(&diary.gate);
        dispatch.deliver(&[message(&topic, 2, 1)]);
        until("the thread is taking the second", || {
            lock(&dispatch.lanes[0].queue.waiting).items.is_empty()
        });
        dispatch.deliver(&[message(&topic, 3, 1)]);
        dispatch.restart(&Restart {
            why: Why::Seek,
            at_ns: Some(10),
            epoch: 7,
        });
        dispatch.deliver(&[message(&topic, 11, 1)]);
        drop(gate);

        until("the restart and the message after it arrive", || {
            lock(&diary.seen).len() == 4
        });
        // The third waited when the restart came, and is gone.
        assert_eq!(*lock(&diary.seen), ["/a@1", "/a@2", "restart 7", "/a@11"]);
    }

    #[test]
    fn restart_should_keep_an_earlier_restart_still_waiting() {
        let topic = Arc::new(Topic::new("/a", "json", None));
        let diary = Arc::new(Diary::default());
        let dispatch = Dispatch::start(vec![("diary", Arc::clone(&diary) as Arc<dyn Processor>)])
            .expect("starts");
        dispatch.deliver(&[message(&topic, 1, 1)]);
        until("the first arrives", || lock(&diary.seen).len() == 1);

        // Held busy, so both restarts wait in the queue.
        let gate = lock(&diary.gate);
        dispatch.deliver(&[message(&topic, 2, 1)]);
        until("the thread is taking the second", || {
            lock(&dispatch.lanes[0].queue.waiting).items.is_empty()
        });
        for epoch in [7, 8] {
            dispatch.restart(&Restart {
                why: Why::Seek,
                at_ns: Some(10),
                epoch,
            });
        }
        drop(gate);

        until("both restarts arrive", || lock(&diary.seen).len() == 4);
        assert_eq!(
            *lock(&diary.seen),
            ["/a@1", "/a@2", "restart 7", "restart 8"]
        );
    }

    #[test]
    fn processor_that_falls_behind_should_have_the_newest_left_out_and_said() {
        let topic = Arc::new(Topic::new("/camera", "json", None));
        let diary = Arc::new(Diary::default());
        let dispatch = Dispatch::start(vec![("image", Arc::clone(&diary) as Arc<dyn Processor>)])
            .expect("starts");
        let gate = lock(&diary.gate);
        dispatch.deliver(&[message(&topic, 1, 1)]);
        until("the thread is busy with the first", || {
            lock(&dispatch.lanes[0].queue.waiting).items.is_empty()
        });

        dispatch.deliver(&[message(&topic, 2, MOST_QUEUED_BYTES - 10)]);
        dispatch.deliver(&[message(&topic, 3, 100)]);
        drop(gate);

        until("the two kept arrive", || lock(&diary.seen).len() == 2);
        let problems = dispatch.problems();
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].kind, Kind::FellBehind);
        assert_eq!(problems[0].count, Some(1));
        assert!(
            problems[0]
                .message
                .contains("The image panels fell behind, so 1 message was left out"),
            "{}",
            problems[0].message
        );
    }

    #[test]
    fn one_message_larger_than_the_bound_should_still_be_given() {
        let topic = Arc::new(Topic::new("/camera", "json", None));
        let diary = Arc::new(Diary::default());
        let dispatch = Dispatch::start(vec![("image", Arc::clone(&diary) as Arc<dyn Processor>)])
            .expect("starts");

        dispatch.deliver(&[message(&topic, 1, MOST_QUEUED_BYTES + 1)]);

        until("it arrives", || lock(&diary.seen).len() == 1);
        assert!(dispatch.problems().is_empty());
    }

    #[test]
    fn ask_should_reach_the_processor_by_name_and_none_for_an_unknown_one() {
        let diary = Arc::new(Diary::default());
        let dispatch = Dispatch::start(vec![("diary", Arc::clone(&diary) as Arc<dyn Processor>)])
            .expect("starts");
        let panel = Panel {
            viewer: 1,
            id: Arc::from("p"),
        };
        let wants = std::collections::BTreeSet::new();
        let asked = Asked {
            panel: &panel,
            body: &serde_json::Value::Null,
            wants: &wants,
        };

        assert_eq!(
            dispatch.ask("diary", &asked),
            Some(Ok(Answer::Json(serde_json::json!(0))))
        );
        assert!(dispatch.ask("nothing", &asked).is_none());
    }
}
