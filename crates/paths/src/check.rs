//! A path checked against the definition of its topic's messages.
//!
//! Checking finds every mistake a definition can show before any message arrives: a field
//! that is not there (with the nearest name, or where the field is one level down), a
//! field taken from an array without an index, a filter that compares a number with text,
//! a function given what it cannot take. Each error says where in the text it is and what
//! to write instead. A bare name in a filter is looked up among the constants of the
//! message that holds the field, of the field's own type, as Foxglove reads enums.
//!
//! ROS keeps a message's constants apart from its fields, and the decoder does too, so a
//! constant is matched to a field by its type alone, not by where it was written.
//! Foxglove's app also takes into account which field the constants were written above.

use std::sync::Arc;

use disrupt_decode::{Definitions, FieldType, Primitive, Repeat, Value};

use crate::Variables;
use crate::eval;
use crate::function::{Function, Order, SeriesKind};
use crate::reader::{self, Encoding, Reader};
use crate::syntax::{Bound, Filter, Literal, Op, Path, Rhs, Span, Step, Then};

/// Why a path does not fit the definition of its topic's messages.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct CheckError {
    /// Where in the path's text the problem is.
    pub span: Span,
    /// What is wrong, and what to write instead.
    pub message: String,
}

/// What a path has reached at some point: what it would give if it stopped there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Ty {
    /// A field's value: a message, a primitive, or an array of either.
    Value(FieldType, Repeat),
    /// `sec` or `nsec` of a ROS 1 `time` or `duration`.
    TimePart { duration: bool, nsec: bool },
    /// What a function of numbers gives.
    Number,
    /// What `@rpy`, `@ypr` or `@yrp` gives.
    Euler(Order),
    /// What `@quat`, `@quat_xyzw` or `@quat_wxyz` gives.
    Quaternion,
}

/// One step of a checked selection, with what the definition says about it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Resolved {
    /// Field `index` of message type `message`.
    Field { message: usize, index: usize },
    /// `sec` or `nsec` of a ROS 1 time or duration.
    TimePart { duration: bool, nsec: bool },
    Index {
        bound: Bound,
        elem: FieldType,
        repeat: Repeat,
    },
    Slice {
        start: Option<Bound>,
        end: Option<Bound>,
        elem: FieldType,
        repeat: Repeat,
    },
    Filter {
        fields: Vec<Resolved>,
        op: Op,
        rhs: Rhs,
    },
}

/// A field that can be written next, for autocompletion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldInfo {
    /// Its name, quoted if a path needs it quoted.
    pub name: String,
    /// Its type, as the definition writes it (`float64`, `geometry_msgs/Point[]`).
    pub type_name: String,
}

/// A path that fits the definition of its topic's messages, with enum names resolved.
#[derive(Debug, Clone)]
pub struct Checked {
    pub(crate) path: Path,
    pub(crate) definitions: Arc<Definitions>,
    pub(crate) resolved: Vec<Resolved>,
    /// What each value the path gives is, after its functions.
    pub(crate) output: Ty,
}

impl Checked {
    /// The path, with each enum name in its filters replaced by its number.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The definition it was checked against.
    pub fn definitions(&self) -> &Definitions {
        &self.definitions
    }

    /// What the path selects from one decoded message; see [`Path::evaluate`]. Enum names
    /// match here, since checking resolved them.
    pub fn evaluate(&self, message: &Value, variables: &Variables) -> Vec<Value> {
        eval::evaluate(&self.path, message, variables)
    }

    /// A reader that takes the same values straight from messages' bytes, in `encoding`,
    /// without decoding the rest of each message.
    pub fn compile(&self, encoding: Encoding) -> Reader {
        reader::compile(self, encoding)
    }

    /// The type of each value the path gives (`float64`, `geometry_msgs/Pose`, `number`).
    pub fn type_name(&self) -> String {
        type_name(&self.definitions, self.output)
    }

    /// Whether each value the path gives is a number (or a boolean), so that it can be
    /// plotted as it is.
    pub fn is_numeric(&self) -> bool {
        is_numeric(self.output)
    }

    /// The fields that can follow the path with a `.`: a message's fields, a ROS 1 time's
    /// `sec` and `nsec`, or the names an Euler or quaternion function gives.
    pub fn fields(&self) -> Vec<FieldInfo> {
        fields_of(&self.definitions, self.output)
            .into_iter()
            .map(|(name, ty)| FieldInfo {
                name: crate::syntax::quote_if_needed(&name),
                type_name: type_name(&self.definitions, ty),
            })
            .collect()
    }
}

fn primitive_name(p: Primitive) -> &'static str {
    match p {
        Primitive::Bool => "bool",
        Primitive::Int8 => "int8",
        Primitive::UInt8 => "uint8",
        Primitive::Int16 => "int16",
        Primitive::UInt16 => "uint16",
        Primitive::Int32 => "int32",
        Primitive::UInt32 => "uint32",
        Primitive::Int64 => "int64",
        Primitive::UInt64 => "uint64",
        Primitive::Float32 => "float32",
        Primitive::Float64 => "float64",
        Primitive::String => "string",
        Primitive::WString => "wstring",
        Primitive::Time => "time",
        Primitive::Duration => "duration",
    }
}

pub(crate) fn type_name(definitions: &Definitions, ty: Ty) -> String {
    match ty {
        Ty::Value(field, repeat) => {
            let element = match field {
                FieldType::Primitive(p) => primitive_name(p).to_string(),
                FieldType::Message(m) => definitions
                    .types
                    .get(m)
                    .map_or_else(|| "a message".to_string(), |t| t.name.clone()),
            };
            match repeat {
                Repeat::Once => element,
                Repeat::Fixed(n) => format!("{element}[{n}]"),
                Repeat::Sequence => format!("{element}[]"),
            }
        }
        Ty::TimePart { duration, nsec } => {
            if duration && !nsec { "int32" } else { "uint32" }.to_string()
        }
        Ty::Number => "number".to_string(),
        Ty::Euler(order) => {
            let [a, b, c] = order.names();
            format!("{a}, {b} and {c}")
        }
        Ty::Quaternion => "quaternion".to_string(),
    }
}

fn numeric_primitive(p: Primitive) -> bool {
    !matches!(
        p,
        Primitive::String | Primitive::WString | Primitive::Time | Primitive::Duration
    )
}

pub(crate) fn is_numeric(ty: Ty) -> bool {
    match ty {
        Ty::Value(FieldType::Primitive(p), Repeat::Once) => numeric_primitive(p),
        Ty::TimePart { .. } | Ty::Number => true,
        _ => false,
    }
}

fn is_numeric_array(ty: Ty) -> bool {
    matches!(ty, Ty::Value(FieldType::Primitive(p), Repeat::Fixed(_) | Repeat::Sequence) if numeric_primitive(p))
}

fn time_parts(duration: bool) -> Vec<(Arc<str>, Ty)> {
    [false, true]
        .into_iter()
        .map(|nsec| {
            let name = if nsec { "nsec" } else { "sec" };
            (Arc::from(name), Ty::TimePart { duration, nsec })
        })
        .collect()
}

/// The fields that can be taken from what a path has reached.
pub(crate) fn fields_of(definitions: &Definitions, ty: Ty) -> Vec<(Arc<str>, Ty)> {
    match ty {
        Ty::Value(FieldType::Message(m), Repeat::Once) => definitions
            .types
            .get(m)
            .map(|t| {
                t.fields
                    .iter()
                    .map(|f| (Arc::clone(&f.name), Ty::Value(f.ty, f.repeat)))
                    .collect()
            })
            .unwrap_or_default(),
        Ty::Value(FieldType::Primitive(Primitive::Time), Repeat::Once) => time_parts(false),
        Ty::Value(FieldType::Primitive(Primitive::Duration), Repeat::Once) => time_parts(true),
        Ty::Euler(order) => order
            .names()
            .into_iter()
            .map(|n| (Arc::from(n), Ty::Number))
            .collect(),
        Ty::Quaternion => ["x", "y", "z", "w"]
            .into_iter()
            .map(|n| (Arc::from(n), Ty::Number))
            .collect(),
        _ => Vec::new(),
    }
}

/// Whether a message type has every one of these fields, each a number.
fn has_numbers(definitions: &Definitions, ty: Ty, names: &[&str]) -> bool {
    let fields = fields_of(definitions, ty);
    names
        .iter()
        .all(|name| fields.iter().any(|(n, t)| &**n == *name && is_numeric(*t)))
}

/// A field of what a path has reached, as the selection steps through it.
fn field(definitions: &Definitions, ty: Ty, name: &str) -> Option<(Resolved, Ty)> {
    match ty {
        Ty::Value(FieldType::Message(message), Repeat::Once) => {
            let fields = &definitions.types.get(message)?.fields;
            let index = fields.iter().position(|f| &*f.name == name)?;
            let f = &fields[index];
            Some((
                Resolved::Field { message, index },
                Ty::Value(f.ty, f.repeat),
            ))
        }
        Ty::Value(
            FieldType::Primitive(p @ (Primitive::Time | Primitive::Duration)),
            Repeat::Once,
        ) => {
            let duration = p == Primitive::Duration;
            let nsec = match name {
                "sec" => false,
                "nsec" => true,
                _ => return None,
            };
            Some((
                Resolved::TimePart { duration, nsec },
                Ty::TimePart { duration, nsec },
            ))
        }
        _ => None,
    }
}

fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.to_lowercase().chars().collect();
    let b: Vec<char> = b.to_lowercase().chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut previous = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let substitute = previous + usize::from(ca != cb);
            previous = row[j + 1];
            row[j + 1] = substitute.min(row[j] + 1).min(previous + 1);
        }
    }
    row[b.len()]
}

/// The candidate nearest to `name`, if it is near enough to be a slip of the keyboard.
pub(crate) fn closest<'a>(
    name: &str,
    candidates: impl Iterator<Item = &'a str>,
) -> Option<&'a str> {
    let most = if name.chars().count() <= 3 { 1 } else { 2 };
    candidates
        .map(|c| (edit_distance(name, c), c))
        .filter(|(d, _)| *d <= most)
        .min_by_key(|(d, _)| *d)
        .map(|(_, c)| c)
}

/// Where a field of this name is, a level or two down, as `stats.author`.
fn nested(definitions: &Definitions, ty: Ty, name: &str, depth: usize) -> Option<String> {
    if depth == 0 {
        return None;
    }
    let fields = fields_of(definitions, ty);
    for (field, field_ty) in &fields {
        if fields_of(definitions, *field_ty)
            .iter()
            .any(|(n, _)| &**n == name)
        {
            return Some(format!("{field}.{name}"));
        }
    }
    fields.iter().find_map(|(field, field_ty)| {
        nested(definitions, *field_ty, name, depth - 1).map(|below| format!("{field}.{below}"))
    })
}

fn list(names: &[&str]) -> String {
    let quoted: Vec<String> = names.iter().map(|n| format!("`{n}`")).collect();
    match quoted.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Why `name` cannot be taken from what `before` reached.
fn missing_field(definitions: &Definitions, ty: Ty, before: &str, name: &str) -> String {
    let ty_name = type_name(definitions, ty);
    match ty {
        Ty::Value(FieldType::Message(_), Repeat::Once) => {
            let fields = fields_of(definitions, ty);
            let names: Vec<&str> = fields.iter().map(|(n, _)| &**n).collect();
            let mut message = format!("`{before}` ({ty_name}) has no field `{name}`");
            if let Some(close) = closest(name, names.iter().copied()) {
                message.push_str(&format!("; did you mean `{before}.{close}`?"));
            } else if let Some(deeper) = nested(definitions, ty, name, 3) {
                message.push_str(&format!("; did you mean `{before}.{deeper}`?"));
            } else if names.is_empty() {
                message.push_str("; it has no fields");
            } else {
                message.push_str(&format!("; its fields are {}", list(&names)));
            }
            message
        }
        Ty::Value(_, Repeat::Fixed(_) | Repeat::Sequence) => format!(
            "`{before}` ({ty_name}) is an array: take one element, as `{before}[0]`, or all of them, as `{before}[:]`, before `.{name}`"
        ),
        Ty::Value(FieldType::Primitive(Primitive::Time | Primitive::Duration), Repeat::Once) => {
            format!("`{before}` ({ty_name}) has only `sec` and `nsec`, not `{name}`")
        }
        Ty::Value(..) | Ty::TimePart { .. } => format!("`{before}` ({ty_name}) has no fields"),
        Ty::Number => format!("`{before}` gives a number, which has no fields"),
        Ty::Euler(_) | Ty::Quaternion => {
            let fields = fields_of(definitions, ty);
            let names: Vec<&str> = fields.iter().map(|(n, _)| &**n).collect();
            format!("`{before}` gives {}; there is no `{name}`", list(&names))
        }
    }
}

/// What a function needs, if `ty` is not it; otherwise what it gives.
fn function_output(
    definitions: &Definitions,
    function: &Function,
    ty: Ty,
) -> Result<Ty, &'static str> {
    match function {
        Function::Scalar(_)
        | Function::Arith(..)
        | Function::Series(SeriesKind::Delta | SeriesKind::Derivative | SeriesKind::Integral) => {
            if is_numeric(ty) {
                Ok(Ty::Number)
            } else {
                Err("a number")
            }
        }
        Function::Series(SeriesKind::TimeDelta) => Ok(Ty::Number),
        Function::Length => match ty {
            Ty::Value(_, Repeat::Fixed(_) | Repeat::Sequence) => Ok(Ty::Number),
            _ => Err("an array"),
        },
        Function::Norm => {
            let vector = matches!(ty, Ty::Value(FieldType::Message(_), Repeat::Once))
                && has_numbers(definitions, ty, &["x", "y"])
                && fields_of(definitions, ty)
                    .iter()
                    .all(|(n, t)| &**n != "z" || is_numeric(*t));
            if vector || is_numeric_array(ty) {
                Ok(Ty::Number)
            } else {
                Err(
                    "a vector, with numeric fields `x` and `y` and perhaps `z`, or an array of numbers",
                )
            }
        }
        Function::Euler(order) => {
            if ty == Ty::Quaternion || has_numbers(definitions, ty, &["x", "y", "z", "w"]) {
                Ok(Ty::Euler(*order))
            } else {
                Err("a quaternion, with numeric fields `x`, `y`, `z` and `w`")
            }
        }
        Function::Quat => {
            if matches!(ty, Ty::Euler(_)) || has_numbers(definitions, ty, &["roll", "pitch", "yaw"])
            {
                Ok(Ty::Quaternion)
            } else {
                Err("roll, pitch and yaw, as numeric fields `roll`, `pitch` and `yaw`")
            }
        }
        Function::QuatXyzw | Function::QuatWxyz => match ty {
            Ty::Value(FieldType::Primitive(p), Repeat::Fixed(4) | Repeat::Sequence)
                if numeric_primitive(p) =>
            {
                Ok(Ty::Quaternion)
            }
            _ => Err("an array of four numbers"),
        },
    }
}

/// What a filter can compare a field with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    Number,
    Text,
    Bool,
}

fn class(ty: Ty) -> Option<Class> {
    match ty {
        Ty::Value(FieldType::Primitive(Primitive::Bool), Repeat::Once) => Some(Class::Bool),
        Ty::Value(FieldType::Primitive(Primitive::String | Primitive::WString), Repeat::Once) => {
            Some(Class::Text)
        }
        ty if is_numeric(ty) => Some(Class::Number),
        _ => None,
    }
}

/// Whether a constant written with this type can stand for a value of the field's type.
fn constant_fits(written: &str, field: Primitive) -> bool {
    use Primitive::*;
    match written.trim() {
        // `byte` is signed in ROS 1 and unsigned in ROS 2; the definition alone does not say which.
        "byte" => matches!(field, Int8 | UInt8),
        "char" | "uint8" => field == UInt8,
        "int8" => field == Int8,
        "int16" => field == Int16,
        "uint16" => field == UInt16,
        "int32" => field == Int32,
        "uint32" => field == UInt32,
        "int64" => field == Int64,
        "uint64" => field == UInt64,
        "float32" => field == Float32,
        "float64" => field == Float64,
        _ => false,
    }
}

fn constant_number(written: &str) -> Option<Literal> {
    let written = written.trim();
    written
        .parse::<i128>()
        .map(Literal::Int)
        .ok()
        .or_else(|| written.parse::<f64>().ok().map(Literal::Float))
}

struct Checker<'a> {
    path: &'a Path,
    definitions: &'a Definitions,
}

impl Checker<'_> {
    fn fail<T>(&self, span: Span, message: String) -> Result<T, CheckError> {
        Err(CheckError { span, message })
    }

    /// The path's text before a point, as the person wrote it.
    fn before(&self, at: usize) -> &str {
        self.path.text[..at].trim_start()
    }

    fn filter(&self, ty: Ty, filter: &mut Filter, span: &Span) -> Result<Resolved, CheckError> {
        let container = self.before(span.start);
        match ty {
            Ty::Value(FieldType::Message(_), Repeat::Once) => {}
            Ty::Value(_, Repeat::Fixed(_) | Repeat::Sequence) => {
                return self.fail(
                    span.clone(),
                    format!(
                        "`{container}` ({}) is an array: filter its elements by slicing it first, as `{container}[:]{{…}}`",
                        type_name(self.definitions, ty)
                    ),
                );
            }
            _ => {
                return self.fail(
                    span.clone(),
                    format!(
                        "a filter looks at the fields of a message; `{container}` ({}) has none",
                        type_name(self.definitions, ty)
                    ),
                );
            }
        }
        let mut here = ty;
        let mut holder = None;
        let mut resolved = Vec::new();
        let mut written = String::new();
        for (name, name_span) in &filter.fields {
            let described = if written.is_empty() {
                container
            } else {
                &written
            };
            let Some((step, next)) = field(self.definitions, here, name) else {
                return self.fail(
                    name_span.clone(),
                    missing_field(self.definitions, here, described, name),
                );
            };
            holder = match step {
                Resolved::Field { message, .. } => Some(message),
                _ => None,
            };
            resolved.push(step);
            here = next;
            if !written.is_empty() {
                written.push('.');
            }
            written.push_str(name);
        }
        let lhs_span = filter.fields.first().map_or(0, |(_, s)| s.start)
            ..filter.fields.last().map_or(0, |(_, s)| s.end);
        let ty_name = type_name(self.definitions, here);
        let Some(class) = class(here) else {
            let hint = match fields_of(self.definitions, here).first() {
                Some((first, _)) => format!("; compare one of its fields, as `{written}.{first}`"),
                None => String::new(),
            };
            return self.fail(
                lhs_span,
                format!(
                    "a filter compares one value, and `{written}` ({ty_name}) is not one{hint}"
                ),
            );
        };
        let wants = match class {
            Class::Number => "a number or an enum name",
            Class::Text => "text in quotes",
            Class::Bool => "`true` or `false`",
        };
        let mismatch = |what: &str| CheckError {
            span: filter.rhs_span.clone(),
            message: format!(
                "`{written}` ({ty_name}) cannot be compared with {what}; compare it with {wants}"
            ),
        };
        match (&filter.rhs, class) {
            (Rhs::Var(_), _)
            | (Rhs::Literal(Literal::Int(_) | Literal::Float(_)), Class::Number)
            | (Rhs::Literal(Literal::Text(_)), Class::Text)
            | (Rhs::Literal(Literal::Bool(_)), Class::Bool) => {}
            (Rhs::Enum(name), Class::Number) => {
                let number = self.enum_value(holder, here, name, &written, &ty_name);
                filter.rhs = Rhs::Literal(number.map_err(|message| CheckError {
                    span: filter.rhs_span.clone(),
                    message,
                })?);
            }
            (Rhs::Enum(name), Class::Text) => {
                return self.fail(
                    filter.rhs_span.clone(),
                    format!("`{written}` ({ty_name}) is text: put `{name}` in quotes, as `\"{name}\"`, to compare with it"),
                );
            }
            (Rhs::Enum(_), Class::Bool) => return Err(mismatch("an enum name")),
            (Rhs::Literal(Literal::Text(_)), _) => return Err(mismatch("text")),
            (Rhs::Literal(Literal::Bool(_)), _) => return Err(mismatch("a boolean")),
            (Rhs::Literal(_), _) => return Err(mismatch("a number")),
        }
        Ok(Resolved::Filter {
            fields: resolved,
            op: filter.op,
            rhs: filter.rhs.clone(),
        })
    }

    fn enum_value(
        &self,
        holder: Option<usize>,
        ty: Ty,
        name: &str,
        written: &str,
        ty_name: &str,
    ) -> Result<Literal, String> {
        let message = holder.and_then(|m| self.definitions.types.get(m));
        let primitive = match ty {
            Ty::Value(FieldType::Primitive(p), Repeat::Once) => Some(p),
            _ => None,
        };
        let candidates: Vec<(&str, Literal)> = match (message, primitive) {
            (Some(message), Some(primitive)) => message
                .constants
                .iter()
                .filter(|c| constant_fits(&c.ty, primitive))
                .filter_map(|c| Some((c.name.as_str(), constant_number(&c.value)?)))
                .collect(),
            _ => Vec::new(),
        };
        if let Some((_, number)) = candidates.iter().find(|(n, _)| *n == name) {
            return Ok(number.clone());
        }
        let Some(owner) = message.map(|m| m.name.as_str()) else {
            return Err(format!(
                "`{written}` ({ty_name}) is not a field of a message, so `{name}` names no constant; compare it with a number"
            ));
        };
        let names: Vec<&str> = candidates.iter().map(|(n, _)| *n).collect();
        let hint = match closest(name, names.iter().copied()) {
            Some(close) => format!("; did you mean `{close}`?"),
            None if names.is_empty() => format!("; it has none of type {ty_name}"),
            None => format!("; its constants of type {ty_name} are {}", list(&names)),
        };
        Err(format!(
            "`{owner}` has no constant `{name}` to compare `{written}` ({ty_name}) with{hint}"
        ))
    }
}

pub(crate) fn check(path: &Path, definitions: &Definitions) -> Result<Checked, CheckError> {
    let checker = Checker { path, definitions };
    if definitions.types.is_empty() {
        return checker.fail(
            0..path.text.len(),
            "the topic's definition holds no message type".to_string(),
        );
    }
    // `Definitions::parse` never makes one, but the fields are public: a type that names a
    // type the definition does not hold would send a reader past the end of the list.
    let count = definitions.types.len();
    if let Some(bad) = definitions.types.iter().find(|t| {
        t.fields
            .iter()
            .any(|f| matches!(f.ty, FieldType::Message(m) if m >= count))
    }) {
        return checker.fail(
            0..path.text.len(),
            format!("`{}` uses a type its definition does not hold", bad.name),
        );
    }
    let mut ty = Ty::Value(FieldType::Message(0), Repeat::Once);
    let mut resolved = Vec::new();
    let mut steps = path.steps.clone();
    for step in &mut steps {
        let before = checker.before(step.span.start);
        let array = |verb: &str| match ty {
            Ty::Value(elem, repeat @ (Repeat::Fixed(_) | Repeat::Sequence)) => Ok((elem, repeat)),
            _ => Err(CheckError {
                span: step.span.clone(),
                message: format!(
                    "`{before}` ({}) is not an array, so it cannot be {verb}",
                    type_name(definitions, ty)
                ),
            }),
        };
        match &mut step.item {
            Step::Field(name) => {
                let Some((step_resolved, next)) = field(definitions, ty, name) else {
                    return checker.fail(
                        step.span.clone(),
                        missing_field(definitions, ty, before, name),
                    );
                };
                resolved.push(step_resolved);
                ty = next;
            }
            Step::Index(bound) => {
                let (elem, repeat) = array("indexed")?;
                resolved.push(Resolved::Index {
                    bound: bound.clone(),
                    elem,
                    repeat,
                });
                ty = Ty::Value(elem, Repeat::Once);
            }
            Step::Slice(start, end) => {
                let (elem, repeat) = array("sliced")?;
                resolved.push(Resolved::Slice {
                    start: start.clone(),
                    end: end.clone(),
                    elem,
                    repeat,
                });
                ty = Ty::Value(elem, Repeat::Once);
            }
            Step::Filter(filter) => {
                let span = step.span.clone();
                resolved.push(checker.filter(ty, filter, &span)?);
            }
        }
    }
    for then in &path.then {
        let before = checker.before(then.span.start);
        match &then.item {
            Then::Call(function) => match function_output(definitions, function, ty) {
                Ok(next) => ty = next,
                Err(needs) => {
                    return checker.fail(
                        then.span.clone(),
                        format!(
                            "@{} needs {needs}; `{before}` is {}",
                            function.name(),
                            type_name(definitions, ty)
                        ),
                    );
                }
            },
            Then::Field(name) => {
                let found = match ty {
                    Ty::Euler(_) | Ty::Quaternion => fields_of(definitions, ty)
                        .into_iter()
                        .find(|(n, _)| **n == **name),
                    _ => None,
                };
                let Some((_, next)) = found else {
                    return checker.fail(
                        then.span.clone(),
                        missing_field(definitions, ty, before, name),
                    );
                };
                ty = next;
            }
        }
    }
    Ok(Checked {
        path: Path {
            steps,
            ..path.clone()
        },
        definitions: Arc::new(definitions.clone()),
        resolved,
        output: ty,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOOKS: &str = "\
Stats stats
Reader[] readers
float64[4] quad
float32[] values
time stamp
duration took
uint8 IDLE=0
uint8 MOVING=2
int32 OTHER=2
uint8 status
string name
================================================================================
MSG: pkg/Stats
uint32 pages
string author
Point where
================================================================================
MSG: pkg/Point
float64 x
float64 y
float64 z
================================================================================
MSG: pkg/Reader
int64 id
string name
bool isCurrentlyReading
";

    fn definitions() -> Definitions {
        Definitions::parse("pkg/Books", BOOKS, true).unwrap()
    }

    fn checked(text: &str) -> Checked {
        Path::parse(text).unwrap().check(&definitions()).unwrap()
    }

    fn error(text: &str) -> CheckError {
        Path::parse(text)
            .unwrap()
            .check(&definitions())
            .unwrap_err()
    }

    #[test]
    fn check_should_accept_nested_fields_and_name_what_they_reach() {
        assert_eq!(checked("/b.stats.pages").type_name(), "uint32");
        assert_eq!(checked("/b.stats").type_name(), "pkg/Stats");
        assert_eq!(checked("/b.readers").type_name(), "pkg/Reader[]");
        assert_eq!(checked("/b.quad").type_name(), "float64[4]");
    }

    #[test]
    fn check_should_take_sec_and_nsec_of_ros1_times() {
        let sec = checked("/b.stamp.sec");
        assert_eq!(sec.type_name(), "uint32");
        assert!(sec.is_numeric());
        assert_eq!(checked("/b.took.sec").type_name(), "int32");
        assert_eq!(checked("/b.took.nsec").type_name(), "uint32");
        assert!(
            error("/b.stamp.secs")
                .message
                .contains("only `sec` and `nsec`")
        );
    }

    #[test]
    fn check_should_suggest_a_field_one_slip_away() {
        let e = error("/b.stats.pagse");
        assert_eq!(e.span, 8..14);
        assert_eq!(
            e.message,
            "`/b.stats` (pkg/Stats) has no field `pagse`; did you mean `/b.stats.pages`?"
        );
    }

    #[test]
    fn check_should_suggest_where_a_field_is_one_level_down() {
        let e = error("/b{stats.pages==100}.author");
        assert!(
            e.message
                .ends_with("did you mean `/b{stats.pages==100}.stats.author`?"),
            "{e}"
        );
    }

    #[test]
    fn check_should_list_the_fields_when_nothing_is_close() {
        let e = error("/b.stats.zzzzzz");
        assert!(
            e.message
                .ends_with("its fields are `pages`, `author` and `where`"),
            "{e}"
        );
    }

    #[test]
    fn check_should_say_to_index_an_array_before_taking_a_field() {
        let e = error("/b.readers.name");
        assert!(
            e.message.contains(
                "take one element, as `/b.readers[0]`, or all of them, as `/b.readers[:]`"
            ),
            "{e}"
        );
    }

    #[test]
    fn check_should_refuse_a_field_of_a_primitive() {
        assert!(
            error("/b.status.x")
                .message
                .contains("(uint8) has no fields")
        );
    }

    #[test]
    fn check_should_refuse_indexing_what_is_not_an_array() {
        assert!(error("/b.stats[0]").message.contains("cannot be indexed"));
        assert!(error("/b.name[:]").message.contains("cannot be sliced"));
    }

    #[test]
    fn check_should_take_the_element_type_after_an_index_or_slice() {
        assert_eq!(checked("/b.readers[0].id").type_name(), "int64");
        let all = checked("/b.readers[:].name");
        assert_eq!(all.type_name(), "string");
        assert!(all.path().is_multi());
    }

    #[test]
    fn check_should_accept_filters_comparing_like_with_like() {
        checked("/b{stats.pages>200}");
        checked("/b.readers[:]{id==1}{isCurrentlyReading==true}.name");
        checked("/b{stats.author=='Tommy'}");
        checked("/b.readers[:]{id==$my_id}");
        checked("/b{stamp.sec>=3}");
    }

    #[test]
    fn check_should_refuse_a_filter_comparing_a_number_with_text() {
        let e = error("/b{stats.pages==\"100\"}");
        assert_eq!(e.span, 16..21);
        assert_eq!(
            e.message,
            "`stats.pages` (uint32) cannot be compared with text; compare it with a number or an enum name"
        );
    }

    #[test]
    fn check_should_refuse_a_filter_comparing_text_or_booleans_with_numbers() {
        assert!(
            error("/b{name==1}")
                .message
                .contains("with a number; compare it with text in quotes")
        );
        assert!(
            error("/b.readers[:]{isCurrentlyReading==1}")
                .message
                .contains("compare it with `true` or `false`")
        );
        assert!(
            error("/b{status==true}")
                .message
                .contains("cannot be compared with a boolean")
        );
        assert!(
            error("/b.readers[:]{isCurrentlyReading==YES}")
                .message
                .contains("cannot be compared with an enum name")
        );
    }

    #[test]
    fn check_should_say_to_quote_a_bare_word_compared_with_text() {
        let e = error("/b{name==OK}");
        assert!(e.message.contains("put `OK` in quotes, as `\"OK\"`"), "{e}");
    }

    #[test]
    fn check_should_refuse_a_filter_on_a_whole_message_or_an_array() {
        assert!(
            error("/b{stats==1}")
                .message
                .contains("compare one of its fields, as `stats.pages`")
        );
        assert!(
            error("/b.readers{id==1}")
                .message
                .contains("slicing it first, as `/b.readers[:]{…}`")
        );
        assert!(error("/b.status{a==1}").message.contains("has none"));
    }

    #[test]
    fn check_should_say_which_filter_field_is_missing() {
        let e = error("/b.readers[:]{idd==1}");
        assert_eq!(e.span, 14..17);
        assert!(
            e.message.contains("did you mean `/b.readers[:].id`?"),
            "{e}"
        );
        assert!(
            error("/b{stats.pagez==1}")
                .message
                .contains("`stats` (pkg/Stats) has no field `pagez`")
        );
    }

    #[test]
    fn check_should_resolve_an_enum_name_to_its_number() {
        let path = checked("/b{status==MOVING}");
        match &path.path().steps[0].item {
            Step::Filter(filter) => assert_eq!(filter.rhs, Rhs::Literal(Literal::Int(2))),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn check_should_take_only_constants_of_the_fields_type() {
        // OTHER is an int32, and `status` a uint8.
        let e = error("/b{status==OTHER}");
        assert!(
            e.message.contains("`pkg/Books` has no constant `OTHER`"),
            "{e}"
        );
        assert!(e.message.contains("`IDLE` and `MOVING`"), "{e}");
    }

    #[test]
    fn check_should_suggest_an_enum_name_one_slip_away() {
        assert!(
            error("/b{status==MOVNG}")
                .message
                .ends_with("did you mean `MOVING`?")
        );
    }

    #[test]
    fn check_should_say_when_a_message_has_no_constants_for_a_field() {
        assert!(
            error("/b{stats.pages==BIG}")
                .message
                .ends_with("it has none of type uint32")
        );
        assert!(
            error("/b{stamp.sec==BIG}")
                .message
                .contains("names no constant")
        );
    }

    #[test]
    fn check_should_accept_functions_given_what_they_need() {
        assert_eq!(checked("/b.stats.pages.@abs").type_name(), "number");
        assert_eq!(checked("/b.values.@length").type_name(), "number");
        assert!(checked("/b.stats.where.@norm").is_numeric());
        assert!(checked("/b.values.@norm").is_numeric());
        assert_eq!(
            checked("/b.quad.@quat_xyzw.@ypr.yaw.@degrees").type_name(),
            "number"
        );
        assert_eq!(checked("/b.values.@quat_wxyz").type_name(), "quaternion");
        assert_eq!(
            checked("/b.quad.@quat_xyzw.@rpy").type_name(),
            "roll, pitch and yaw"
        );
        assert_eq!(
            checked("/b.quad.@quat_xyzw.@rpy.@quat.w").type_name(),
            "number"
        );
        assert_eq!(
            checked("/b.stats.pages.@derivative.@abs").type_name(),
            "number"
        );
        assert_eq!(checked("/b.readers.@timedelta").type_name(), "number");
    }

    #[test]
    fn check_should_say_what_a_function_needs() {
        let e = error("/b.name.@abs");
        assert_eq!(e.span, 7..12);
        assert_eq!(e.message, "@abs needs a number; `/b.name` is string");
        assert!(
            error("/b.stats.@length")
                .message
                .contains("@length needs an array")
        );
        assert!(
            error("/b.stats.@norm")
                .message
                .contains("@norm needs a vector")
        );
        assert!(
            error("/b.stats.where.@rpy")
                .message
                .contains("@rpy needs a quaternion")
        );
        assert!(
            error("/b.stats.@quat")
                .message
                .contains("@quat needs roll, pitch and yaw")
        );
        assert!(
            error("/b.readers.@quat_xyzw")
                .message
                .contains("an array of four numbers")
        );
        assert!(
            error("/b.name.@delta")
                .message
                .contains("@delta needs a number")
        );
    }

    #[test]
    fn check_should_refuse_a_field_an_euler_function_does_not_give() {
        let e = error("/b.quad.@quat_xyzw.@rpy.heading");
        assert!(
            e.message
                .contains("gives `roll`, `pitch` and `yaw`; there is no `heading`"),
            "{e}"
        );
        assert!(
            error("/b.quad.@quat_xyzw.v")
                .message
                .contains("`x`, `y`, `z` and `w`")
        );
        assert!(
            error("/b.stats.pages.@abs.x")
                .message
                .contains("gives a number")
        );
    }

    #[test]
    fn check_should_refuse_a_definition_with_no_types() {
        let empty = Definitions { types: Vec::new() };
        assert!(Path::parse("/a").unwrap().check(&empty).is_err());
    }

    #[test]
    fn fields_should_list_what_can_follow() {
        let names = |text: &str| -> Vec<String> {
            checked(text).fields().into_iter().map(|f| f.name).collect()
        };
        assert_eq!(names("/b.stats"), ["pages", "author", "where"]);
        assert_eq!(names("/b.stamp"), ["sec", "nsec"]);
        assert_eq!(names("/b.quad.@quat_xyzw.@yrp"), ["yaw", "roll", "pitch"]);
        assert!(names("/b.stats.pages").is_empty());
        assert_eq!(checked("/b").fields()[1].type_name, "pkg/Reader[]");
    }

    #[test]
    fn is_numeric_should_be_false_for_text_and_messages() {
        assert!(!checked("/b.name").is_numeric());
        assert!(!checked("/b.stats").is_numeric());
        assert!(!checked("/b.values").is_numeric());
    }

    #[test]
    fn edit_distance_should_count_insertions_deletions_and_substitutions() {
        assert_eq!(edit_distance("kitten", "sitting"), 3);
        assert_eq!(edit_distance("abc", ""), 3);
        assert_eq!(edit_distance("", "abc"), 3);
        assert_eq!(edit_distance("a", "ab"), 1);
        assert_eq!(edit_distance("ab", "a"), 1);
        assert_eq!(edit_distance("ab", "ba"), 2);
        assert_eq!(edit_distance("Pose", "pose"), 0);
    }

    #[test]
    fn norm_should_take_a_vector_with_other_fields_but_not_a_z_that_is_text() {
        let labelled = Definitions::parse(
            "pkg/V",
            "float64 x\nfloat64 y\nfloat64 z\nstring label\n",
            true,
        )
        .unwrap();
        assert!(Path::parse("/v.@norm").unwrap().check(&labelled).is_ok());
        let odd = Definitions::parse("pkg/V", "float64 x\nfloat64 y\nstring z\n", true).unwrap();
        let e = Path::parse("/v.@norm").unwrap().check(&odd).unwrap_err();
        assert!(e.message.contains("@norm needs a vector"), "{e}");
    }

    #[test]
    fn quat_arrays_should_need_numbers() {
        let words = Definitions::parse("pkg/W", "string[4] w\n", true).unwrap();
        let e = Path::parse("/w.w.@quat_xyzw")
            .unwrap()
            .check(&words)
            .unwrap_err();
        assert!(e.message.contains("an array of four numbers"), "{e}");
    }

    #[test]
    fn definitions_should_give_back_what_was_checked_against() {
        assert_eq!(checked("/b").definitions(), &definitions());
    }

    #[test]
    fn check_should_refuse_a_definition_naming_a_type_it_does_not_hold() {
        let mut broken = definitions();
        broken.types[1].fields[0].ty = FieldType::Message(99);
        let e = Path::parse("/b").unwrap().check(&broken).unwrap_err();
        assert_eq!(
            e.message,
            "`pkg/Stats` uses a type its definition does not hold"
        );
    }

    #[test]
    fn type_name_should_name_every_primitive_as_ros_writes_it() {
        use Primitive::*;
        let names: Vec<std::string::String> = [
            Bool, Int8, UInt8, Int16, UInt16, Int32, UInt32, Int64, UInt64, Float32, Float64,
            String, WString, Time, Duration,
        ]
        .into_iter()
        .map(|p| {
            type_name(
                &definitions(),
                Ty::Value(FieldType::Primitive(p), Repeat::Once),
            )
        })
        .collect();
        assert_eq!(
            names,
            [
                "bool", "int8", "uint8", "int16", "uint16", "int32", "uint32", "int64", "uint64",
                "float32", "float64", "string", "wstring", "time", "duration"
            ]
        );
    }

    #[test]
    fn fields_should_list_sec_and_nsec_of_a_duration() {
        let names: Vec<String> = checked("/b.took")
            .fields()
            .into_iter()
            .map(|f| f.name)
            .collect();
        assert_eq!(names, ["sec", "nsec"]);
    }

    #[test]
    fn check_should_not_loop_on_a_type_that_contains_itself() {
        let looped = Definitions::parse("pkg/T", "T again\nuint8 x\n", true).unwrap();
        let e = Path::parse("/t.nope").unwrap().check(&looped).unwrap_err();
        assert!(e.message.contains("its fields are `again` and `x`"), "{e}");
    }

    #[test]
    fn check_should_name_the_only_field_of_a_message_with_one() {
        let one = Definitions::parse("pkg/T", "uint8 x\n", true).unwrap();
        let e = Path::parse("/t.zzzzz").unwrap().check(&one).unwrap_err();
        assert!(e.message.ends_with("its fields are `x`"), "{e}");
    }

    #[test]
    fn list_should_join_names_in_plain_english() {
        assert_eq!(list(&[]), "");
        assert_eq!(list(&["a"]), "`a`");
        assert_eq!(list(&["a", "b", "c"]), "`a`, `b` and `c`");
    }

    const EMPTY: &str = "Empty nothing\n===\nMSG: pkg/Empty\n";

    #[test]
    fn check_should_say_when_a_message_has_no_fields() {
        let defs = Definitions::parse("pkg/T", EMPTY, true).unwrap();
        let e = Path::parse("/t.nothing.x")
            .unwrap()
            .check(&defs)
            .unwrap_err();
        assert!(
            e.message.ends_with("has no field `x`; it has no fields"),
            "{e}"
        );
    }

    #[test]
    fn check_should_refuse_a_filter_on_a_message_with_no_fields() {
        let defs = Definitions::parse("pkg/T", EMPTY, true).unwrap();
        let e = Path::parse("/t{nothing==1}")
            .unwrap()
            .check(&defs)
            .unwrap_err();
        assert_eq!(
            e.message,
            "a filter compares one value, and `nothing` (pkg/Empty) is not one"
        );
    }

    #[test]
    fn constant_fits_should_match_each_type_written_to_its_primitive() {
        use Primitive::*;
        let pairs = [
            ("byte", Int8),
            ("byte", UInt8),
            ("char", UInt8),
            ("uint8", UInt8),
            ("int8", Int8),
            ("int16", Int16),
            ("uint16", UInt16),
            ("int32", Int32),
            ("uint32", UInt32),
            ("int64", Int64),
            ("uint64", UInt64),
            ("float32", Float32),
            ("float64", Float64),
        ];
        for (written, field) in pairs {
            assert!(constant_fits(written, field), "{written} {field:?}");
        }
        assert!(!constant_fits("int8", UInt8));
        assert!(!constant_fits("string", String));
    }

    #[test]
    fn check_should_resolve_a_float_constant() {
        let defs = Definitions::parse("pkg/T", "float64 HALF=0.5\nfloat64 v\n", true).unwrap();
        let path = Path::parse("/t{v==HALF}").unwrap().check(&defs).unwrap();
        match &path.path().steps[0].item {
            Step::Filter(filter) => assert_eq!(filter.rhs, Rhs::Literal(Literal::Float(0.5))),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn closest_should_ignore_case_and_refuse_distant_names() {
        assert_eq!(closest("X", ["x", "y"].into_iter()), Some("x"));
        assert_eq!(
            closest("position", ["positon", "orientation"].into_iter()),
            Some("positon")
        );
        assert_eq!(closest("abc", ["xyz"].into_iter()), None);
    }
}
