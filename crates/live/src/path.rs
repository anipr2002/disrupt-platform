//! Message paths typed for a plot: checked and completed against the topics a source
//! offers as they are typed, and, once they fit, made into a way to read one number from
//! each message.
//!
//! The topic at the start of a path is completed here, from the source's topics, since
//! `disrupt_paths` knows nothing of topics; everything after it is `disrupt_paths`'s.
//! A path is read straight from the message's bytes by a compiled reader where the
//! encoding allows (ROS 1 and CDR), and from the decoded message otherwise.

use disrupt_decode::Decoder;
use disrupt_paths::{Checked, Encoding, Path, Reader, Series, Variables};

/// The most suggestions given at once.
pub const MOST_SUGGESTIONS: usize = 100;

/// One topic as a path is checked against it.
#[derive(Debug, Clone, Copy)]
pub struct TopicRef<'a> {
    /// Its name.
    pub name: &'a str,
    /// Its schema's name, shown beside it as a suggestion.
    pub schema: &'a str,
    /// The channel's message encoding.
    pub encoding: &'a str,
    /// How its messages are read, or why they cannot be.
    pub decoder: Result<&'a Decoder, &'a str>,
}

/// Where in the text a problem is, by byte offsets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathProblem {
    /// What is wrong, and what to write instead.
    pub message: String,
    /// The first byte it is about.
    pub start: usize,
    /// The byte after the last.
    pub end: usize,
}

/// One suggestion for what to write next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    /// What to write in place of the part of the text being replaced.
    pub text: String,
    /// What it is: a topic's schema, a field's type, what a function does.
    pub detail: String,
}

/// What a path typed for a plot is, so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathCheck {
    /// Why it cannot be plotted, or `None` when it can.
    pub problem: Option<PathProblem>,
    /// The type of the value it reaches, once it fits the topic's definition.
    pub type_name: Option<String>,
    /// The part of the text a suggestion replaces, by byte offsets.
    pub replace: (usize, usize),
    /// What can come next, best first.
    pub suggestions: Vec<Suggestion>,
}

fn is_topic_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'/'
}

/// Keeps what contains `typed`, in any case, those that start with it first. A topic
/// starts with what was typed whether or not its `/` was typed.
fn ranked(mut items: Vec<Suggestion>, typed: &str) -> Vec<Suggestion> {
    let typed = typed.to_lowercase();
    let bare = typed.trim_start_matches('/');
    items.retain(|item| item.text.to_lowercase().contains(&typed));
    items.sort_by_key(|item| {
        let text = item.text.to_lowercase();
        !(text.starts_with(&typed) || text.trim_start_matches('/').starts_with(bare))
    });
    items.truncate(MOST_SUGGESTIONS);
    items
}

/// Checks `text` as a path to plot against `topics`, and says what can come next.
pub fn check(text: &str, topics: &[TopicRef<'_>]) -> PathCheck {
    let start = text.len() - text.trim_start().len();
    let topic_end = start
        + text[start..]
            .bytes()
            .take_while(|&b| is_topic_byte(b))
            .count();
    let typed_topic = &text[start..topic_end];
    let found = topics.iter().find(|topic| topic.name == typed_topic);

    let (replace, suggestions) = if topic_end == text.len() {
        let items = topics
            .iter()
            .map(|topic| Suggestion {
                text: topic.name.to_string(),
                detail: topic.schema.to_string(),
            })
            .collect();
        ((start, text.len()), ranked(items, typed_topic))
    } else if let Some(Ok(decoder)) = found.map(|topic| topic.decoder) {
        let completions = disrupt_paths::complete(text, decoder.definitions());
        let items = completions
            .items
            .into_iter()
            .take(MOST_SUGGESTIONS)
            .map(|item| Suggestion {
                text: item.text,
                detail: item.detail,
            })
            .collect();
        ((completions.replace.start, completions.replace.end), items)
    } else {
        ((text.len(), text.len()), Vec::new())
    };

    let problem_at = |message: String, start: usize, end: usize| PathProblem {
        message,
        start: start.min(text.len()),
        end: end.min(text.len()).max(start.min(text.len())),
    };
    let mut type_name = None;
    let problem = match Path::parse(text) {
        Err(error) => Some(problem_at(error.message, error.at, error.at + 1)),
        Ok(path) => match topics.iter().find(|topic| topic.name == path.topic()) {
            None => Some(problem_at(
                format!("This bridge offers no topic `{}`", path.topic()),
                start,
                topic_end,
            )),
            Some(topic) => match topic.decoder {
                Err(why) => Some(problem_at(
                    format!("`{}` cannot be read: {why}", topic.name),
                    start,
                    topic_end,
                )),
                Ok(decoder) => match path.check(decoder.definitions()) {
                    Err(error) => Some(problem_at(error.message, error.span.start, error.span.end)),
                    Ok(checked) => {
                        type_name = Some(checked.type_name());
                        plot_problem(&checked).map(|message| problem_at(message, start, text.len()))
                    }
                },
            },
        },
    };
    PathCheck {
        problem,
        type_name,
        replace,
        suggestions,
    }
}

/// Why a path that fits its definition still cannot be plotted, if it cannot.
fn plot_problem(checked: &Checked) -> Option<String> {
    if !checked.is_numeric() {
        return Some(format!(
            "This reaches a `{}`; a plot needs a number",
            checked.type_name()
        ));
    }
    if checked.path().is_multi() {
        return Some(
            "This gives several numbers from each message; pick one with an index, as `[0]`"
                .to_string(),
        );
    }
    None
}

/// How one number is read from each message of a topic.
#[derive(Debug, Clone)]
pub(crate) enum Read {
    /// Straight from the bytes, decoding nothing else.
    Bytes(Reader),
    /// From the decoded message, for encodings with no compiled reader.
    Decoded(Decoder, Checked),
}

/// A path to plot, ready to read.
#[derive(Debug, Clone)]
pub(crate) struct Plan {
    /// The topic it reads.
    pub topic: String,
    /// How it reads it.
    pub read: Read,
    /// The series function it ends with, if it ends with one.
    pub series: Option<Series>,
}

/// Makes `text` into a way to read one number from each message of its topic, or says
/// why it cannot be plotted.
pub(crate) fn plan(text: &str, topics: &[TopicRef<'_>]) -> Result<Plan, String> {
    let path = Path::parse(text).map_err(|error| error.message)?;
    let topic = topics
        .iter()
        .find(|topic| topic.name == path.topic())
        .ok_or_else(|| format!("This bridge offers no topic `{}`", path.topic()))?;
    let decoder = topic
        .decoder
        .map_err(|why| format!("`{}` cannot be read: {why}", topic.name))?;
    let checked = path
        .check(decoder.definitions())
        .map_err(|error| error.message)?;
    if let Some(problem) = plot_problem(&checked) {
        return Err(problem);
    }
    let series = path.series(&Variables::new());
    let read = match Encoding::from_name(topic.encoding) {
        Some(encoding) => Read::Bytes(checked.compile(encoding)),
        None => Read::Decoded(decoder.clone(), checked),
    };
    Ok(Plan {
        topic: topic.name.to_string(),
        read,
        series,
    })
}

impl Read {
    /// The number the path gives from one message, `None` when it gives none (a filter
    /// that does not match, an index past the end).
    pub(crate) fn number(&self, data: &[u8]) -> Result<Option<f64>, String> {
        let variables = Variables::new();
        match self {
            Read::Bytes(reader) => reader
                .read_number(data, &variables)
                .map_err(|error| error.to_string()),
            Read::Decoded(decoder, checked) => {
                let message = decoder.decode(data).map_err(|error| error.to_string())?;
                Ok(checked
                    .evaluate(&message, &variables)
                    .first()
                    .and_then(disrupt_decode::Value::as_f64))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const POSE: &str = "\
std_msgs/Header header
geometry_msgs/Pose pose
================================================================================
MSG: std_msgs/Header
builtin_interfaces/Time stamp
string frame_id
================================================================================
MSG: geometry_msgs/Pose
geometry_msgs/Point position
geometry_msgs/Quaternion orientation
================================================================================
MSG: geometry_msgs/Point
float64 x
float64 y
float64 z
================================================================================
MSG: geometry_msgs/Quaternion
float64 x 0
float64 y 0
float64 z 0
float64 w 1
";

    fn pose_decoder(encoding: &str) -> Decoder {
        let schema_encoding = if encoding == "cdr" {
            "ros2msg"
        } else {
            "ros1msg"
        };
        Decoder::new(
            encoding,
            "geometry_msgs/msg/PoseStamped",
            schema_encoding,
            POSE.as_bytes(),
        )
        .expect("the definition reads")
    }

    /// The fixture's pose as CDR writes it: stamp 1 s 2 ns, frame `map`, position
    /// (1, 2, 3), identity orientation.
    pub(crate) fn pose_cdr(x: f64) -> Vec<u8> {
        let mut data = vec![0x00, 0x01, 0x00, 0x00];
        data.extend_from_slice(&1i32.to_le_bytes());
        data.extend_from_slice(&2u32.to_le_bytes());
        data.extend_from_slice(&4u32.to_le_bytes());
        data.extend_from_slice(b"map\0");
        for v in [x, 2.0, 3.0, 0.0, 0.0, 0.0, 1.0] {
            data.extend_from_slice(&v.to_le_bytes());
        }
        data
    }

    fn with_topics<T>(run: impl FnOnce(&[TopicRef<'_>]) -> T) -> T {
        let decoder = pose_decoder("cdr");
        let topics = [
            TopicRef {
                name: "/fixture/pose",
                schema: "geometry_msgs/msg/PoseStamped",
                encoding: "cdr",
                decoder: Ok(&decoder),
            },
            TopicRef {
                name: "/fixture/greeting",
                schema: "std_msgs/msg/String",
                encoding: "cdr",
                decoder: Err("no schema"),
            },
            TopicRef {
                name: "/odom",
                schema: "nav_msgs/msg/Odometry",
                encoding: "cdr",
                decoder: Err("no schema"),
            },
        ];
        run(&topics)
    }

    fn texts(check: &PathCheck) -> Vec<&str> {
        check.suggestions.iter().map(|s| s.text.as_str()).collect()
    }

    #[test]
    fn check_should_suggest_topics_while_the_topic_is_typed() {
        let check = with_topics(|topics| check("/fix", topics));

        assert_eq!(texts(&check), ["/fixture/pose", "/fixture/greeting"]);
        assert_eq!(check.replace, (0, 4));
        assert_eq!(check.suggestions[0].detail, "geometry_msgs/msg/PoseStamped");
    }

    #[test]
    fn check_should_suggest_every_topic_for_nothing_typed() {
        let check = with_topics(|topics| check("", topics));

        assert_eq!(check.suggestions.len(), 3);
    }

    #[test]
    fn check_should_suggest_topics_containing_what_was_typed_starts_first() {
        let check = with_topics(|topics| check("o", topics));

        assert_eq!(texts(&check)[0], "/odom");
    }

    #[test]
    fn check_should_suggest_fields_after_a_dot_from_the_definition() {
        let check = with_topics(|topics| check("/fixture/pose.pose.position.", topics));

        assert_eq!(texts(&check), ["x", "y", "z"]);
        assert_eq!(check.replace, (28, 28));
    }

    #[test]
    fn check_should_accept_a_numeric_field_and_say_its_type() {
        let check = with_topics(|topics| check("/fixture/pose.pose.position.x", topics));

        assert_eq!(check.problem, None);
        assert_eq!(check.type_name.as_deref(), Some("float64"));
    }

    #[test]
    fn check_should_say_a_topic_is_not_offered_where_it_is_typed() {
        let check = with_topics(|topics| check("/nope.x", topics));

        let problem = check.problem.expect("a problem");
        assert!(
            problem.message.contains("no topic `/nope`"),
            "{}",
            problem.message
        );
        assert_eq!((problem.start, problem.end), (0, 5));
    }

    #[test]
    fn check_should_say_why_a_topic_cannot_be_read() {
        let check = with_topics(|topics| check("/odom.pose", topics));

        let problem = check.problem.expect("a problem");
        assert_eq!(problem.message, "`/odom` cannot be read: no schema");
    }

    #[test]
    fn check_should_give_the_checkers_message_where_a_field_is_wrong() {
        let check = with_topics(|topics| check("/fixture/pose.pose.positon.x", topics));

        let problem = check.problem.expect("a problem");
        let at = &"/fixture/pose.pose.positon.x"[problem.start..problem.end];
        assert!(at.contains("positon") && !at.contains("pose."), "{at}");
    }

    #[test]
    fn check_should_refuse_to_plot_what_is_not_a_number() {
        let check = with_topics(|topics| check("/fixture/pose.header.frame_id", topics));

        let problem = check.problem.expect("a problem");
        assert!(
            problem.message.contains("a plot needs a number"),
            "{}",
            problem.message
        );
        assert_eq!(check.type_name.as_deref(), Some("string"));
    }

    #[test]
    fn check_should_refuse_a_path_that_gives_several_numbers() {
        let decoder =
            Decoder::new("ros1", "pkg/Many", "ros1msg", b"float64[] values\n").expect("reads");
        let topics = [TopicRef {
            name: "/many",
            schema: "pkg/Many",
            encoding: "ros1",
            decoder: Ok(&decoder),
        }];

        let check = check("/many.values[:]", &topics);

        let problem = check.problem.expect("a problem");
        assert!(
            problem.message.contains("several numbers"),
            "{}",
            problem.message
        );
    }

    #[test]
    fn check_should_say_where_the_text_cannot_be_parsed() {
        let check = with_topics(|topics| check("/fixture/pose..x", topics));

        assert!(check.problem.is_some());
    }

    #[test]
    fn plan_should_read_cdr_straight_from_the_bytes() {
        let plan =
            with_topics(|topics| plan("/fixture/pose.pose.position.x", topics)).expect("plans");

        assert!(matches!(plan.read, Read::Bytes(_)));
        assert_eq!(plan.read.number(&pose_cdr(4.5)), Ok(Some(4.5)));
        assert_eq!(plan.topic, "/fixture/pose");
    }

    #[test]
    fn plan_should_read_other_encodings_from_the_decoded_message() {
        let schema = br#"{"type":"object","properties":{"x":{"type":"number"}}}"#;
        let decoder = Decoder::new("json", "pkg/Pose", "jsonschema", schema).expect("reads");
        let topics = [TopicRef {
            name: "/pose",
            schema: "pkg/Pose",
            encoding: "json",
            decoder: Ok(&decoder),
        }];

        let plan = plan("/pose.x", &topics).expect("plans");

        assert!(matches!(plan.read, Read::Decoded(..)));
        assert_eq!(plan.read.number(br#"{"x": 2.5}"#), Ok(Some(2.5)));
    }

    #[test]
    fn plan_should_keep_a_series_function_to_apply_across_messages() {
        let plan = with_topics(|topics| plan("/fixture/pose.pose.position.x.@delta", topics))
            .expect("plans");

        let mut series = plan.series.expect("a series");
        assert_eq!(series.push(0, 1.0), None);
        assert_eq!(series.push(1, 4.0), Some(3.0));
    }

    #[test]
    fn plan_should_say_why_a_path_cannot_be_plotted() {
        let refused = with_topics(|topics| plan("/fixture/pose.header.frame_id", topics));

        assert!(refused.is_err_and(|why| why.contains("a plot needs a number")));
    }

    #[test]
    fn number_should_say_why_a_message_cannot_be_read() {
        let plan =
            with_topics(|topics| plan("/fixture/pose.pose.position.x", topics)).expect("plans");

        assert!(plan.read.number(&[0x00, 0x01, 0x00, 0x00, 1]).is_err());
    }
}
