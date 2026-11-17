//! Where agents mark episodes and look them up.
//!
//! Episodes are kept beside the recordings (`disrupt_recorder`), which depends on this
//! crate to record agents' calls, so this crate cannot reach them directly. The
//! recordings come in through [`EpisodeBook`] instead, given to [`crate::Tools`] with
//! [`crate::Tools::with_episodes`].

/// A stretch of a machine's time an agent marks as an episode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpisodeMark {
    /// The address of the machine it happened on.
    pub machine: String,
    /// What to call it; empty names it by its number.
    pub name: String,
    /// What happened; may be empty.
    pub note: String,
    /// The agent's name, as the operator sees it beside its calls.
    pub by: String,
    /// When it began, nanoseconds since 1970.
    pub t0_ns: i64,
    /// When it ended.
    pub t1_ns: i64,
}

/// An episode, as an agent is told of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookedEpisode {
    /// Its number.
    pub id: u64,
    /// What it is called.
    pub name: String,
    /// What happened.
    pub note: String,
    /// Who marked it: `operator`, or an agent's name.
    pub by: String,
    /// When it began, nanoseconds since 1970.
    pub t0_ns: i64,
    /// When it ended.
    pub t1_ns: i64,
}

/// Where episodes are kept. Both calls may block on a file; the tools call them off
/// the async threads.
pub trait EpisodeBook: Send + Sync {
    /// Keeps `mark` as an episode and gives it back with its number, or says why not.
    fn mark(&self, mark: EpisodeMark) -> Result<BookedEpisode, String>;

    /// The episodes of `machine` with any part from `t0_ns` to `t1_ns`, oldest first.
    fn within(&self, machine: &str, t0_ns: i64, t1_ns: i64) -> Vec<BookedEpisode>;
}
