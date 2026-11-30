//! What the app knows is wrong with a source, for the Problems list (rule 13 of
//! `docs/plan.md`): what a live source's server itself says, the stretches without a
//! connection, the times this app held the server back, and a bridge set up to drop
//! bursts; for files, what could not be read. Problems about one topic (a channel that
//! cannot be read, messages that would not decode) are kept with the topic, and the
//! panels' own with their processors, and added when the list is asked for.
//!
//! Nothing here promises a count of what was lost: a server that drops messages while
//! held back does not say how many, and neither can we.

use std::collections::VecDeque;
use std::time::Duration;

use disrupt_foxglove_ws::{Level as ServerLevel, Status};

/// How serious a problem is: the server's own levels, used for ours too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// For information.
    Info,
    /// Something may be wrong, or something may have been lost.
    Warning,
    /// Something is wrong.
    Error,
}

impl Level {
    /// The level's name on the wire and on screen.
    pub fn name(self) -> &'static str {
        match self {
            Level::Info => "info",
            Level::Warning => "warning",
            Level::Error => "error",
        }
    }
}

impl From<ServerLevel> for Level {
    fn from(level: ServerLevel) -> Self {
        match level {
            ServerLevel::Info => Level::Info,
            ServerLevel::Warning => Level::Warning,
            ServerLevel::Error => Level::Error,
        }
    }
}

/// What sort of problem it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The server said it.
    Status,
    /// The connection was lost, for a stretch.
    Lost,
    /// The bridge keeps one message per topic, so bursts are lost.
    KeepsOne,
    /// The bridge could not be asked how many messages it keeps.
    BridgeUnchecked,
    /// A channel whose messages cannot be read.
    Unreadable,
    /// Two channels on one topic; only the first is read.
    Duplicate,
    /// Messages that would not decode, or a path that could not be read from them.
    Decoding,
    /// Messages that arrived after a later one, and so are not plotted.
    Late,
    /// This app stopped reading the server for a while.
    HeldBack,
    /// A panel's processor could not keep up, so messages were left out of its panels.
    FellBehind,
    /// Something in the files open could not be read, or had to be read through.
    File,
}

impl Kind {
    /// The kind's name on the wire.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Status => "status",
            Kind::Lost => "lost",
            Kind::KeepsOne => "keeps_one",
            Kind::BridgeUnchecked => "bridge_unchecked",
            Kind::Unreadable => "unreadable",
            Kind::Duplicate => "duplicate",
            Kind::Decoding => "decoding",
            Kind::Late => "late",
            Kind::HeldBack => "held_back",
            Kind::FellBehind => "fell_behind",
            Kind::File => "file",
        }
    }
}

/// What the person can do about a problem from the Problems list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Ask the bridge again how many messages it keeps ([`crate::Sources::check_bridge`]),
    /// which it was last asked at `checked_ns` (nanoseconds since 1970), if ever.
    CheckBridge {
        /// When it was last asked; `None` when it could not be.
        checked_ns: Option<i64>,
    },
}

impl Action {
    /// The action's name on the wire.
    pub fn name(self) -> &'static str {
        match self {
            Action::CheckBridge { .. } => "check_bridge",
        }
    }
}

/// One problem, as the Problems list shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    /// How serious it is.
    pub level: Level,
    /// What sort it is.
    pub kind: Kind,
    /// The topic it is about, if it is about one.
    pub topic: Option<String>,
    /// What it says, in words.
    pub message: String,
    /// How many times it happened, where that is counted.
    pub count: Option<u64>,
    /// When it began, in nanoseconds since 1970 on this computer's clock.
    pub from_ns: Option<i64>,
    /// When it ended, for a stretch that has.
    pub until_ns: Option<i64>,
    /// What the person can do about it from the list, if anything.
    pub action: Option<Action>,
}

/// The most statuses kept; the oldest go first.
pub const MOST_STATUSES: usize = 100;
/// The most stretches kept of each kind.
pub const MOST_STRETCHES: usize = 50;
/// Times held back closer than this to the last are one stretch.
pub const HELD_TOGETHER_NS: i64 = 1_000_000_000;

#[derive(Debug, Clone)]
struct Said {
    id: Option<String>,
    level: Level,
    message: String,
    at_ns: i64,
}

#[derive(Debug, Clone)]
struct Held {
    from_ns: i64,
    until_ns: i64,
    waited: Duration,
    times: u64,
}

#[derive(Debug, Clone)]
struct Gone {
    from_ns: i64,
    until_ns: Option<i64>,
    why: String,
}

/// What is known of a ROS 2 bridge's settings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum Bridge {
    /// Not asked, or not a ROS 2 foxglove_bridge.
    #[default]
    Unknown,
    /// It said, at `checked_ns`; `warning` is what its settings will lose, if anything.
    Said {
        warning: Option<String>,
        checked_ns: i64,
    },
    /// It could not be asked, for the reason given.
    Unchecked { why: String },
}

/// The problems of one source that are not about one topic.
#[derive(Debug, Clone, Default)]
pub struct Book {
    said: VecDeque<Said>,
    held: VecDeque<Held>,
    gone: VecDeque<Gone>,
    bridge: Bridge,
}

impl Book {
    /// A Foxglove WebSocket server said something for the person.
    pub fn status(&mut self, status: Status, at_ns: i64) {
        self.said(status.level.into(), status.message, status.id, at_ns);
    }

    /// The server said `message` for the person, at `level`; one said again under the same
    /// `id` replaces the one before.
    pub fn said(&mut self, level: Level, message: String, id: Option<String>, at_ns: i64) {
        if let Some(id) = &id {
            self.said.retain(|said| said.id.as_ref() != Some(id));
        }
        if self.said.len() == MOST_STATUSES {
            self.said.pop_front();
        }
        self.said.push_back(Said {
            id,
            level,
            message,
            at_ns,
        });
    }

    /// What the server said at error level at or after `at_ns`, oldest first.
    pub fn errors_since(&self, at_ns: i64) -> impl Iterator<Item = &str> {
        self.said
            .iter()
            .filter(move |said| said.level == Level::Error && said.at_ns >= at_ns)
            .map(|said| said.message.as_str())
    }

    /// The server took these statuses back.
    pub fn remove_statuses(&mut self, ids: &[String]) {
        self.said
            .retain(|said| said.id.as_ref().is_none_or(|id| !ids.contains(id)));
    }

    /// This app stopped reading the server for `waited` from `from_ns`.
    pub fn held_back(&mut self, from_ns: i64, waited: Duration) {
        let until_ns = from_ns.saturating_add(i64::try_from(waited.as_nanos()).unwrap_or(i64::MAX));
        if let Some(last) = self.held.back_mut()
            && from_ns - last.until_ns <= HELD_TOGETHER_NS
        {
            last.until_ns = last.until_ns.max(until_ns);
            last.waited += waited;
            last.times += 1;
            return;
        }
        if self.held.len() == MOST_STRETCHES {
            self.held.pop_front();
        }
        self.held.push_back(Held {
            from_ns,
            until_ns,
            waited,
            times: 1,
        });
    }

    /// The connection was lost at `at_ns`, for the reason given.
    pub fn lost(&mut self, at_ns: i64, why: String) {
        if self.gone.back().is_some_and(|gone| gone.until_ns.is_none()) {
            return;
        }
        if self.gone.len() == MOST_STRETCHES {
            self.gone.pop_front();
        }
        self.gone.push_back(Gone {
            from_ns: at_ns,
            until_ns: None,
            why,
        });
    }

    /// The connection is back at `at_ns`.
    pub fn back(&mut self, at_ns: i64) {
        if let Some(gone) = self.gone.back_mut()
            && gone.until_ns.is_none()
        {
            gone.until_ns = Some(at_ns);
        }
    }

    /// What the bridge said, at `checked_ns`, now or when it was last asked: what its
    /// settings will lose, or `None` when they are fine.
    pub fn bridge_said(&mut self, warning: Option<String>, checked_ns: i64) {
        self.bridge = Bridge::Said {
            warning,
            checked_ns,
        };
    }

    /// The bridge could not be asked what it keeps, for the reason given.
    pub fn bridge_unchecked(&mut self, why: String) {
        self.bridge = Bridge::Unchecked { why };
    }

    /// Nothing is known of the bridge's settings: it is not one that says.
    pub fn bridge_unknown(&mut self) {
        self.bridge = Bridge::Unknown;
    }

    /// Everything here, the connection first, then the bridge's settings, then what
    /// the server said and when this app held it back, newest first.
    pub fn problems(&self) -> Vec<Problem> {
        let mut out = Vec::new();
        for gone in self.gone.iter().rev() {
            out.push(Problem {
                level: Level::Error,
                kind: Kind::Lost,
                topic: None,
                message: match gone.until_ns {
                    None => format!(
                        "Lost the connection: {}. Reaching for it again; nothing arrives until it is back.",
                        gone.why
                    ),
                    Some(_) => format!(
                        "The connection was lost: {}. Nothing arrived until it was back.",
                        gone.why
                    ),
                },
                count: None,
                from_ns: Some(gone.from_ns),
                until_ns: gone.until_ns,
                action: None,
            });
        }
        match &self.bridge {
            Bridge::Said {
                warning: Some(warning),
                checked_ns,
            } => out.push(Problem {
                level: Level::Warning,
                kind: Kind::KeepsOne,
                topic: None,
                message: warning.clone(),
                count: None,
                from_ns: None,
                until_ns: None,
                action: Some(Action::CheckBridge {
                    checked_ns: Some(*checked_ns),
                }),
            }),
            Bridge::Unchecked { why } => out.push(Problem {
                level: Level::Info,
                kind: Kind::BridgeUnchecked,
                topic: None,
                message: format!(
                    "Could not ask this bridge how many messages it keeps per topic: {why}. \
                     One that keeps one loses all but the last message of every burst, \
                     without saying so."
                ),
                count: None,
                from_ns: None,
                until_ns: None,
                action: Some(Action::CheckBridge { checked_ns: None }),
            }),
            Bridge::Said { warning: None, .. } | Bridge::Unknown => {}
        }
        for said in self.said.iter().rev() {
            out.push(Problem {
                level: said.level,
                kind: Kind::Status,
                topic: None,
                message: said.message.clone(),
                count: None,
                from_ns: Some(said.at_ns),
                until_ns: None,
                action: None,
            });
        }
        for held in self.held.iter().rev() {
            out.push(Problem {
                level: Level::Warning,
                kind: Kind::HeldBack,
                topic: None,
                message: format!(
                    "This app held the server back for {:.1} s in all, so it may have dropped messages then without saying so.",
                    held.waited.as_secs_f64()
                ),
                count: Some(held.times),
                from_ns: Some(held.from_ns),
                until_ns: Some(held.until_ns),
                action: None,
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(level: ServerLevel, message: &str, id: Option<&str>) -> Status {
        Status {
            level,
            message: message.into(),
            id: id.map(Into::into),
        }
    }

    fn kinds(book: &Book) -> Vec<Kind> {
        book.problems().iter().map(|p| p.kind).collect()
    }

    #[test]
    fn status_should_be_listed_with_the_servers_level_newest_first() {
        let mut book = Book::default();
        book.status(status(ServerLevel::Warning, "disk nearly full", None), 1);
        book.status(status(ServerLevel::Error, "camera gone", None), 2);

        let problems = book.problems();

        assert_eq!(
            problems
                .iter()
                .map(|p| (p.level, p.message.as_str()))
                .collect::<Vec<_>>(),
            [
                (Level::Error, "camera gone"),
                (Level::Warning, "disk nearly full")
            ]
        );
    }

    #[test]
    fn remove_statuses_should_take_back_only_those_named() {
        let mut book = Book::default();
        book.status(status(ServerLevel::Warning, "disk", Some("disk")), 1);
        book.status(status(ServerLevel::Info, "kept", None), 2);

        book.remove_statuses(&["disk".to_string()]);

        assert_eq!(book.problems().len(), 1);
        assert_eq!(book.problems()[0].message, "kept");
    }

    #[test]
    fn status_sent_again_under_its_id_should_replace_the_one_before() {
        let mut book = Book::default();
        book.status(status(ServerLevel::Warning, "90% full", Some("disk")), 1);
        book.status(status(ServerLevel::Error, "95% full", Some("disk")), 2);

        assert_eq!(book.problems().len(), 1);
        assert_eq!(book.problems()[0].message, "95% full");
    }

    #[test]
    fn status_should_keep_at_most_the_most_statuses() {
        let mut book = Book::default();
        for n in 0..MOST_STATUSES + 5 {
            book.status(status(ServerLevel::Info, &n.to_string(), None), n as i64);
        }

        let problems = book.problems();

        assert_eq!(problems.len(), MOST_STATUSES);
        assert_eq!(problems.last().map(|p| p.message.as_str()), Some("5"));
    }

    #[test]
    fn held_back_should_join_waits_close_together_into_one_stretch() {
        let mut book = Book::default();
        book.held_back(0, Duration::from_millis(20));
        book.held_back(500_000_000, Duration::from_millis(30));
        book.held_back(5_000_000_000, Duration::from_millis(10));

        let problems = book.problems();

        assert_eq!(problems.len(), 2);
        // Newest first.
        assert_eq!(problems[1].count, Some(2));
        assert_eq!(problems[1].from_ns, Some(0));
        assert_eq!(problems[1].until_ns, Some(530_000_000));
        assert!(
            problems[1].message.contains("0.1 s"),
            "{}",
            problems[1].message
        );
    }

    #[test]
    fn lost_should_be_a_stretch_that_ends_when_the_connection_is_back() {
        let mut book = Book::default();
        book.lost(10, "the connection dropped".into());
        book.lost(11, "connection refused".into());

        let open = book.problems();
        book.back(20);
        let closed = book.problems();

        assert_eq!(open.len(), 1);
        assert_eq!((open[0].from_ns, open[0].until_ns), (Some(10), None));
        assert!(open[0].message.contains("Reaching for it again"));
        assert_eq!(
            (closed[0].from_ns, closed[0].until_ns),
            (Some(10), Some(20))
        );
    }

    #[test]
    fn problems_should_list_the_connection_then_settings_then_statuses_then_holds() {
        let mut book = Book::default();
        book.held_back(0, Duration::from_millis(20));
        book.status(status(ServerLevel::Info, "hello", None), 1);
        book.bridge_said(Some("keeps one".into()), 1);
        book.lost(2, "gone".into());

        assert_eq!(
            kinds(&book),
            [Kind::Lost, Kind::KeepsOne, Kind::Status, Kind::HeldBack]
        );
    }

    #[test]
    fn keeps_one_should_be_taken_back_once_known_to_be_fine() {
        let mut book = Book::default();
        book.bridge_said(Some("keeps one".into()), 1);
        book.bridge_said(None, 2);

        assert!(book.problems().is_empty());
    }

    #[test]
    fn keeps_one_should_offer_to_check_again_saying_when_it_was_checked() {
        let mut book = Book::default();
        book.bridge_said(Some("keeps one".into()), 42);

        let problems = book.problems();

        assert_eq!(problems.len(), 1);
        assert_eq!(
            problems[0].action,
            Some(Action::CheckBridge {
                checked_ns: Some(42)
            })
        );
        assert_eq!(problems[0].level, Level::Warning);
    }

    #[test]
    fn bridge_that_could_not_be_asked_should_say_why_and_offer_a_check() {
        let mut book = Book::default();
        book.bridge_unchecked("`/foxglove_bridge/get_parameters` did not answer within 2 s".into());

        let problems = book.problems();

        assert_eq!(kinds(&book), [Kind::BridgeUnchecked]);
        assert_eq!(problems[0].level, Level::Info);
        assert!(
            problems[0].message.contains("did not answer within 2 s"),
            "{}",
            problems[0].message
        );
        assert_eq!(
            problems[0].action,
            Some(Action::CheckBridge { checked_ns: None })
        );
    }

    #[test]
    fn bridge_unknown_should_take_back_what_was_said_of_it() {
        let mut book = Book::default();
        book.bridge_unchecked("no answer".into());
        book.bridge_unknown();

        assert!(book.problems().is_empty());
    }
}
