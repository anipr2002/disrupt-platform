//! What can come next at the end of a path being typed, from the real definition: the
//! fields after a `.`, the fields a filter can look at after a `{`, and the functions
//! after a `.@` that take what the path has reached.
//!
//! As in Foxglove, a suggestion matches when it contains what has been typed of the word,
//! in any case; those that start with it come first. Topics are the caller's to suggest,
//! since only it knows which topics there are.

use disrupt_decode::Definitions;

use crate::Path;
use crate::function::{self, Named};
use crate::syntax::Span;

/// One suggestion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    /// What to write in place of the word being typed.
    pub text: String,
    /// What it is: a field's type, or what a function does.
    pub detail: String,
}

/// The suggestions for the end of a path being typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completions {
    /// The part of the text a suggestion replaces: what has been typed of the word.
    pub replace: Span,
    /// The suggestions, best first.
    pub items: Vec<Completion>,
}

fn is_name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

/// Where the filter the text ends inside opens, if it ends inside one.
fn open_filter(text: &str) -> Option<usize> {
    let mut open = None;
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    for (i, b) in text.bytes().enumerate() {
        match quote {
            Some(q) => {
                if escaped {
                    escaped = false;
                } else if b == b'\\' && q == b'"' && open.is_none() {
                    escaped = true;
                } else if b == q {
                    quote = None;
                }
            }
            None => match b {
                b'"' | b'\'' => quote = Some(b),
                b'{' => open = Some(i),
                b'}' => open = None,
                _ => {}
            },
        }
    }
    open
}

fn checked(text: &str, definitions: &Definitions) -> Option<crate::Checked> {
    Path::parse(text).ok()?.check(definitions).ok()
}

/// Keeps what contains `word`, those that start with it first.
fn rank(mut items: Vec<Completion>, word: &str) -> Vec<Completion> {
    let word = word.to_lowercase();
    items.retain(|item| item.text.to_lowercase().contains(&word));
    items.sort_by_key(|item| !item.text.to_lowercase().starts_with(&word));
    items
}

/// The suggestions for the end of `text`, checked against the definition of its topic's
/// messages.
pub fn complete(text: &str, definitions: &Definitions) -> Completions {
    let bytes = text.as_bytes();
    let mut start = text.len();
    while start > 0 && is_name_byte(bytes[start - 1]) {
        start -= 1;
    }
    let word = &text[start..];
    let before = &text[..start];
    let items = if let Some(prefix) = before.strip_suffix(".@") {
        let functions = function::NAMES
            .iter()
            .filter(|name| {
                let call = match function::named(name) {
                    Some(Named::Arith(_)) => format!("{prefix}.@{name}(1)"),
                    _ => format!("{prefix}.@{name}"),
                };
                checked(&call, definitions).is_some()
            })
            .map(|name| Completion {
                text: (*name).to_string(),
                detail: function::describe(name).to_string(),
            })
            .collect();
        rank(functions, word)
    } else {
        let base = if let Some(prefix) = before.strip_suffix('.') {
            match open_filter(prefix) {
                Some(brace) => format!("{}.{}", &prefix[..brace], prefix[brace + 1..].trim_start()),
                None => prefix.to_string(),
            }
        } else if let Some(prefix) = before.trim_end().strip_suffix('{') {
            prefix.to_string()
        } else {
            String::new()
        };
        let fields = checked(&base, definitions)
            .map(|path| {
                path.fields()
                    .into_iter()
                    .map(|field| Completion {
                        text: field.name,
                        detail: field.type_name,
                    })
                    .collect()
            })
            .unwrap_or_default();
        rank(fields, word)
    };
    Completions {
        replace: start..text.len(),
        items,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFINITION: &str = "\
Stats stats
Reader[] readers
geometry_msgs/Quaternion orientation
string \"odd\"
================================================================================
MSG: pkg/Stats
uint32 pages
string author
================================================================================
MSG: pkg/Reader
int64 id
string name
bool isCurrentlyReading
================================================================================
MSG: geometry_msgs/Quaternion
float64 x
float64 y
float64 z
float64 w
";

    fn texts(text: &str) -> Vec<String> {
        let definitions = Definitions::parse("pkg/Books", DEFINITION, true).unwrap();
        complete(text, &definitions)
            .items
            .into_iter()
            .map(|c| c.text)
            .collect()
    }

    #[test]
    fn complete_should_list_a_messages_fields_after_a_dot() {
        assert_eq!(texts("/b.stats."), ["pages", "author"]);
    }

    #[test]
    fn complete_should_keep_fields_containing_what_was_typed_starts_first() {
        assert_eq!(texts("/b.r"), ["readers", "orientation"]);
        assert_eq!(texts("/b.STA"), ["stats"]);
    }

    #[test]
    fn complete_should_say_what_part_of_the_text_it_replaces_and_each_type() {
        let definitions = Definitions::parse("pkg/Books", DEFINITION, true).unwrap();
        let completions = complete("/b.stats.pa", &definitions);
        assert_eq!(completions.replace, 9..11);
        assert_eq!(
            completions.items,
            [Completion {
                text: "pages".into(),
                detail: "uint32".into()
            }]
        );
    }

    #[test]
    fn complete_should_quote_a_field_name_that_needs_it() {
        assert!(texts("/b.").contains(&"\"\\\"odd\\\"\"".to_string()));
    }

    #[test]
    fn complete_should_list_a_filters_fields_after_a_brace() {
        assert_eq!(
            texts("/b.readers[:]{"),
            ["id", "name", "isCurrentlyReading"]
        );
        assert_eq!(texts("/b.readers[:]{is"), ["isCurrentlyReading"]);
    }

    #[test]
    fn complete_should_follow_a_filter_into_a_nested_field() {
        assert_eq!(texts("/b{ stats.a"), ["author", "pages"]);
    }

    #[test]
    fn complete_should_go_on_after_a_closed_filter() {
        assert_eq!(texts("/b{stats.pages>2}.stats.p"), ["pages"]);
        assert_eq!(texts("/b{stats.author=='{'}.stats.p"), ["pages"]);
    }

    #[test]
    fn complete_should_offer_only_functions_that_take_what_the_path_reached() {
        let functions = texts("/b.orientation.@");
        assert!(functions.contains(&"rpy".to_string()));
        assert!(functions.contains(&"norm".to_string()));
        assert!(!functions.contains(&"abs".to_string()));
        assert_eq!(texts("/b.stats.pages.@ab"), ["abs"]);
        assert!(texts("/b.stats.pages.@").contains(&"mul".to_string()));
    }

    #[test]
    fn complete_should_offer_the_fields_a_function_gives() {
        assert_eq!(texts("/b.orientation.@ypr."), ["yaw", "pitch", "roll"]);
    }

    #[test]
    fn complete_should_offer_nothing_for_a_topic_or_a_path_that_does_not_check() {
        assert!(texts("/b").is_empty());
        assert!(texts("/b.nope.").is_empty());
        assert!(texts("/b.stats.pages.").is_empty());
    }

    #[test]
    fn complete_should_take_underscores_and_hyphens_as_part_of_the_word() {
        let definitions =
            Definitions::parse("pkg/T", "uint8 page_count\nuint8 x-y\n", true).unwrap();
        let underscore = complete("/t.page_c", &definitions);
        assert_eq!(underscore.replace, 3..9);
        assert_eq!(underscore.items[0].text, "page_count");
        assert_eq!(complete("/t.x-", &definitions).items[0].text, "x-y");
    }

    #[test]
    fn complete_should_offer_nothing_for_text_that_is_all_one_word() {
        let definitions = Definitions::parse("pkg/T", "uint8 a\n", true).unwrap();
        let completions = complete("abc", &definitions);
        assert_eq!(completions.replace, 0..3);
        assert!(completions.items.is_empty());
    }

    #[test]
    fn open_filter_should_ignore_braces_in_quotes() {
        assert_eq!(open_filter("/b{a=='}'"), Some(2));
        assert_eq!(open_filter("\"/x{\".y"), None);
        assert_eq!(open_filter("\"/x\\\"{\".y{"), Some(9));
    }
}
