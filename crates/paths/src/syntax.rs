//! The text of a message path, parsed.
//!
//! ```text
//! path     := topic element*
//! topic    := [A-Za-z0-9_/-]+ | "quoted"
//! element  := '.' name | '[' index ']' | '{' filter '}' | '.@' function
//! name     := [A-Za-z0-9_-]+ | "quoted"
//! index    := bound | bound? ':' bound?          bound := -?digits | $variable
//! filter   := name ('.' name)* op value         op := == != < <= > >=
//! value    := number | true | false | 'text' | "text" | ENUM_NAME | $variable
//! function := name | name '(' (number | $variable) ')'
//! ```
//!
//! Quoted topics and names take `\"` and `\\`, as Foxglove writes them; quoted text in a
//! filter takes no escapes, as Foxglove's documentation says, so `'…"…"…'` is how to
//! compare with text that holds double quotes. Spaces are allowed inside brackets and
//! nowhere else. After the first function only further functions and the fields of what
//! a function gave (`.@rpy.yaw`) may follow.

use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use disrupt_decode::{Definitions, Value};

use crate::Variables;
use crate::check::{self, CheckError, Checked};
use crate::eval;
use crate::function::{self, Function, Named, Operand, SeriesKind};
use crate::series::Series;

/// Where in a path's text something is: a range of byte offsets.
pub type Span = std::ops::Range<usize>;

/// Why a path's text could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct ParseError {
    /// The byte offset in the text where the problem is.
    pub at: usize,
    /// What is wrong, and what to write instead.
    pub message: String,
}

/// One end of a slice, or an index.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Bound {
    /// A number; negative counts from the end.
    Int(i64),
    /// A variable's value.
    Var(Arc<str>),
}

/// A filter's comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

/// A value written in a filter.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Literal {
    /// A whole number; wide enough for every 64-bit value, signed or not.
    Int(i128),
    Float(f64),
    Bool(bool),
    Text(Arc<str>),
}

/// What a filter compares with.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Rhs {
    Literal(Literal),
    /// A bare name: one of the constants of the message holding the field. Only a check
    /// against the definition can say which number it is; until then it matches nothing.
    Enum(Arc<str>),
    Var(Arc<str>),
}

/// `{field.sub op value}`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Filter {
    pub(crate) fields: Vec<(Arc<str>, Span)>,
    pub(crate) op: Op,
    pub(crate) rhs: Rhs,
    pub(crate) rhs_span: Span,
}

/// One step of what a path selects from a message.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Step {
    Field(Arc<str>),
    Index(Bound),
    /// From and to, both included, as Foxglove counts.
    Slice(Option<Bound>, Option<Bound>),
    Filter(Filter),
}

/// One step after the first function.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Then {
    Call(Function),
    /// A field of what a function gave, as `.yaw` after `.@rpy`.
    Field(Arc<str>),
}

/// Something with where it was written.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Spanned<T> {
    pub(crate) item: T,
    pub(crate) span: Span,
}

/// A message path, as `/imu.linear_acceleration.x.@abs`, parsed.
///
/// What it selects can be taken from a decoded message ([`Path::evaluate`]) or, once it
/// is checked against the message's definition ([`Path::check`]), read straight from a
/// message's bytes ([`Checked::compile`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Path {
    pub(crate) text: String,
    pub(crate) topic: String,
    pub(crate) steps: Vec<Spanned<Step>>,
    pub(crate) then: Vec<Spanned<Then>>,
}

impl Path {
    /// Parses a path.
    pub fn parse(text: &str) -> Result<Self, ParseError> {
        let mut parser = Parser { text, pos: 0 };
        parser.skip_spaces();
        let topic = parser.topic()?;
        let mut steps = Vec::new();
        let mut then: Vec<Spanned<Then>> = Vec::new();
        loop {
            let start = parser.pos;
            match parser.peek() {
                None => break,
                Some(b' ' | b'\t' | b'\r' | b'\n') => {
                    parser.skip_spaces();
                    if parser.peek().is_some() {
                        return parser.fail(start, "a path has no spaces outside brackets");
                    }
                }
                Some(b'.') => {
                    parser.pos += 1;
                    if parser.eat(b'@') {
                        let function = parser.function()?;
                        then.push(Spanned {
                            item: Then::Call(function),
                            span: start..parser.pos,
                        });
                    } else {
                        let name = parser.name()?;
                        let span = start..parser.pos;
                        if then.is_empty() {
                            steps.push(Spanned {
                                item: Step::Field(name),
                                span,
                            });
                        } else {
                            then.push(Spanned {
                                item: Then::Field(name),
                                span,
                            });
                        }
                    }
                }
                Some(open @ (b'[' | b'{')) => {
                    if !then.is_empty() {
                        return parser.fail(
                            start,
                            format!(
                                "`{}` cannot follow a function: indexes, slices and filters come before functions",
                                char::from(open)
                            ),
                        );
                    }
                    let item = if open == b'[' {
                        parser.brackets()?
                    } else {
                        Step::Filter(parser.filter()?)
                    };
                    steps.push(Spanned {
                        item,
                        span: start..parser.pos,
                    });
                }
                Some(b'@') => {
                    return parser.fail(start, "a function follows a dot, as `.@abs`");
                }
                Some(b'$') => return parser.fail(start, VARIABLES_WHERE),
                Some(_) => {
                    let found = text[start..].chars().next().unwrap_or(' ');
                    return parser.fail(
                        start,
                        format!(
                            "`{found}` cannot be here: a path goes on with `.field`, `[0]`, `{{field==value}}` or `.@function`"
                        ),
                    );
                }
            }
        }
        check_functions(&then)?;
        Ok(Self {
            text: text.to_string(),
            topic,
            steps,
            then,
        })
    }

    /// The text the path was parsed from.
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The topic the path reads.
    pub fn topic(&self) -> &str {
        &self.topic
    }

    /// Whether the path can select several values from one message, which it does when
    /// it has a slice (`[:]`, `[1:3]`). Without one it selects one value or none.
    pub fn is_multi(&self) -> bool {
        self.steps
            .iter()
            .any(|step| matches!(step.item, Step::Slice(..)))
    }

    /// The function over a series of samples the path ends with, if any (`@delta` and the
    /// rest). Such a path is read message by message up to that function, and the values
    /// then go through a [`Series`].
    pub fn series_kind(&self) -> Option<SeriesKind> {
        self.then.iter().find_map(|then| match then.item {
            Then::Call(Function::Series(kind)) => Some(kind),
            _ => None,
        })
    }

    /// A [`Series`] that applies the path's series function, and the functions after it,
    /// to samples given one at a time; `None` if the path has no series function. A
    /// variable in an operand is read now, so make a new one when variables change.
    pub fn series(&self, variables: &Variables) -> Option<Series> {
        let (at, kind) = self
            .then
            .iter()
            .enumerate()
            .find_map(|(at, then)| match then.item {
                Then::Call(Function::Series(kind)) => Some((at, kind)),
                _ => None,
            })?;
        Some(Series::with_functions(
            kind,
            self.then[at + 1..].iter().map(|then| &then.item),
            variables,
        ))
    }

    /// The names of the variables the path uses, each once, in the order written: what
    /// to watch so the path is read again when one changes.
    pub fn variables(&self) -> Vec<&str> {
        let mut used: Vec<&str> = Vec::new();
        for step in &self.steps {
            match &step.item {
                Step::Index(Bound::Var(name)) => used.push(name),
                Step::Slice(start, end) => {
                    for bound in [start, end].into_iter().flatten() {
                        if let Bound::Var(name) = bound {
                            used.push(name);
                        }
                    }
                }
                Step::Filter(Filter {
                    rhs: Rhs::Var(name),
                    ..
                }) => used.push(name),
                _ => {}
            }
        }
        for then in &self.then {
            if let Then::Call(Function::Arith(_, Operand::Var(name))) = &then.item {
                used.push(name);
            }
        }
        let mut names: Vec<&str> = Vec::new();
        for name in used {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    /// What the path selects from one decoded message, with every function applied up to
    /// a series function, which needs the messages before (see [`Path::series`]). Empty
    /// when it selects nothing: a filter that does not match, an index past the end, a
    /// field the message does not have. A bare enum name in a filter matches nothing here,
    /// since only the definition knows its number; check the path first to resolve it.
    pub fn evaluate(&self, message: &Value, variables: &Variables) -> Vec<Value> {
        eval::evaluate(self, message, variables)
    }

    /// Checks the path against the definition of its topic's messages: that its fields
    /// exist, that its filters compare like with like and that its functions get what
    /// they need. Resolves enum names in filters to their numbers.
    pub fn check(&self, definitions: &Definitions) -> Result<Checked, CheckError> {
        check::check(self, definitions)
    }
}

impl FromStr for Path {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
    }
}

impl fmt::Display for Path {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

const VARIABLES_WHERE: &str = "a variable can only be used in a slice, a filter or a function's number, as `[$start:$end]`, `{id==$id}` or `@mul($scale)`";

/// At most one series function, and after it only functions of one number.
fn check_functions(then: &[Spanned<Then>]) -> Result<(), ParseError> {
    let mut series: Option<SeriesKind> = None;
    for step in then {
        let fail = |message: String| {
            Err(ParseError {
                at: step.span.start,
                message,
            })
        };
        match (&step.item, series) {
            (Then::Call(Function::Series(kind)), Some(first)) => {
                return fail(format!(
                    "only one of @delta, @derivative, @integral and @timedelta can be used; this path has @{} already, so @{} cannot follow",
                    first.name(),
                    kind.name()
                ));
            }
            (Then::Call(Function::Series(kind)), None) => series = Some(*kind),
            (Then::Call(Function::Scalar(_) | Function::Arith(..)), _) | (_, None) => {}
            (Then::Call(other), Some(first)) => {
                return fail(format!(
                    "only functions of one number, such as @abs or @mul(2), can follow @{}; @{} cannot",
                    first.name(),
                    other.name()
                ));
            }
            (Then::Field(name), Some(first)) => {
                return fail(format!(
                    "@{} gives a number, which has no field `{name}`",
                    first.name()
                ));
            }
        }
    }
    Ok(())
}

fn is_name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Writes a field name as a path needs it: bare when it can be, quoted when not.
pub(crate) fn quote_if_needed(name: &str) -> String {
    if !name.is_empty() && name.bytes().all(is_name_byte) {
        name.to_string()
    } else {
        format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

/// A number as written: whole, or not.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Number {
    Int(i128),
    Float(f64),
}

impl Number {
    fn literal(self) -> Literal {
        match self {
            Number::Int(i) => Literal::Int(i),
            Number::Float(f) => Literal::Float(f),
        }
    }

    fn value(self) -> f64 {
        match self {
            Number::Int(i) => i as f64,
            Number::Float(f) => f,
        }
    }
}

struct Parser<'a> {
    text: &'a str,
    pos: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.pos).copied()
    }

    fn eat(&mut self, byte: u8) -> bool {
        if self.peek() == Some(byte) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn skip_spaces(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.pos += 1;
        }
    }

    fn fail<T>(&self, at: usize, message: impl Into<String>) -> Result<T, ParseError> {
        Err(ParseError {
            at,
            message: message.into(),
        })
    }

    fn run(&mut self, keep: impl Fn(u8) -> bool) -> &str {
        let start = self.pos;
        while self.peek().is_some_and(&keep) {
            self.pos += 1;
        }
        &self.text[start..self.pos]
    }

    fn topic(&mut self) -> Result<String, ParseError> {
        if self.peek() == Some(b'"') {
            return self.quoted("a topic");
        }
        let topic = self.run(|b| is_name_byte(b) || b == b'/').to_string();
        if topic.is_empty() {
            return self.fail(
                self.pos,
                "a path starts with a topic, as `/imu`; put one with other characters in quotes, as `\"/camera.front\"`",
            );
        }
        Ok(topic)
    }

    /// A topic or name in double quotes, which takes `\"` and `\\`.
    fn quoted(&mut self, what: &str) -> Result<String, ParseError> {
        let open = self.pos;
        self.pos += 1;
        let mut out = String::new();
        let mut from = self.pos;
        loop {
            match self.peek() {
                None => {
                    return self.fail(
                        open,
                        format!("the quote that starts {what} is never closed"),
                    );
                }
                Some(b'"') => {
                    out.push_str(&self.text[from..self.pos]);
                    self.pos += 1;
                    break;
                }
                Some(b'\\') => {
                    out.push_str(&self.text[from..self.pos]);
                    self.pos += 1;
                    let Some(escaped) = self.text[self.pos..].chars().next() else {
                        return self.fail(
                            open,
                            format!("the quote that starts {what} is never closed"),
                        );
                    };
                    out.push(escaped);
                    self.pos += escaped.len_utf8();
                    from = self.pos;
                }
                Some(_) => self.pos += 1,
            }
        }
        if out.is_empty() {
            return self.fail(open, format!("{what} in quotes cannot be empty"));
        }
        Ok(out)
    }

    fn name(&mut self) -> Result<Arc<str>, ParseError> {
        match self.peek() {
            Some(b'"') => Ok(Arc::from(self.quoted("a field name")?)),
            Some(b) if is_name_byte(b) => Ok(Arc::from(self.run(is_name_byte))),
            Some(b'$') => self.fail(self.pos, VARIABLES_WHERE),
            _ => self.fail(self.pos, "a field name goes here, as `.x`"),
        }
    }

    fn function(&mut self) -> Result<Function, ParseError> {
        let start = self.pos;
        let name = self.run(is_ident_byte).to_string();
        if name.is_empty() {
            return self.fail(start, "name a function after `@`, as `@abs`");
        }
        let Some(named) = function::named(&name) else {
            let hint = match crate::check::closest(&name, function::NAMES.iter().copied()) {
                Some(close) => format!("; did you mean @{close}?"),
                None => format!("; the functions are @{}", function::NAMES.join(", @")),
            };
            return self.fail(start, format!("there is no function @{name}{hint}"));
        };
        match named {
            Named::Arith(arith) => {
                if !self.eat(b'(') {
                    return self.fail(
                        self.pos,
                        format!("@{name} needs a number in brackets, as `@{name}(2)`"),
                    );
                }
                let open = self.pos - 1;
                self.skip_spaces();
                let operand = match self.peek() {
                    Some(b'$') => Operand::Var(self.variable()?),
                    Some(b'-' | b'.' | b'0'..=b'9') => Operand::Number(self.number()?.value()),
                    _ => {
                        return self.fail(
                            self.pos,
                            format!(
                                "@{name} needs a number or a variable, as `@{name}(2)` or `@{name}($scale)`"
                            ),
                        );
                    }
                };
                self.skip_spaces();
                self.close(b')', open)?;
                Ok(Function::Arith(arith, operand))
            }
            Named::Ready(function) => {
                if self.peek() == Some(b'(') {
                    return self.fail(self.pos, format!("@{name} takes nothing in brackets"));
                }
                Ok(function)
            }
        }
    }

    fn close(&mut self, byte: u8, open: usize) -> Result<(), ParseError> {
        if self.eat(byte) {
            return Ok(());
        }
        let opening = char::from(self.text.as_bytes()[open]);
        match self.peek() {
            None => self.fail(open, format!("`{opening}` is never closed")),
            Some(_) => {
                let found = self.text[self.pos..].chars().next().unwrap_or(' ');
                self.fail(
                    self.pos,
                    format!(
                        "expected `{}` to close `{opening}`, found `{found}`",
                        char::from(byte)
                    ),
                )
            }
        }
    }

    fn variable(&mut self) -> Result<Arc<str>, ParseError> {
        let at = self.pos;
        self.pos += 1;
        let name = self.run(is_ident_byte);
        if name.is_empty() {
            return self.fail(at, "name the variable after `$`, as `$start`");
        }
        Ok(Arc::from(name))
    }

    fn number(&mut self) -> Result<Number, ParseError> {
        let start = self.pos;
        let bytes = self.text.as_bytes();
        self.eat(b'-');
        let whole = self.run(|b| b.is_ascii_digit()).len();
        let mut float = false;
        let mut fraction = 0;
        if self.peek() == Some(b'.') && bytes.get(self.pos + 1).is_some_and(u8::is_ascii_digit) {
            self.pos += 1;
            float = true;
            fraction = self.run(|b| b.is_ascii_digit()).len();
        }
        if whole + fraction == 0 {
            return self.fail(start, "expected a number");
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            let mut at = self.pos + 1;
            if matches!(bytes.get(at), Some(b'+' | b'-')) {
                at += 1;
            }
            if bytes.get(at).is_some_and(u8::is_ascii_digit) {
                self.pos = at;
                self.run(|b| b.is_ascii_digit());
                float = true;
            }
        }
        let written = &self.text[start..self.pos];
        if !float && let Ok(int) = written.parse::<i128>() {
            return Ok(Number::Int(int));
        }
        // What got this far is a sign, digits with perhaps a fraction and perhaps an
        // exponent: all of which `f64` parses, a whole number too wide for i128 included.
        Ok(Number::Float(written.parse().unwrap_or(f64::NAN)))
    }

    fn bound(&mut self) -> Result<Option<Bound>, ParseError> {
        match self.peek() {
            Some(b'$') => Ok(Some(Bound::Var(self.variable()?))),
            Some(b'-' | b'0'..=b'9') => {
                let start = self.pos;
                self.eat(b'-');
                self.run(|b| b.is_ascii_digit());
                if self.peek() == Some(b'.') {
                    return self.fail(start, "an index is a whole number");
                }
                let written = &self.text[start..self.pos];
                match written.parse::<i64>() {
                    Ok(index) => Ok(Some(Bound::Int(index))),
                    Err(_) => self.fail(start, format!("`{written}` is not an index")),
                }
            }
            _ => Ok(None),
        }
    }

    fn brackets(&mut self) -> Result<Step, ParseError> {
        let open = self.pos;
        self.pos += 1;
        self.skip_spaces();
        let start = self.bound()?;
        self.skip_spaces();
        if self.eat(b':') {
            self.skip_spaces();
            let end = self.bound()?;
            self.skip_spaces();
            self.close(b']', open)?;
            return Ok(Step::Slice(start, end));
        }
        let Some(index) = start else {
            return self.fail(
                self.pos,
                "write an index, as `[0]` or `[-1]`, or a range, as `[1:3]` or `[:]`",
            );
        };
        self.close(b']', open)?;
        Ok(Step::Index(index))
    }

    fn filter(&mut self) -> Result<Filter, ParseError> {
        let open = self.pos;
        self.pos += 1;
        self.skip_spaces();
        let mut fields = Vec::new();
        if self.peek().is_some_and(|b| is_name_byte(b) || b == b'"') {
            loop {
                let start = self.pos;
                let name = self.name()?;
                fields.push((name, start..self.pos));
                if !self.eat(b'.') {
                    break;
                }
            }
        }
        if fields.is_empty() {
            return self.fail(self.pos, "a filter starts with a field, as `{id==1}`");
        }
        self.skip_spaces();
        let op = self.op()?;
        self.skip_spaces();
        let start = self.pos;
        let rhs = self.rhs()?;
        let rhs_span = start..self.pos;
        self.skip_spaces();
        self.close(b'}', open)?;
        Ok(Filter {
            fields,
            op,
            rhs,
            rhs_span,
        })
    }

    fn op(&mut self) -> Result<Op, ParseError> {
        let rest = &self.text[self.pos..];
        let (op, len) = if rest.starts_with("==") {
            (Op::Eq, 2)
        } else if rest.starts_with("!=") {
            (Op::Ne, 2)
        } else if rest.starts_with("<=") {
            (Op::Le, 2)
        } else if rest.starts_with(">=") {
            (Op::Ge, 2)
        } else if rest.starts_with('<') {
            (Op::Lt, 1)
        } else if rest.starts_with('>') {
            (Op::Gt, 1)
        } else if rest.starts_with('=') {
            return self.fail(self.pos, "compare with `==`, not `=`");
        } else {
            return self.fail(
                self.pos,
                "a comparison goes here: `==`, `!=`, `<`, `<=`, `>` or `>=`",
            );
        };
        self.pos += len;
        Ok(op)
    }

    fn rhs(&mut self) -> Result<Rhs, ParseError> {
        match self.peek() {
            Some(quote @ (b'"' | b'\'')) => {
                let open = self.pos;
                self.pos += 1;
                let start = self.pos;
                while self.peek().is_some_and(|b| b != quote) {
                    self.pos += 1;
                }
                if self.peek().is_none() {
                    return self.fail(open, "the quote that starts this text is never closed");
                }
                let text = Arc::from(&self.text[start..self.pos]);
                self.pos += 1;
                Ok(Rhs::Literal(Literal::Text(text)))
            }
            Some(b'$') => Ok(Rhs::Var(self.variable()?)),
            Some(b'-' | b'.' | b'0'..=b'9') => Ok(Rhs::Literal(self.number()?.literal())),
            Some(b) if b.is_ascii_alphabetic() || b == b'_' => {
                let word = self.run(is_ident_byte);
                Ok(match word {
                    "true" => Rhs::Literal(Literal::Bool(true)),
                    "false" => Rhs::Literal(Literal::Bool(false)),
                    name => Rhs::Enum(Arc::from(name)),
                })
            }
            None => self.fail(self.pos, "a value to compare with goes here"),
            Some(_) => self.fail(
                self.pos,
                "compare with a number, `true` or `false`, text in quotes, an enum name or a `$variable`",
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::function::{Arith, Order, Scalar};

    fn steps(text: &str) -> Vec<Step> {
        Path::parse(text)
            .unwrap()
            .steps
            .into_iter()
            .map(|s| s.item)
            .collect()
    }

    fn calls(text: &str) -> Vec<Then> {
        Path::parse(text)
            .unwrap()
            .then
            .into_iter()
            .map(|s| s.item)
            .collect()
    }

    fn error(text: &str) -> ParseError {
        Path::parse(text).unwrap_err()
    }

    fn field(name: &str) -> Step {
        Step::Field(Arc::from(name))
    }

    #[test]
    fn parse_should_read_a_topic_alone() {
        let path = Path::parse("/my_models").unwrap();
        assert_eq!(path.topic(), "/my_models");
        assert!(path.steps.is_empty() && path.then.is_empty());
    }

    #[test]
    fn parse_should_read_a_topic_with_several_levels_and_hyphens() {
        assert_eq!(
            Path::parse("/robot/front-camera/info.width")
                .unwrap()
                .topic(),
            "/robot/front-camera/info"
        );
    }

    #[test]
    fn parse_should_read_a_topic_with_no_leading_slash() {
        assert_eq!(Path::parse("camera.x").unwrap().topic(), "camera");
    }

    #[test]
    fn parse_should_read_a_quoted_topic_with_dots_and_escapes() {
        let path = Path::parse(r#""/a.b \"c\" \\d".x"#).unwrap();
        assert_eq!(path.topic(), r#"/a.b "c" \d"#);
        assert_eq!(steps(r#""/a.b".x"#), [field("x")]);
    }

    #[test]
    fn parse_should_read_nested_fields() {
        assert_eq!(
            steps("/pose.pose.position.x"),
            [field("pose"), field("position"), field("x")]
        );
    }

    #[test]
    fn parse_should_read_a_quoted_field_name() {
        assert_eq!(steps(r#"/t."a field".b"#), [field("a field"), field("b")]);
    }

    #[test]
    fn parse_should_read_indexes_negative_ones_and_variables() {
        assert_eq!(
            steps("/t.a[1].b[-1][$i]"),
            [
                field("a"),
                Step::Index(Bound::Int(1)),
                field("b"),
                Step::Index(Bound::Int(-1)),
                Step::Index(Bound::Var(Arc::from("i"))),
            ]
        );
    }

    #[test]
    fn parse_should_read_every_form_of_slice() {
        let var = |n: &str| Some(Bound::Var(Arc::from(n)));
        assert_eq!(
            steps("/t.a[1:2][-2:-1][:][2:][:3][$s:$e][ 1 : 2 ]"),
            [
                field("a"),
                Step::Slice(Some(Bound::Int(1)), Some(Bound::Int(2))),
                Step::Slice(Some(Bound::Int(-2)), Some(Bound::Int(-1))),
                Step::Slice(None, None),
                Step::Slice(Some(Bound::Int(2)), None),
                Step::Slice(None, Some(Bound::Int(3))),
                Step::Slice(var("s"), var("e")),
                Step::Slice(Some(Bound::Int(1)), Some(Bound::Int(2))),
            ]
        );
    }

    fn only_filter(text: &str) -> Filter {
        match steps(text).pop() {
            Some(Step::Filter(filter)) => filter,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn parse_should_read_each_comparison() {
        let ops: Vec<Op> = ["==", "!=", "<", "<=", ">", ">="]
            .iter()
            .map(|op| only_filter(&format!("/t{{a{op}1}}")).op)
            .collect();
        assert_eq!(ops, [Op::Eq, Op::Ne, Op::Lt, Op::Le, Op::Gt, Op::Ge]);
    }

    #[test]
    fn parse_should_read_each_kind_of_filter_value() {
        let rhs = |text: &str| only_filter(&format!("/t{{a=={text}}}")).rhs;
        assert_eq!(rhs("12"), Rhs::Literal(Literal::Int(12)));
        assert_eq!(rhs("-3"), Rhs::Literal(Literal::Int(-3)));
        assert_eq!(rhs("2.5"), Rhs::Literal(Literal::Float(2.5)));
        assert_eq!(rhs("1e-9"), Rhs::Literal(Literal::Float(1e-9)));
        assert_eq!(rhs("-.5"), Rhs::Literal(Literal::Float(-0.5)));
        assert_eq!(
            rhs("18446744073709551615"),
            Rhs::Literal(Literal::Int(u64::MAX.into()))
        );
        assert_eq!(rhs("true"), Rhs::Literal(Literal::Bool(true)));
        assert_eq!(rhs("false"), Rhs::Literal(Literal::Bool(false)));
        assert_eq!(rhs("\"OK\""), Rhs::Literal(Literal::Text(Arc::from("OK"))));
        assert_eq!(
            rhs(r#"'Tommy "Two Gun" Simon'"#),
            Rhs::Literal(Literal::Text(Arc::from(r#"Tommy "Two Gun" Simon"#)))
        );
        assert_eq!(rhs("MOVING"), Rhs::Enum(Arc::from("MOVING")));
        assert_eq!(rhs("$my_id"), Rhs::Var(Arc::from("my_id")));
    }

    #[test]
    fn parse_should_read_exponents_with_and_without_a_sign() {
        let rhs = |text: &str| only_filter(&format!("/t{{a=={text}}}")).rhs;
        assert_eq!(rhs("2e3"), Rhs::Literal(Literal::Float(2000.0)));
        assert_eq!(rhs("2E+3"), Rhs::Literal(Literal::Float(2000.0)));
        assert_eq!(
            rhs("1234567890123456789012345678901234567890"),
            Rhs::Literal(Literal::Float(1.234_567_890_123_456_8e39))
        );
    }

    #[test]
    fn parse_should_not_take_an_e_without_digits_as_an_exponent() {
        let e = error("/t{a==1e}");
        assert_eq!(e.at, 7);
        assert!(e.message.contains("found `e`"), "{e}");
    }

    #[test]
    fn parse_should_read_a_filter_on_a_nested_field_with_spaces() {
        let filter = only_filter("/my_books{ stats.pages > 200 }");
        let names: Vec<&str> = filter.fields.iter().map(|(n, _)| &**n).collect();
        assert_eq!(names, ["stats", "pages"]);
        assert_eq!(filter.rhs, Rhs::Literal(Literal::Int(200)));
    }

    #[test]
    fn parse_should_read_several_filters_after_a_slice() {
        let all = steps("/b.readers[:]{id==1}{isCurrentlyReading==true}.name");
        assert_eq!(all.len(), 5);
        assert!(matches!(all[2], Step::Filter(_)) && matches!(all[3], Step::Filter(_)));
    }

    #[test]
    fn parse_should_read_every_function_by_its_name() {
        for name in function::NAMES {
            let text = match function::named(name) {
                Some(Named::Arith(_)) => format!("/t.x.@{name}(2)"),
                _ => format!("/t.x.@{name}"),
            };
            let then = calls(&text);
            assert!(
                matches!(&then[..], [Then::Call(f)] if f.name() == name),
                "{text}: {then:?}"
            );
        }
    }

    #[test]
    fn parse_should_read_operands_as_numbers_and_variables() {
        assert_eq!(
            calls("/t.x.@mul(1e-9).@add( -2 ).@div($k)"),
            [
                Then::Call(Function::Arith(Arith::Mul, Operand::Number(1e-9))),
                Then::Call(Function::Arith(Arith::Add, Operand::Number(-2.0))),
                Then::Call(Function::Arith(Arith::Div, Operand::Var(Arc::from("k")))),
            ]
        );
    }

    #[test]
    fn parse_should_read_fields_and_functions_after_a_function() {
        assert_eq!(
            calls("/odom.orientation.@rpy.yaw.@degrees"),
            [
                Then::Call(Function::Euler(Order::Rpy)),
                Then::Field(Arc::from("yaw")),
                Then::Call(Function::Scalar(Scalar::Degrees)),
            ]
        );
    }

    #[test]
    fn parse_should_take_a_function_straight_after_a_topic_or_filter() {
        let path = Path::parse("/imu{sensor_id==3}.@timedelta").unwrap();
        assert_eq!(path.series_kind(), Some(SeriesKind::TimeDelta));
    }

    #[test]
    fn parse_should_allow_scalar_functions_after_a_series_function() {
        assert!(Path::parse("/foo.value.@derivative.@abs").is_ok());
        assert!(Path::parse("/foo.value.@delta.@negative").is_ok());
        assert!(Path::parse("/foo.value.@integral.@mul(2)").is_ok());
    }

    #[test]
    fn parse_should_refuse_two_series_functions() {
        let e = error("/foo.value.@derivative.@derivative");
        assert_eq!(e.at, "/foo.value.@derivative".len());
        assert!(e.message.contains("only one of"), "{e}");
    }

    #[test]
    fn parse_should_refuse_a_non_scalar_function_after_a_series_function() {
        let e = error("/foo.value.@derivative.@norm");
        assert!(e.message.contains("@norm cannot"), "{e}");
    }

    #[test]
    fn parse_should_refuse_a_field_after_a_series_function() {
        let e = error("/foo.value.@delta.x");
        assert!(e.message.contains("no field `x`"), "{e}");
    }

    #[test]
    fn parse_should_say_where_a_topic_is_missing() {
        let e = error("  .x");
        assert_eq!(e.at, 2);
        assert!(e.message.contains("starts with a topic"), "{e}");
    }

    #[test]
    fn parse_should_refuse_an_empty_text() {
        assert_eq!(error("").at, 0);
    }

    #[test]
    fn parse_should_refuse_an_unclosed_quote() {
        assert!(error("\"/a.b").message.contains("never closed"));
        assert!(error("/t.\"a").message.contains("never closed"));
        assert!(error("/t{a=='x}").message.contains("never closed"));
        assert!(error("\"/a\\").message.contains("never closed"));
    }

    #[test]
    fn parse_should_refuse_empty_quotes() {
        assert!(error("/t.\"\"").message.contains("cannot be empty"));
    }

    #[test]
    fn parse_should_refuse_a_variable_as_a_field() {
        let e = error("/t.$x");
        assert_eq!(e.at, 3);
        assert!(e.message.contains("only be used in a slice"), "{e}");
        assert!(error("/t$x").message.contains("only be used in a slice"));
    }

    #[test]
    fn parse_should_refuse_a_variable_with_no_name() {
        assert!(error("/t.a[$]").message.contains("name the variable"));
    }

    #[test]
    fn parse_should_refuse_an_unknown_function_and_suggest_one() {
        let e = error("/t.x.@abss");
        assert_eq!(e.at, 6);
        assert!(e.message.contains("did you mean @abs?"), "{e}");
    }

    #[test]
    fn parse_should_list_the_functions_when_nothing_is_close() {
        assert!(
            error("/t.x.@zzzzzzzzz")
                .message
                .contains("the functions are")
        );
    }

    #[test]
    fn parse_should_refuse_a_function_with_no_name() {
        assert!(error("/t.x.@").message.contains("name a function"));
    }

    #[test]
    fn parse_should_refuse_an_operand_function_without_its_number() {
        assert!(
            error("/t.x.@mul")
                .message
                .contains("needs a number in brackets")
        );
        assert!(
            error("/t.x.@mul()")
                .message
                .contains("needs a number or a variable")
        );
    }

    #[test]
    fn parse_should_refuse_brackets_on_a_function_that_takes_nothing() {
        assert!(error("/t.x.@abs(2)").message.contains("takes nothing"));
    }

    #[test]
    fn parse_should_refuse_an_index_after_a_function() {
        assert!(
            error("/t.x.@rpy[0]")
                .message
                .contains("cannot follow a function")
        );
        assert!(
            error("/t.x.@rpy{a==1}")
                .message
                .contains("cannot follow a function")
        );
    }

    #[test]
    fn parse_should_refuse_a_function_without_its_dot() {
        assert!(error("/t.x@abs").message.contains("follows a dot"));
    }

    #[test]
    fn parse_should_refuse_a_stray_character() {
        let e = error("/t.x!");
        assert_eq!(e.at, 4);
        assert!(e.message.contains("`!` cannot be here"), "{e}");
    }

    #[test]
    fn parse_should_refuse_a_space_inside_a_path_but_not_around_it() {
        assert!(Path::parse("  /t.x  ").is_ok());
        assert!(error("/t .x").message.contains("no spaces"));
    }

    #[test]
    fn parse_should_refuse_a_dot_with_no_field() {
        assert!(error("/t.").message.contains("field name goes here"));
    }

    #[test]
    fn parse_should_refuse_empty_and_unclosed_brackets() {
        assert!(error("/t.a[]").message.contains("write an index"));
        assert!(error("/t.a[1").message.contains("never closed"));
        assert!(error("/t.a[1:2").message.contains("never closed"));
        assert!(error("/t.a[1x]").message.contains("expected `]`"));
    }

    #[test]
    fn parse_should_refuse_an_index_that_is_not_whole() {
        assert!(error("/t.a[1.5]").message.contains("whole number"));
        assert!(
            error("/t.a[99999999999999999999]")
                .message
                .contains("not an index")
        );
    }

    #[test]
    fn parse_should_refuse_a_filter_without_a_field() {
        assert!(error("/t{==1}").message.contains("starts with a field"));
    }

    #[test]
    fn parse_should_refuse_a_single_equals() {
        assert!(error("/t{a=1}").message.contains("`==`, not `=`"));
        assert!(error("/t{a~1}").message.contains("comparison goes here"));
    }

    #[test]
    fn parse_should_refuse_a_filter_with_no_value() {
        assert!(error("/t{a==").message.contains("value to compare"));
        assert!(error("/t{a==#}").message.contains("compare with a number"));
        assert!(error("/t{a==-}").message.contains("expected a number"));
    }

    #[test]
    fn parse_should_refuse_an_unclosed_filter() {
        assert!(error("/t{a==1").message.contains("never closed"));
    }

    #[test]
    fn is_multi_should_be_true_only_with_a_slice() {
        assert!(!Path::parse("/t.a[0].b").unwrap().is_multi());
        assert!(Path::parse("/t.a[:].b").unwrap().is_multi());
    }

    #[test]
    fn variables_should_list_each_name_once_in_order() {
        let path = Path::parse("/t.a[$s:$e]{id==$id}.b[$s].c[1:$e].@abs.@mul($k).@add(1)").unwrap();
        assert_eq!(path.variables(), ["s", "e", "id", "k"]);
    }

    #[test]
    fn variables_should_include_one_used_only_as_an_index() {
        assert_eq!(Path::parse("/t.a[$i].b").unwrap().variables(), ["i"]);
    }

    #[test]
    fn parse_should_refuse_a_stray_character_where_a_field_name_goes() {
        let e = error("/t.!x");
        assert_eq!(e.at, 3);
        assert!(e.message.contains("field name goes here"), "{e}");
    }

    #[test]
    fn parse_should_say_where_an_operand_bracket_opens_when_it_never_closes() {
        let e = error("/t.x.@mul(2");
        assert_eq!(e.at, 9);
        assert_eq!(e.message, "`(` is never closed");
    }

    #[test]
    fn parse_should_take_a_dot_into_a_number_only_before_a_digit() {
        assert!(error("/t.x.@mul(2.)").message.contains("expected `)`"));
        assert!(error("/t{a==1 2}").message.contains("found `2`"));
    }

    #[test]
    fn series_kind_should_be_none_without_a_series_function() {
        assert_eq!(
            Path::parse("/t.x.@abs.@mul(2)").unwrap().series_kind(),
            None
        );
    }

    #[test]
    fn as_str_should_give_the_text_as_written() {
        assert_eq!(Path::parse(" /t.x ").unwrap().as_str(), " /t.x ");
    }

    #[test]
    fn quote_if_needed_should_quote_only_what_needs_it() {
        assert_eq!(quote_if_needed("x_1-a"), "x_1-a");
        assert_eq!(quote_if_needed("a b\"c\\"), r#""a b\"c\\""#);
    }

    #[test]
    fn display_should_give_the_text_back() {
        let text = "/t.a[:]{b==1}.@abs";
        assert_eq!(text.parse::<Path>().unwrap().to_string(), text);
    }
}
