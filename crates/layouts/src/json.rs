//! JSON kept exactly as it was written.
//!
//! A layout must come back byte for byte when nothing in it changed, and with only what
//! changed rewritten when something did. Reading into `serde_json` cannot promise that:
//! its maps sort or merge keys and its numbers are reprinted. Its `preserve_order` and
//! `arbitrary_precision` features would, but features are shared by the whole workspace
//! and would change every other crate's JSON. So this module reads JSON itself:
//!
//! - objects keep their keys in the order written, and a key written twice is kept twice
//!   (as JavaScript does, [`Object::get`] answers with the last);
//! - numbers keep the text they were written with ([`Number`]);
//! - a [`Document`] keeps the text it was read from, and [`Document::write`] copies the
//!   text of every value that did not change, so escapes, spacing and line endings
//!   survive. What did change is laid out as the rest of the file is: the indent and the
//!   space after a colon are taken from the file.
//!
//! What this module writes for a new value is what JavaScript's `JSON.stringify` writes,
//! which is how Foxglove writes a layout: numbers as JavaScript prints them, strings
//! escaped as JavaScript escapes them.

use std::collections::HashMap;
use std::ops::Range;

/// How deep arrays and objects may nest. Real layouts nest a few dozen deep; the limit
/// keeps a hostile file from exhausting the stack.
pub const DEEPEST: usize = 512;

/// A JSON value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// A number, as written.
    Number(Number),
    /// A string, with its escapes decoded.
    String(String),
    /// An array.
    Array(Vec<Value>),
    /// An object.
    Object(Object),
}

impl Value {
    /// The object, if this is one.
    pub fn as_object(&self) -> Option<&Object> {
        match self {
            Self::Object(object) => Some(object),
            _ => None,
        }
    }

    /// The object, if this is one, to change.
    pub fn as_object_mut(&mut self) -> Option<&mut Object> {
        match self {
            Self::Object(object) => Some(object),
            _ => None,
        }
    }

    /// The array, if this is one.
    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Self::Array(items) => Some(items),
            _ => None,
        }
    }

    /// The string, if this is one.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(text) => Some(text),
            _ => None,
        }
    }

    /// The number, if this is one.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(number) => Some(number.as_f64()),
            _ => None,
        }
    }

    /// The boolean, if this is one.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    /// Whether this says nothing: `null`, `""`, `[]` or `{}`. A setting with such a value
    /// changes nothing a panel shows.
    pub fn is_blank(&self) -> bool {
        match self {
            Self::Null => true,
            Self::String(text) => text.is_empty(),
            Self::Array(items) => items.is_empty(),
            Self::Object(object) => object.is_empty(),
            Self::Bool(_) | Self::Number(_) => false,
        }
    }

    /// A string value.
    pub fn string(text: impl Into<String>) -> Self {
        Self::String(text.into())
    }
}

/// A number, kept as the text it was written with, so that `1.0`, `1e2` and
/// `0.30000000000000004` come back as they were.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Number(String);

impl Number {
    /// `text` if it is a JSON number.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parser = Parser::new(text);
        parser.number().ok()?;
        (parser.at == text.len()).then(|| Self(text.to_owned()))
    }

    /// `value` written as JavaScript writes it; none for infinities and NaN, which JSON
    /// cannot hold.
    pub fn from_f64(value: f64) -> Option<Self> {
        javascript_number(value).map(Self)
    }

    /// A count.
    pub fn from_usize(value: usize) -> Self {
        Self(value.to_string())
    }

    /// Its value. Text too large for a double reads as an infinity, as in JavaScript.
    pub fn as_f64(&self) -> f64 {
        self.0.parse().unwrap_or(f64::NAN)
    }

    /// The text it was written with.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// An object: its entries in the order written, a key written twice kept twice.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Object {
    entries: Vec<(String, Value)>,
}

impl Object {
    /// An object with nothing in it.
    pub fn new() -> Self {
        Self::default()
    }

    /// The value of `key`; the last one written when it was written more than once, as
    /// JavaScript reads it.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.entries
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }

    /// The value of `key`, to change.
    pub fn get_mut(&mut self, key: &str) -> Option<&mut Value> {
        self.entries
            .iter_mut()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }

    /// Whether it has `key`.
    pub fn contains_key(&self, key: &str) -> bool {
        self.entries.iter().any(|(k, _)| k == key)
    }

    /// Sets `key` to `value`: in place of the value it had, where it was, or after the
    /// rest when it had none.
    pub fn insert(&mut self, key: impl Into<String>, value: Value) {
        let key = key.into();
        match self.get_mut(&key) {
            Some(old) => *old = value,
            None => self.entries.push((key, value)),
        }
    }

    /// Takes `key` out, every time it was written; gives the value JavaScript would have
    /// read.
    pub fn remove(&mut self, key: &str) -> Option<Value> {
        let mut last = None;
        self.entries.retain_mut(|(k, v)| {
            if k == key {
                last = Some(std::mem::replace(v, Value::Null));
                false
            } else {
                true
            }
        });
        last
    }

    /// Its entries, in order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.entries.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// Its keys, in order.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|(k, _)| k.as_str())
    }

    /// How many entries it has.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether it has none.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl FromIterator<(String, Value)> for Object {
    fn from_iter<I: IntoIterator<Item = (String, Value)>>(entries: I) -> Self {
        Self {
            entries: entries.into_iter().collect(),
        }
    }
}

/// Why text is not JSON, and where.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{reason} at line {line}, column {column}")]
pub struct JsonError {
    /// Counted from 1.
    pub line: usize,
    /// In characters, counted from 1.
    pub column: usize,
    /// What is wrong there.
    pub reason: &'static str,
}

/// How a file lays itself out, taken from its outermost object, so that what is rewritten
/// looks like the rest.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Style {
    /// One level of indent, or none for a file written on one line.
    indent: Option<String>,
    /// What sits between a key and its value, such as `": "`.
    colon: String,
    /// `"\n"` or `"\r\n"`.
    newline: String,
    /// In a file on one line: the space inside an object's braces, and after a comma.
    pad: String,
    gap: String,
}

impl Style {
    /// `JSON.stringify(layout, undefined, 2)`, which is how Foxglove exports a layout.
    fn foxglove() -> Self {
        Self {
            indent: Some("  ".to_owned()),
            colon: ": ".to_owned(),
            newline: "\n".to_owned(),
            pad: String::new(),
            gap: String::new(),
        }
    }
}

/// Where a value sat in the text it was read from.
#[derive(Debug, Clone)]
struct Span {
    text: Range<usize>,
    inner: Inner,
}

#[derive(Debug, Clone)]
enum Inner {
    Leaf,
    Items(Vec<Span>),
    /// Each entry's key as written, quotes included, and its value.
    Entries(Vec<(Range<usize>, Span)>),
}

/// JSON text and what it holds.
#[derive(Debug, Clone)]
pub struct Document {
    text: String,
    value: Value,
    span: Span,
    style: Style,
}

impl Document {
    /// Reads `text`, which must hold one JSON value. A byte order mark before it is kept.
    pub fn parse(text: &str) -> Result<Self, JsonError> {
        let mut parser = Parser::new(text);
        if parser.text[parser.at..].starts_with('\u{feff}') {
            parser.at += '\u{feff}'.len_utf8();
        }
        parser.skip_space();
        let (value, span) = parser.value(0)?;
        parser.skip_space();
        if parser.at != text.len() {
            return Err(parser.error("more after the end of the JSON"));
        }
        let style = style_of(text, &span);
        Ok(Self {
            text: text.to_owned(),
            value,
            span,
            style,
        })
    }

    /// What it holds.
    pub fn value(&self) -> &Value {
        &self.value
    }

    /// `value` written in place of what this document holds: the text of every part that
    /// did not change copied as it was, the rest laid out as the file is.
    pub fn write(&self, value: &Value) -> String {
        let mut out = String::with_capacity(self.text.len());
        out.push_str(&self.text[..self.span.text.start]);
        Writer {
            text: Some(&self.text),
            style: &self.style,
        }
        .value(&mut out, value, Some((&self.value, &self.span)), 0);
        out.push_str(&self.text[self.span.text.end..]);
        out
    }
}

/// `value` written as Foxglove writes a layout it exports: `JSON.stringify` with an
/// indent of two spaces, with no newline after.
pub fn write(value: &Value) -> String {
    let mut out = String::new();
    Writer {
        text: None,
        style: &Style::foxglove(),
    }
    .value(&mut out, value, None, 0);
    out
}

fn style_of(text: &str, span: &Span) -> Style {
    let foxglove = Style::foxglove();
    let Inner::Entries(entries) = &span.inner else {
        return foxglove;
    };
    let Some((first_key, first_value)) = entries.first() else {
        return foxglove;
    };
    let space = &text[span.text.start + 1..first_key.start];
    let colon = text[first_key.end..first_value.text.start].to_owned();
    match space.rfind('\n') {
        Some(at) => Style {
            indent: Some(space[at + 1..].to_owned()),
            colon,
            newline: if space[..at].ends_with('\r') {
                "\r\n".to_owned()
            } else {
                "\n".to_owned()
            },
            ..foxglove
        },
        None => {
            let gap = entries.get(1).map_or_else(String::new, |(second_key, _)| {
                let between = &text[first_value.text.end..second_key.start];
                between
                    .split_once(',')
                    .map_or_else(String::new, |(_, after)| after.to_owned())
            });
            Style {
                indent: None,
                colon,
                pad: space.to_owned(),
                gap,
                ..foxglove
            }
        }
    }
}

struct Writer<'a> {
    /// The text read, for copying what did not change.
    text: Option<&'a str>,
    style: &'a Style,
}

impl Writer<'_> {
    fn value(&self, out: &mut String, value: &Value, was: Option<(&Value, &Span)>, depth: usize) {
        if let (Some(text), Some((old, span))) = (self.text, was)
            && old == value
        {
            out.push_str(&text[span.text.clone()]);
            return;
        }
        match value {
            Value::Null => out.push_str("null"),
            Value::Bool(true) => out.push_str("true"),
            Value::Bool(false) => out.push_str("false"),
            Value::Number(number) => out.push_str(number.as_str()),
            Value::String(text) => escape(out, text),
            Value::Array(items) => {
                let olds = match was {
                    Some((
                        Value::Array(old),
                        Span {
                            inner: Inner::Items(spans),
                            ..
                        },
                    )) => Some((old.as_slice(), spans.as_slice())),
                    _ => None,
                };
                self.container(out, ('[', ']', ""), items.len(), depth, |out, n| {
                    let was = olds.and_then(|(old, spans)| Some((old.get(n)?, spans.get(n)?)));
                    self.value(out, &items[n], was, depth + 1);
                });
            }
            Value::Object(object) => {
                let olds = match was {
                    Some((
                        Value::Object(old),
                        Span {
                            inner: Inner::Entries(spans),
                            ..
                        },
                    )) => Some((old, spans.as_slice())),
                    _ => None,
                };
                let matched = olds.map(|(old, _)| match_entries(old, object));
                let pad = self.style.pad.as_str();
                self.container(out, ('{', '}', pad), object.len(), depth, |out, n| {
                    let (key, value) = &object.entries[n];
                    let was = match (olds, matched.as_ref()) {
                        (Some((old, spans)), Some(matched)) => {
                            matched[n].and_then(|m| Some((&old.entries.get(m)?.1, spans.get(m)?)))
                        }
                        _ => None,
                    };
                    match (self.text, was) {
                        (Some(text), Some((_, (key_text, _)))) => {
                            out.push_str(&text[key_text.clone()]);
                        }
                        _ => escape(out, key),
                    }
                    out.push_str(&self.style.colon);
                    self.value(out, value, was.map(|(v, (_, span))| (v, span)), depth + 1);
                });
            }
        }
    }

    fn container(
        &self,
        out: &mut String,
        (open, close, pad): (char, char, &str),
        count: usize,
        depth: usize,
        mut item: impl FnMut(&mut String, usize),
    ) {
        out.push(open);
        if count == 0 {
            out.push(close);
            return;
        }
        for n in 0..count {
            if n > 0 {
                out.push(',');
            }
            match &self.style.indent {
                Some(indent) => self.line(out, indent, depth + 1),
                None if n == 0 => out.push_str(pad),
                None => out.push_str(&self.style.gap),
            }
            item(out, n);
        }
        match &self.style.indent {
            Some(indent) => self.line(out, indent, depth),
            None => out.push_str(pad),
        }
        out.push(close);
    }

    fn line(&self, out: &mut String, indent: &str, depth: usize) {
        out.push_str(&self.style.newline);
        for _ in 0..depth {
            out.push_str(indent);
        }
    }
}

/// For each entry of `new`, the entry of `old` it stands for: the same key, the same
/// time it was written. Lets a key written twice keep both of its texts.
fn match_entries(old: &Object, new: &Object) -> Vec<Option<usize>> {
    let mut where_old: HashMap<&str, Vec<usize>> = HashMap::new();
    for (n, (key, _)) in old.entries.iter().enumerate() {
        where_old.entry(key).or_default().push(n);
    }
    let mut seen: HashMap<&str, usize> = HashMap::new();
    new.entries
        .iter()
        .map(|(key, _)| {
            let time = seen.entry(key).or_default();
            let found = where_old
                .get(key.as_str())
                .and_then(|at| at.get(*time).copied());
            *time += 1;
            found
        })
        .collect()
}

/// Writes `text` as a JSON string, escaping what `JSON.stringify` escapes and nothing
/// else.
fn escape(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// `value` as JavaScript's `Number.prototype.toString` writes it (ECMA-262,
/// Number::toString): the shortest digits that read back as the same double, in plain
/// notation from 1e-6 up to 1e21 and with an exponent outside it.
fn javascript_number(value: f64) -> Option<String> {
    if !value.is_finite() {
        return None;
    }
    if value == 0.0 {
        return Some("0".to_owned());
    }
    if value.is_sign_negative() {
        return javascript_number(-value).map(|text| format!("-{text}"));
    }
    // Rust's `{:e}` gives the same shortest digits, as `d.ddde±x`.
    let scientific = format!("{value:e}");
    let (mantissa, exponent) = scientific.split_once('e')?;
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let exponent: i32 = exponent.parse().ok()?;
    let k = i32::try_from(digits.len()).ok()?;
    let n = exponent + 1;
    let text = if k <= n && n <= 21 {
        format!("{digits}{}", "0".repeat(usize::try_from(n - k).ok()?))
    } else if 0 < n && n <= 21 {
        let (whole, fraction) = digits.split_at(usize::try_from(n).ok()?);
        format!("{whole}.{fraction}")
    } else if -6 < n && n <= 0 {
        format!("0.{}{digits}", "0".repeat(usize::try_from(-n).ok()?))
    } else {
        let (first, rest) = digits.split_at(1);
        let point = if rest.is_empty() { "" } else { "." };
        format!("{first}{point}{rest}e{:+}", n - 1)
    };
    Some(text)
}

struct Parser<'a> {
    text: &'a str,
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Parser<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            bytes: text.as_bytes(),
            at: 0,
        }
    }

    fn error(&self, reason: &'static str) -> JsonError {
        let before = &self.text[..self.at.min(self.text.len())];
        let line_start = before.rfind('\n').map_or(0, |n| n + 1);
        JsonError {
            line: before.matches('\n').count() + 1,
            column: before[line_start..].chars().count() + 1,
            reason,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn skip_space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn value(&mut self, depth: usize) -> Result<(Value, Span), JsonError> {
        if depth >= DEEPEST {
            return Err(self.error("nested too deep"));
        }
        let start = self.at;
        let leaf = |value: Value, end: usize| {
            (
                value,
                Span {
                    text: start..end,
                    inner: Inner::Leaf,
                },
            )
        };
        match self.peek() {
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"') => {
                let text = self.string()?;
                Ok(leaf(Value::String(text), self.at))
            }
            Some(b'-' | b'0'..=b'9') => {
                self.number()?;
                let number = Number(self.text[start..self.at].to_owned());
                Ok(leaf(Value::Number(number), self.at))
            }
            Some(b't') => {
                self.word("true")?;
                Ok(leaf(Value::Bool(true), self.at))
            }
            Some(b'f') => {
                self.word("false")?;
                Ok(leaf(Value::Bool(false), self.at))
            }
            Some(b'n') => {
                self.word("null")?;
                Ok(leaf(Value::Null, self.at))
            }
            Some(_) => Err(self.error("expected a value")),
            None => Err(self.error("the text ends where a value should be")),
        }
    }

    fn word(&mut self, word: &'static str) -> Result<(), JsonError> {
        if self.text[self.at..].starts_with(word) {
            self.at += word.len();
            Ok(())
        } else {
            Err(self.error("expected a value"))
        }
    }

    fn object(&mut self, depth: usize) -> Result<(Value, Span), JsonError> {
        let start = self.at;
        self.at += 1;
        let mut entries = Vec::new();
        let mut spans = Vec::new();
        self.skip_space();
        if self.peek() == Some(b'}') {
            self.at += 1;
        } else {
            loop {
                if self.peek() != Some(b'"') {
                    return Err(self.error("expected a key in quotes"));
                }
                let key_start = self.at;
                let key = self.string()?;
                let key_text = key_start..self.at;
                self.skip_space();
                if self.peek() != Some(b':') {
                    return Err(self.error("expected a colon after the key"));
                }
                self.at += 1;
                self.skip_space();
                let (value, span) = self.value(depth + 1)?;
                entries.push((key, value));
                spans.push((key_text, span));
                self.skip_space();
                match self.peek() {
                    Some(b',') => {
                        self.at += 1;
                        self.skip_space();
                    }
                    Some(b'}') => {
                        self.at += 1;
                        break;
                    }
                    _ => return Err(self.error("expected a comma or the end of the object")),
                }
            }
        }
        Ok((
            Value::Object(Object { entries }),
            Span {
                text: start..self.at,
                inner: Inner::Entries(spans),
            },
        ))
    }

    fn array(&mut self, depth: usize) -> Result<(Value, Span), JsonError> {
        let start = self.at;
        self.at += 1;
        let mut items = Vec::new();
        let mut spans = Vec::new();
        self.skip_space();
        if self.peek() == Some(b']') {
            self.at += 1;
        } else {
            loop {
                let (value, span) = self.value(depth + 1)?;
                items.push(value);
                spans.push(span);
                self.skip_space();
                match self.peek() {
                    Some(b',') => {
                        self.at += 1;
                        self.skip_space();
                    }
                    Some(b']') => {
                        self.at += 1;
                        break;
                    }
                    _ => return Err(self.error("expected a comma or the end of the array")),
                }
            }
        }
        Ok((
            Value::Array(items),
            Span {
                text: start..self.at,
                inner: Inner::Items(spans),
            },
        ))
    }

    fn number(&mut self) -> Result<(), JsonError> {
        if self.peek() == Some(b'-') {
            self.at += 1;
        }
        match self.peek() {
            Some(b'0') => self.at += 1,
            Some(b'1'..=b'9') => self.digits(),
            _ => return Err(self.error("expected a digit")),
        }
        if self.peek() == Some(b'.') {
            self.at += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.error("expected a digit after the decimal point"));
            }
            self.digits();
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.error("expected a digit in the exponent"));
            }
            self.digits();
        }
        Ok(())
    }

    fn digits(&mut self) {
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.at += 1;
        }
    }

    /// Reads a string from its opening quote to past its closing one.
    fn string(&mut self) -> Result<String, JsonError> {
        self.at += 1;
        let mut text = String::new();
        loop {
            let run_start = self.at;
            while let Some(byte) = self.peek() {
                if byte == b'"' || byte == b'\\' || byte < 0x20 {
                    break;
                }
                self.at += 1;
            }
            text.push_str(&self.text[run_start..self.at]);
            match self.peek() {
                Some(b'"') => {
                    self.at += 1;
                    return Ok(text);
                }
                Some(b'\\') => {
                    self.at += 1;
                    self.escape(&mut text)?;
                }
                Some(_) => return Err(self.error("a control character inside a string")),
                None => return Err(self.error("the text ends inside a string")),
            }
        }
    }

    fn escape(&mut self, text: &mut String) -> Result<(), JsonError> {
        let Some(byte) = self.peek() else {
            return Err(self.error("the text ends inside a string"));
        };
        self.at += 1;
        let c = match byte {
            b'"' => '"',
            b'\\' => '\\',
            b'/' => '/',
            b'b' => '\u{8}',
            b'f' => '\u{c}',
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'u' => {
                let first = self.hex4()?;
                if (0xd800..0xdc00).contains(&first) && self.text[self.at..].starts_with("\\u") {
                    let back = self.at;
                    self.at += 2;
                    let second = self.hex4()?;
                    if (0xdc00..0xe000).contains(&second) {
                        let joined = 0x10000 + ((first - 0xd800) << 10) + (second - 0xdc00);
                        text.push(char::from_u32(joined).unwrap_or('\u{fffd}'));
                        return Ok(());
                    }
                    self.at = back;
                }
                // JavaScript's strings may hold half of a surrogate pair and Rust's may
                // not. Such a string reads as U+FFFD here; its text is copied as written
                // unless it changes.
                char::from_u32(first).unwrap_or('\u{fffd}')
            }
            _ => {
                self.at -= 1;
                return Err(self.error("an escape JSON does not have"));
            }
        };
        text.push(c);
        Ok(())
    }

    fn hex4(&mut self) -> Result<u32, JsonError> {
        let digits = self
            .text
            .get(self.at..self.at + 4)
            .filter(|d| d.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(|| self.error("expected four hexadecimal digits after \\u"))?;
        let value = u32::from_str_radix(digits, 16)
            .map_err(|_| self.error("expected four hexadecimal digits after \\u"))?;
        self.at += 4;
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Document {
        Document::parse(text).expect("valid JSON")
    }

    fn number(text: &str) -> Value {
        Value::Number(Number::parse(text).expect("a number"))
    }

    fn set(document: &Document, key: &str, value: Value) -> String {
        let mut changed = document.value().clone();
        changed
            .as_object_mut()
            .expect("an object")
            .insert(key, value);
        document.write(&changed)
    }

    #[test]
    fn parse_should_read_every_kind_of_value() {
        let document = parse(r#"{"a": [null, true, false, -1.5e3, "x\ny"], "b": {}}"#);

        let expected = Value::Object(Object::from_iter([
            (
                "a".to_owned(),
                Value::Array(vec![
                    Value::Null,
                    Value::Bool(true),
                    Value::Bool(false),
                    number("-1.5e3"),
                    Value::string("x\ny"),
                ]),
            ),
            ("b".to_owned(), Value::Object(Object::new())),
        ]));
        assert_eq!(document.value(), &expected);
    }

    #[test]
    fn parse_should_decode_what_serde_json_decodes() {
        let text = r#"{"q": "\"\\\/\b\f\n\r\t\u00e9\ud83d\ude00", "n": [0, -0, 1E+2, 0.5e-3]}"#;

        let ours = parse(text);
        let theirs: serde_json::Value = serde_json::from_str(text).expect("valid JSON");

        let object = ours.value().as_object().expect("an object");
        assert_eq!(
            object.get("q").and_then(Value::as_str),
            theirs["q"].as_str()
        );
        let ours_numbers: Vec<f64> = object
            .get("n")
            .and_then(Value::as_array)
            .expect("an array")
            .iter()
            .filter_map(Value::as_f64)
            .collect();
        let theirs_numbers: Vec<f64> = theirs["n"]
            .as_array()
            .expect("an array")
            .iter()
            .filter_map(serde_json::Value::as_f64)
            .collect();
        assert_eq!(ours_numbers, theirs_numbers);
    }

    #[test]
    fn write_should_give_back_the_text_read_when_nothing_changed() {
        let text =
            "\u{feff}\r\n{ \"a\" :[1.0,2e1 ,\r\n \"\\u0041\\/\"],\t\"b\":{} , \"a\": null }\n\n";

        let document = parse(text);

        assert_eq!(document.write(document.value()), text);
    }

    #[test]
    fn write_should_copy_what_did_not_change_when_something_did() {
        let text = "{\n    \"keep\": [1.0, \"\\u00e9\"],\n    \"change\": 1\n}\n";
        let document = parse(text);

        let written = set(&document, "change", number("2"));

        assert_eq!(
            written,
            "{\n    \"keep\": [1.0, \"\\u00e9\"],\n    \"change\": 2\n}\n"
        );
    }

    #[test]
    fn write_should_lay_out_a_new_object_with_the_indent_of_the_file() {
        let document = parse("{\n\t\"a\": 1\n}");
        let mut new = Object::new();
        new.insert(
            "x",
            Value::Array(vec![number("1"), Value::Object(Object::new())]),
        );

        let written = set(&document, "b", Value::Object(new));

        assert_eq!(
            written,
            "{\n\t\"a\": 1,\n\t\"b\": {\n\t\t\"x\": [\n\t\t\t1,\n\t\t\t{}\n\t\t]\n\t}\n}"
        );
    }

    #[test]
    fn write_should_keep_a_file_on_one_line_on_one_line() {
        let document = parse(r#"{"a":1}"#);

        let written = set(&document, "b", Value::Array(vec![Value::Null]));

        assert_eq!(written, r#"{"a":1,"b":[null]}"#);
    }

    #[test]
    fn write_should_keep_the_spacing_of_a_file_on_one_line() {
        let document = parse(r#"{ "a" : 1 ,  "b" : 2 }"#);

        let written = set(&document, "c", Value::Array(vec![Value::Null, Value::Null]));

        assert_eq!(written, r#"{ "a" : 1,  "b" : 2,  "c" : [null,  null] }"#);
    }

    #[test]
    fn write_should_keep_windows_line_endings() {
        let document = parse("{\r\n  \"a\": 1\r\n}");

        let written = set(&document, "b", Value::Null);

        assert_eq!(written, "{\r\n  \"a\": 1,\r\n  \"b\": null\r\n}");
    }

    #[test]
    fn write_should_keep_both_texts_of_a_key_written_twice() {
        let document = parse(r#"{"\u0061": 1, "a": 2, "z": 0}"#);
        let mut changed = document.value().clone();
        changed
            .as_object_mut()
            .expect("an object")
            .insert("z", number("9"));

        assert_eq!(document.write(&changed), r#"{"\u0061": 1, "a": 2, "z": 9}"#);
    }

    #[test]
    fn write_should_write_a_layout_made_here_as_foxglove_exports_one() {
        let value = Value::Object(Object::from_iter([
            ("configById".to_owned(), Value::Object(Object::new())),
            (
                "layout".to_owned(),
                Value::Array(vec![Value::string("3D!a"), number("50")]),
            ),
        ]));

        assert_eq!(
            write(&value),
            "{\n  \"configById\": {},\n  \"layout\": [\n    \"3D!a\",\n    50\n  ]\n}"
        );
    }

    #[test]
    fn write_should_escape_strings_as_javascript_does() {
        let value = Value::string("\"\\/\u{8}\u{c}\n\r\t\u{1}\u{1f} \u{7f}é\u{2028}");

        assert_eq!(
            write(&value),
            "\"\\\"\\\\/\\b\\f\\n\\r\\t\\u0001\\u001f \u{7f}é\u{2028}\""
        );
    }

    #[test]
    fn from_f64_should_write_numbers_as_javascript_does() {
        let cases = [
            (50.0, "50"),
            (-0.0, "0"),
            (59.50834879406308, "59.50834879406308"),
            (0.1 + 0.2, "0.30000000000000004"),
            (1e21, "1e+21"),
            (123456789012345680000.0, "123456789012345680000"),
            (0.000001, "0.000001"),
            (1e-7, "1e-7"),
            (1.23e-18, "1.23e-18"),
            (-2.5e30, "-2.5e+30"),
            (5e-324, "5e-324"),
        ];

        let written: Vec<(f64, String)> = cases
            .iter()
            .map(|(value, _)| {
                let text = Number::from_f64(*value).map(|n| n.as_str().to_owned());
                (*value, text.unwrap_or_default())
            })
            .collect();
        let expected: Vec<(f64, String)> = cases
            .iter()
            .map(|(value, text)| (*value, (*text).to_owned()))
            .collect();
        assert_eq!(written, expected);
    }

    #[test]
    fn from_f64_should_refuse_what_json_cannot_hold() {
        assert_eq!(
            [f64::NAN, f64::INFINITY].map(Number::from_f64),
            [None, None]
        );
    }

    #[test]
    fn parse_should_say_where_text_stops_being_json() {
        let error = Document::parse("{\n  \"a\": [1, 2,]\n}").expect_err("not JSON");

        assert_eq!(
            error,
            JsonError {
                line: 2,
                column: 14,
                reason: "expected a value"
            }
        );
    }

    #[test]
    fn parse_should_point_at_an_escape_json_does_not_have() {
        let error = Document::parse(r#""a\x""#).expect_err("not JSON");

        assert_eq!(
            (error.column, error.reason),
            (4, "an escape JSON does not have")
        );
    }

    #[test]
    fn parse_should_refuse_what_json_does_not_allow() {
        let refused = [
            "01",
            "1.",
            "1e",
            "-",
            "{\"a\" 1}",
            "{a: 1}",
            "[1 2]",
            "\"\u{1}\"",
            "\"\\x\"",
            "\"\\u12\"",
            "\"open",
            "tru",
            "{} {}",
            "",
        ];

        let accepted: Vec<&str> = refused
            .iter()
            .copied()
            .filter(|text| Document::parse(text).is_ok())
            .collect();
        assert_eq!(accepted, Vec::<&str>::new());
    }

    #[test]
    fn parse_should_refuse_nesting_deeper_than_the_limit() {
        let deep = format!("{}{}", "[".repeat(DEEPEST + 1), "]".repeat(DEEPEST + 1));
        let shallow = format!("{}{}", "[".repeat(DEEPEST), "]".repeat(DEEPEST));

        assert_eq!(
            (
                Document::parse(&deep).map(|_| ()).map_err(|e| e.reason),
                Document::parse(&shallow).is_ok()
            ),
            (Err("nested too deep"), true)
        );
    }

    #[test]
    fn parse_should_refuse_objects_nested_deeper_than_the_limit() {
        let deep = format!("{}1{}", "{\"a\":".repeat(DEEPEST), "}".repeat(DEEPEST));

        assert_eq!(
            Document::parse(&deep).map(|_| ()).map_err(|e| e.reason),
            Err("nested too deep")
        );
    }

    #[test]
    fn write_should_put_the_files_own_colon_after_a_new_key() {
        let document = parse("{\n  \"a\" : 1\n}");

        let written = set(&document, "b", number("2"));

        assert_eq!(written, "{\n  \"a\" : 1,\n  \"b\" : 2\n}");
    }

    #[test]
    fn parse_should_read_half_a_surrogate_pair_and_write_it_back_as_written() {
        let text = r#"["\ud800", "\udc00\u0041"]"#;

        let document = parse(text);

        assert_eq!(
            (document.value(), document.write(document.value()).as_str()),
            (
                &Value::Array(vec![Value::string("\u{fffd}"), Value::string("\u{fffd}A")]),
                text
            )
        );
    }

    #[test]
    fn object_get_should_answer_with_the_last_of_a_key_written_twice() {
        let document = parse(r#"{"a": 1, "a": 2}"#);

        let a = document.value().as_object().and_then(|o| o.get("a"));

        assert_eq!(a, Some(&number("2")));
    }

    #[test]
    fn object_insert_should_replace_in_place_and_add_at_the_end() {
        let mut object =
            Object::from_iter([("a".to_owned(), number("1")), ("b".to_owned(), number("2"))]);

        object.insert("a", number("3"));
        object.insert("c", number("4"));

        let keys: Vec<&str> = object.keys().collect();
        assert_eq!(
            (keys, object.get("a")),
            (vec!["a", "b", "c"], Some(&number("3")))
        );
    }

    #[test]
    fn object_remove_should_take_out_every_time_a_key_was_written() {
        let mut object = Object::from_iter([
            ("a".to_owned(), number("1")),
            ("b".to_owned(), number("2")),
            ("a".to_owned(), number("3")),
        ]);

        let removed = object.remove("a");

        assert_eq!(
            (removed, object.keys().collect::<Vec<_>>()),
            (Some(number("3")), vec!["b"])
        );
    }

    #[test]
    fn is_blank_should_hold_only_for_values_that_say_nothing() {
        let blank: Vec<bool> = [
            Value::Null,
            Value::string(""),
            Value::Array(vec![]),
            Value::Object(Object::new()),
            Value::Bool(false),
            number("0"),
            Value::string(" "),
        ]
        .iter()
        .map(Value::is_blank)
        .collect();

        assert_eq!(blank, [true, true, true, true, false, false, false]);
    }

    #[test]
    fn number_parse_should_take_only_a_whole_json_number() {
        assert_eq!(
            ["1.5", "1.5 ", "+1", "-0.0e-0"].map(|t| Number::parse(t).is_some()),
            [true, false, false, true]
        );
    }
}
