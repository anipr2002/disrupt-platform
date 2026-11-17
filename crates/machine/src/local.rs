//! A viam-server this app starts itself from a configuration file, and the log it
//! writes.
//!
//! viam-server's API offers no way to read its log, so the log of a machine is only
//! available when this app runs it and reads what it prints (see `docs/learnings.md`).

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};

use crate::MachineError;

/// How many log entries are kept, the newest.
pub const LOG_CAPACITY: usize = 20_000;

/// How bad a log entry says things are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Detail for whoever is debugging.
    Debug,
    /// Things going as they should.
    Info,
    /// Something to look at.
    Warn,
    /// Something failed. viam-server's panics and fatal errors count as errors.
    Error,
}

impl Level {
    fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "DEBUG" => Self::Debug,
            "INFO" => Self::Info,
            "WARN" => Self::Warn,
            "ERROR" | "DPANIC" | "PANIC" | "FATAL" => Self::Error,
            _ => return None,
        })
    }
}

/// One entry of a machine's log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    /// When viam-server wrote it, in nanoseconds since 1970, on this computer's clock.
    pub t_ns: i64,
    /// How bad it says things are.
    pub level: Level,
    /// The part of viam-server that wrote it, such as `rdk.resource_manager`.
    pub logger: String,
    /// The source file and line that wrote it.
    pub caller: String,
    /// What it says. A message that went on over several lines keeps them.
    pub message: String,
    /// The structured fields after the message, as viam-server's JSON, if any.
    pub fields: Option<String>,
}

/// What one line of viam-server's output is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Line {
    /// The start of an entry.
    Entry(LogEntry),
    /// More of the entry before it, such as a line of a stack trace.
    More(String),
}

/// Reads one line of viam-server's console output, which is tab-separated:
/// time, level, logger, caller, message, then the fields as JSON when there are any.
/// A line not in that form carries on the entry before it.
pub(crate) fn parse_line(line: &str) -> Line {
    let mut parts = line.splitn(6, '\t');
    let (Some(time), Some(level), Some(logger), Some(caller), Some(message)) = (
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
    ) else {
        return Line::More(line.to_owned());
    };
    let (Some(t_ns), Some(level)) = (parse_time(time), Level::parse(level)) else {
        return Line::More(line.to_owned());
    };
    Line::Entry(LogEntry {
        t_ns,
        level,
        logger: logger.to_owned(),
        caller: caller.to_owned(),
        message: message.to_owned(),
        fields: parts.next().filter(|f| !f.is_empty()).map(str::to_owned),
    })
}

/// Reads a UTC time as viam-server writes it, `2026-11-13T16:53:21.580Z`, as
/// nanoseconds since 1970.
fn parse_time(text: &str) -> Option<i64> {
    let text = text.strip_suffix('Z')?;
    let (date, time) = text.split_once('T')?;
    let mut date = date.split('-');
    let year: i64 = date.next()?.parse().ok()?;
    let month: i64 = date.next()?.parse().ok()?;
    let day: i64 = date.next()?.parse().ok()?;
    let (clock, fraction) = time.split_once('.').unwrap_or((time, ""));
    let mut clock = clock.split(':');
    let hour: i64 = clock.next()?.parse().ok()?;
    let minute: i64 = clock.next()?.parse().ok()?;
    let second: i64 = clock.next()?.parse().ok()?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
        || fraction.len() > 9
        || !fraction.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let nanos: i64 = if fraction.is_empty() {
        0
    } else {
        format!("{fraction:0<9}").parse().ok()?
    };
    let days = days_since_1970(year, month, day);
    Some(((days * 24 + hour) * 60 + minute) * 60_000_000_000 + second * 1_000_000_000 + nanos)
}

/// Days from 1970-01-01 to the given date, in the proleptic Gregorian calendar.
fn days_since_1970(year: i64, month: i64, day: i64) -> i64 {
    // Howard Hinnant's days_from_civil: years start in March, so leap days come last.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month_from_march = (month + 9) % 12;
    let day_of_year = (153 * month_from_march + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The newest entries of a log, oldest first, never going back in time.
#[derive(Debug, Default)]
pub(crate) struct LogBook {
    entries: VecDeque<LogEntry>,
}

impl LogBook {
    /// Adds a line of output: a new entry, or more of the last one.
    pub(crate) fn add(&mut self, line: Line) {
        match line {
            Line::Entry(mut entry) => {
                // Kept in time order, so a window can be found by searching. viam-server
                // writes from many threads, and two may race by a microsecond.
                if let Some(last) = self.entries.back() {
                    entry.t_ns = entry.t_ns.max(last.t_ns);
                }
                if self.entries.len() == LOG_CAPACITY {
                    self.entries.pop_front();
                }
                self.entries.push_back(entry);
            }
            Line::More(text) => {
                if let Some(last) = self.entries.back_mut() {
                    last.message.push('\n');
                    last.message.push_str(&text);
                }
            }
        }
    }

    /// The newest `limit` entries written from `t0_ns` to `t1_ns`, both included,
    /// oldest first, and how many there are in that stretch in all.
    pub(crate) fn window(&self, t0_ns: i64, t1_ns: i64, limit: usize) -> (Vec<LogEntry>, usize) {
        let start = self.entries.partition_point(|e| e.t_ns < t0_ns);
        let end = self.entries.partition_point(|e| e.t_ns <= t1_ns);
        let total = end.saturating_sub(start);
        let first = end.saturating_sub(limit).max(start);
        (
            self.entries.range(first..end.max(first)).cloned().collect(),
            total,
        )
    }

    /// The newest `limit` entries written from `t0_ns` to `t1_ns` that `filter` lets
    /// through, oldest first, and how many in that stretch it lets through in all.
    pub(crate) fn matching(
        &self,
        t0_ns: i64,
        t1_ns: i64,
        limit: usize,
        filter: &LogFilter,
    ) -> (Vec<LogEntry>, usize) {
        if filter.is_everything() {
            return self.window(t0_ns, t1_ns, limit);
        }
        let start = self.entries.partition_point(|e| e.t_ns < t0_ns);
        let end = self.entries.partition_point(|e| e.t_ns <= t1_ns);
        filter.newest(self.entries.range(start..end.max(start)), limit)
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Which entries of a log a person asked to see: those at least as serious as a level,
/// and those that mention some text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LogFilter {
    /// The least serious level let through; `None` lets every level through.
    pub min_level: Option<Level>,
    /// Text that the message, the fields or the logger's name must contain, whatever
    /// its case. Blank lets everything through.
    pub text: String,
}

impl LogFilter {
    /// Whether it lets every entry through, so there is nothing to look at.
    pub fn is_everything(&self) -> bool {
        self.min_level.is_none() && self.text.trim().is_empty()
    }

    /// Whether `entry` is one asked for.
    pub fn matches(&self, entry: &LogEntry) -> bool {
        if self.min_level.is_some_and(|least| entry.level < least) {
            return false;
        }
        let wanted = self.text.trim().to_lowercase();
        wanted.is_empty()
            || [
                Some(entry.message.as_str()),
                entry.fields.as_deref(),
                Some(entry.logger.as_str()),
            ]
            .into_iter()
            .flatten()
            .any(|text| text.to_lowercase().contains(&wanted))
    }

    /// The newest `limit` of `entries` it lets through, in the order given, and how many
    /// it lets through in all.
    pub fn newest<'a>(
        &self,
        entries: impl Iterator<Item = &'a LogEntry>,
        limit: usize,
    ) -> (Vec<LogEntry>, usize) {
        let mut kept: VecDeque<LogEntry> = VecDeque::new();
        let mut total = 0;
        for entry in entries.filter(|entry| self.matches(entry)) {
            total += 1;
            if limit == 0 {
                continue;
            }
            if kept.len() == limit {
                kept.pop_front();
            }
            kept.push_back(entry.clone());
        }
        (kept.into(), total)
    }
}

/// The address viam-server serves on according to `config`, its JSON configuration:
/// `network.bind_address`, or `localhost:8080` when none is given, as viam-server does.
/// An address that listens on every interface is reached through `localhost`.
pub fn address_of(config: &str) -> Result<String, MachineError> {
    let config: serde_json::Value =
        serde_json::from_str(config).map_err(|error| MachineError::BadConfig {
            reason: format!("not JSON: {error}"),
        })?;
    if !config.is_object() {
        return Err(MachineError::BadConfig {
            reason: "a configuration is a JSON object".to_owned(),
        });
    }
    let bound = match config.pointer("/network/bind_address") {
        None => return Ok("localhost:8080".to_owned()),
        Some(serde_json::Value::String(address)) => address.trim(),
        Some(_) => {
            return Err(MachineError::BadConfig {
                reason: "network.bind_address must be a string".to_owned(),
            });
        }
    };
    let (host, port) = bound
        .rsplit_once(':')
        .ok_or_else(|| MachineError::BadConfig {
            reason: format!("network.bind_address {bound:?} has no port"),
        })?;
    let host = match host {
        "" | "0.0.0.0" | "[::]" | "::" => "localhost",
        host => host,
    };
    Ok(format!("{host}:{port}"))
}

/// Where viam-server is: `VIAM_SERVER` if set, else the first found on the `PATH` or
/// where Homebrew and Viam's installer put it. An app opened from the Finder gets a
/// short `PATH`, which is why the usual places are tried as well.
pub fn find_viam_server() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("VIAM_SERVER") {
        return Some(PathBuf::from(path));
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .chain(
            ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"]
                .into_iter()
                .map(PathBuf::from),
        )
        .map(|dir| dir.join("viam-server"))
        .find(|candidate| candidate.is_file())
}

/// Starts viam-server under `sh`, which stops it with SIGTERM as soon as this app's end
/// of its standard input closes. That happens when the app lets go of it and also when
/// the app dies without warning, so a viam-server started here never outlives the app.
/// viam-server stops its modules when told to stop this way.
const SUPERVISE: &str = r#"
exec 3<&0
"$1" -config "$2" 3<&- &
pid=$!
{ read -r _ <&3; kill -TERM "$pid"; } >/dev/null 2>&1 &
exec 3<&-
wait "$pid"
"#;

/// A viam-server started by this app.
pub(crate) struct Started {
    pub(crate) child: Child,
    /// Closing this tells viam-server to stop.
    pub(crate) stop: ChildStdin,
}

/// Starts `program` (viam-server) with the configuration file `config`, sending every
/// line it prints to `line`.
pub(crate) fn start(
    program: &Path,
    config: &Path,
    line: impl Fn(&str) + Send + Sync + 'static,
) -> Result<Started, MachineError> {
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(SUPERVISE)
        .arg("sh")
        .arg(program)
        .arg(config)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| MachineError::CannotRun {
            reason: format!("could not start {}: {error}", program.display()),
        })?;
    let (Some(stop), Some(stdout), Some(stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        return Err(MachineError::CannotRun {
            reason: "viam-server's output could not be read".to_owned(),
        });
    };
    let line = std::sync::Arc::new(line);
    for output in [
        Box::new(stdout) as Box<dyn tokio::io::AsyncRead + Send + Unpin>,
        Box::new(stderr),
    ] {
        let line = std::sync::Arc::clone(&line);
        tokio::spawn(async move {
            let mut lines = BufReader::new(output).lines();
            while let Ok(Some(text)) = lines.next_line().await {
                line(&text);
            }
        });
    }
    Ok(Started { child, stop })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: &str = "2026-11-13T16:53:21.586Z\tINFO\trdk\tserver/entrypoint.go:91\tviam-server\t{\"version\":\"v1.16.0\"}";

    fn entry(t_ns: i64, message: &str) -> Line {
        Line::Entry(LogEntry {
            t_ns,
            level: Level::Info,
            logger: "rdk".to_owned(),
            caller: "a.go:1".to_owned(),
            message: message.to_owned(),
            fields: None,
        })
    }

    #[test]
    fn parse_line_should_read_every_part_of_an_entry() {
        assert_eq!(
            parse_line(LINE),
            Line::Entry(LogEntry {
                t_ns: 1_794_588_801_586_000_000,
                level: Level::Info,
                logger: "rdk".to_owned(),
                caller: "server/entrypoint.go:91".to_owned(),
                message: "viam-server".to_owned(),
                fields: Some("{\"version\":\"v1.16.0\"}".to_owned()),
            })
        );
    }

    #[test]
    fn parse_line_should_leave_fields_out_when_there_are_none() {
        let line = "2026-11-13T16:53:21.580Z\tWARN\trdk.config\tconfig/x.go:45\tLog level initialized: info";

        let Line::Entry(entry) = parse_line(line) else {
            panic!("expected an entry")
        };
        assert_eq!(
            (entry.level, entry.message.as_str(), entry.fields),
            (Level::Warn, "Log level initialized: info", None)
        );
    }

    #[test]
    fn parse_line_should_count_panics_and_fatal_errors_as_errors() {
        for level in ["ERROR", "DPANIC", "PANIC", "FATAL"] {
            let line = format!("2026-11-13T16:53:21Z\t{level}\trdk\ta.go:1\tdied");

            assert!(
                matches!(
                    parse_line(&line),
                    Line::Entry(LogEntry {
                        level: Level::Error,
                        ..
                    })
                ),
                "{level}"
            );
        }
    }

    #[test]
    fn parse_line_should_call_anything_else_more_of_the_last_entry() {
        assert_eq!(
            parse_line("\tgoroutine 1 [running]:"),
            Line::More("\tgoroutine 1 [running]:".to_owned())
        );
    }

    #[test]
    fn parse_line_should_not_take_a_line_with_a_bad_time_for_an_entry() {
        let line = "yesterday\tINFO\trdk\ta.go:1\thello";

        assert_eq!(parse_line(line), Line::More(line.to_owned()));
    }

    #[test]
    fn parse_time_should_read_whole_seconds_and_nanoseconds() {
        assert_eq!(
            (
                parse_time("1970-01-01T00:00:01Z"),
                parse_time("2000-02-29T12:00:00.000000001Z")
            ),
            (Some(1_000_000_000), Some(951_825_600_000_000_001))
        );
    }

    #[test]
    fn parse_time_should_refuse_a_time_with_no_zone() {
        assert_eq!(parse_time("2026-11-13T16:53:21.586"), None);
    }

    #[test]
    fn log_book_should_add_more_lines_to_the_last_entry() {
        let mut book = LogBook::default();
        book.add(entry(10, "panic: oh no"));
        book.add(Line::More("goroutine 1".to_owned()));

        let (entries, _) = book.window(0, 100, 10);

        assert_eq!(entries[0].message, "panic: oh no\ngoroutine 1");
    }

    #[test]
    fn log_book_should_give_the_newest_entries_of_a_window_and_count_them_all() {
        let mut book = LogBook::default();
        for t in [5, 10, 20, 30, 40] {
            book.add(entry(t, &t.to_string()));
        }

        let (entries, total) = book.window(10, 30, 2);

        let messages: Vec<&str> = entries.iter().map(|e| e.message.as_str()).collect();
        assert_eq!((messages, total), (vec!["20", "30"], 3));
    }

    #[test]
    fn log_book_should_never_go_back_in_time() {
        let mut book = LogBook::default();
        book.add(entry(50, "first"));
        book.add(entry(49, "raced"));

        let (entries, _) = book.window(50, 50, 10);

        assert_eq!(entries.len(), 2);
    }

    fn with(t_ns: i64, level: Level, logger: &str, message: &str, fields: Option<&str>) -> Line {
        Line::Entry(LogEntry {
            t_ns,
            level,
            logger: logger.to_owned(),
            caller: "a.go:1".to_owned(),
            message: message.to_owned(),
            fields: fields.map(str::to_owned),
        })
    }

    fn messages(entries: &[LogEntry]) -> Vec<&str> {
        entries.iter().map(|e| e.message.as_str()).collect()
    }

    /// A small log: one entry of each level, with different loggers and fields.
    fn mixed() -> LogBook {
        let mut book = LogBook::default();
        book.add(with(10, Level::Debug, "rdk.net", "dialing", None));
        book.add(with(
            20,
            Level::Info,
            "rdk.resource_manager",
            "built motor1",
            None,
        ));
        book.add(with(
            30,
            Level::Warn,
            "rdk.components.motor",
            "slow read",
            Some(r#"{"component":"Motor1"}"#),
        ));
        book.add(with(40, Level::Error, "rdk", "board gone", None));
        book
    }

    #[test]
    fn log_filter_should_let_through_only_entries_as_serious_as_the_level() {
        let filter = LogFilter {
            min_level: Some(Level::Warn),
            text: String::new(),
        };

        let (entries, total) = mixed().matching(0, i64::MAX, 10, &filter);

        assert_eq!(
            (messages(&entries), total),
            (vec!["slow read", "board gone"], 2)
        );
    }

    #[test]
    fn log_filter_should_find_text_in_the_message_the_fields_or_the_logger_whatever_its_case() {
        let find = |text: &str| {
            let filter = LogFilter {
                min_level: None,
                text: text.to_owned(),
            };
            let (entries, _) = mixed().matching(0, i64::MAX, 10, &filter);
            messages(&entries)
                .into_iter()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };

        assert_eq!(find("MOTOR1"), vec!["built motor1", "slow read"]);
        assert_eq!(find("resource_manager"), vec!["built motor1"]);
        assert_eq!(find("  gone "), vec!["board gone"]);
    }

    #[test]
    fn log_filter_should_give_the_newest_matches_and_count_them_all() {
        let filter = LogFilter {
            min_level: Some(Level::Info),
            text: String::new(),
        };

        let (entries, total) = mixed().matching(0, i64::MAX, 2, &filter);

        assert_eq!(
            (messages(&entries), total),
            (vec!["slow read", "board gone"], 3)
        );
    }

    #[test]
    fn log_filter_should_keep_to_the_stretch_of_time_asked_for() {
        let filter = LogFilter {
            min_level: Some(Level::Debug),
            text: String::new(),
        };

        let (entries, total) = mixed().matching(15, 35, 10, &filter);

        assert_eq!(
            (messages(&entries), total),
            (vec!["built motor1", "slow read"], 2)
        );
    }

    #[test]
    fn log_filter_should_count_matches_even_when_none_are_asked_for() {
        let filter = LogFilter {
            min_level: Some(Level::Error),
            text: String::new(),
        };

        let (entries, total) = mixed().matching(0, i64::MAX, 0, &filter);

        assert_eq!((entries.len(), total), (0, 1));
    }

    #[test]
    fn log_filter_should_let_everything_through_when_blank() {
        assert!(LogFilter::default().is_everything());
        assert!(
            LogFilter {
                min_level: None,
                text: "  ".to_owned()
            }
            .is_everything()
        );
        assert!(
            !LogFilter {
                min_level: Some(Level::Debug),
                text: String::new()
            }
            .is_everything()
        );
    }

    #[test]
    fn log_book_should_keep_only_the_newest_entries() {
        let mut book = LogBook::default();
        for t in 0..=i64::try_from(LOG_CAPACITY).expect("fits") {
            book.add(entry(t, ""));
        }

        let (entries, total) = book.window(0, i64::MAX, usize::MAX);

        assert_eq!((entries[0].t_ns, total), (1, LOG_CAPACITY));
    }

    #[test]
    fn address_of_should_read_the_bind_address() {
        assert_eq!(
            address_of(r#"{"network":{"bind_address":"192.168.1.4:9090"}}"#),
            Ok("192.168.1.4:9090".to_owned())
        );
    }

    #[test]
    fn address_of_should_default_to_port_8080() {
        assert_eq!(
            address_of(r#"{"components":[]}"#),
            Ok("localhost:8080".to_owned())
        );
    }

    #[test]
    fn address_of_should_reach_every_interface_through_localhost() {
        for bound in [":8081", "0.0.0.0:8081", "[::]:8081"] {
            let config = format!(r#"{{"network":{{"bind_address":"{bound}"}}}}"#);

            assert_eq!(
                address_of(&config),
                Ok("localhost:8081".to_owned()),
                "{bound}"
            );
        }
    }

    #[test]
    fn address_of_should_refuse_what_is_not_a_configuration() {
        assert!(matches!(
            address_of("[1, 2]"),
            Err(MachineError::BadConfig { .. })
        ));
        assert!(matches!(
            address_of("{"),
            Err(MachineError::BadConfig { .. })
        ));
    }
}
