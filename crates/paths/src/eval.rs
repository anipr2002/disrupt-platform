//! A path evaluated on a decoded message, and the rules evaluation and compiled readers
//! share: how indexes and slices count, how filters compare, how functions chain.
//!
//! A path gives a list of values, as Foxglove's evaluator does: one or none for a path
//! without a slice, any number for one with. Slices count both ends in (`[1:2]` is two
//! elements) and negative bounds from the end; a bound past the end stops at the end.
//! Filters compare like with like: numbers with numbers (whole numbers exactly, whatever
//! their width or sign), text with text, booleans with booleans. Anything else, a variable
//! that is not set, or an enum name no definition has resolved, matches nothing.

use std::cmp::Ordering;

use disrupt_decode::Value;

use crate::Variables;
use crate::function::Function;
use crate::syntax::{Bound, Filter, Literal, Op, Path, Rhs, Spanned, Step, Then};

pub(crate) fn evaluate(path: &Path, message: &Value, variables: &Variables) -> Vec<Value> {
    let mut out = Vec::new();
    select(message, &path.steps, variables, &mut |value| {
        if let Some(value) = apply_then(&path.then, value.clone(), variables) {
            out.push(value);
        }
    });
    out
}

fn select(
    value: &Value,
    steps: &[Spanned<Step>],
    variables: &Variables,
    out: &mut dyn FnMut(&Value),
) {
    let Some((step, rest)) = steps.split_first() else {
        out(value);
        return;
    };
    match &step.item {
        Step::Field(name) => {
            if let Some(field) = value.get(name) {
                select(field, rest, variables, out);
            }
        }
        Step::Index(bound) => {
            let Some(len) = length(value) else { return };
            if let Some(i) = index(bound, len, variables) {
                element(value, i, &mut |e| select(e, rest, variables, out));
            }
        }
        Step::Slice(start, end) => {
            let Some(len) = length(value) else { return };
            if let Some((first, last)) = range(start.as_ref(), end.as_ref(), len, variables) {
                for i in first..=last {
                    element(value, i, &mut |e| select(e, rest, variables, out));
                }
            }
        }
        Step::Filter(filter) => {
            if filter_matches(filter, value, variables) {
                select(value, rest, variables, out);
            }
        }
    }
}

fn length(value: &Value) -> Option<usize> {
    match value {
        Value::Array(items) => Some(items.len()),
        Value::Bytes(bytes) => Some(bytes.len()),
        _ => None,
    }
}

fn element(value: &Value, i: usize, f: &mut dyn FnMut(&Value)) {
    match value {
        Value::Array(items) => {
            if let Some(item) = items.get(i) {
                f(item);
            }
        }
        Value::Bytes(bytes) => {
            if let Some(byte) = bytes.get(i) {
                f(&Value::UInt(u64::from(*byte)));
            }
        }
        _ => {}
    }
}

/// A variable's value as an index: a whole number, or text that is one, as JavaScript's
/// `Number()` reads it.
fn whole(value: &Value) -> Option<i64> {
    match value {
        Value::Int(i) => Some(*i),
        Value::UInt(u) => i64::try_from(*u).ok(),
        // Beyond 2^53 a float no longer holds every whole number.
        Value::Float(f) if f.fract() == 0.0 && f.abs() <= 9_007_199_254_740_992.0 => {
            Some(*f as i64)
        }
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

fn bound_value(bound: &Bound, variables: &Variables) -> Option<i64> {
    match bound {
        Bound::Int(i) => Some(*i),
        Bound::Var(name) => variables.get(&**name).and_then(whole),
    }
}

/// Which element `[bound]` is in an array of `len`, if there is one.
pub(crate) fn index(bound: &Bound, len: usize, variables: &Variables) -> Option<usize> {
    let i = bound_value(bound, variables)?;
    let i = if i < 0 {
        i.checked_add(i64::try_from(len).ok()?)?
    } else {
        i
    };
    usize::try_from(i).ok().filter(|&i| i < len)
}

/// The first and last element `[start:end]` takes from an array of `len`, both in; `None`
/// when it takes none.
pub(crate) fn range(
    start: Option<&Bound>,
    end: Option<&Bound>,
    len: usize,
    variables: &Variables,
) -> Option<(usize, usize)> {
    let len_i = i64::try_from(len).ok()?;
    let from_end = |i: i64| if i < 0 { i.saturating_add(len_i) } else { i };
    let first = match start {
        Some(bound) => from_end(bound_value(bound, variables)?).max(0),
        None => 0,
    };
    let last = match end {
        Some(bound) => from_end(bound_value(bound, variables)?).min(len_i - 1),
        None => len_i - 1,
    };
    if len == 0 || first > last {
        return None;
    }
    Some((usize::try_from(first).ok()?, usize::try_from(last).ok()?))
}

/// One value as a filter sees it.
#[derive(Debug, Clone, Copy)]
enum Comparable<'a> {
    Int(i128),
    Float(f64),
    Text(&'a str),
    Bool(bool),
}

fn comparable(value: &Value) -> Option<Comparable<'_>> {
    match value {
        Value::Int(i) => Some(Comparable::Int(i128::from(*i))),
        Value::UInt(u) => Some(Comparable::Int(i128::from(*u))),
        Value::Float(f) => Some(Comparable::Float(*f)),
        Value::String(s) => Some(Comparable::Text(s)),
        Value::Bool(b) => Some(Comparable::Bool(*b)),
        _ => None,
    }
}

fn literal(literal: &Literal) -> Comparable<'_> {
    match literal {
        Literal::Int(i) => Comparable::Int(*i),
        Literal::Float(f) => Comparable::Float(*f),
        Literal::Text(s) => Comparable::Text(s),
        Literal::Bool(b) => Comparable::Bool(*b),
    }
}

/// How two values compare: `None` if they are unlike kinds, which a filter never matches;
/// `Some(None)` if they are numbers that do not order (NaN).
fn order(a: Comparable<'_>, b: Comparable<'_>) -> Option<Option<Ordering>> {
    Some(match (a, b) {
        (Comparable::Int(a), Comparable::Int(b)) => Some(a.cmp(&b)),
        (Comparable::Int(a), Comparable::Float(b)) => (a as f64).partial_cmp(&b),
        (Comparable::Float(a), Comparable::Int(b)) => a.partial_cmp(&(b as f64)),
        (Comparable::Float(a), Comparable::Float(b)) => a.partial_cmp(&b),
        (Comparable::Text(a), Comparable::Text(b)) => Some(a.cmp(b)),
        (Comparable::Bool(a), Comparable::Bool(b)) => Some(a.cmp(&b)),
        _ => return None,
    })
}

/// Whether `value op rhs` holds. Unordered numbers (NaN) are unequal to everything.
pub(crate) fn compare(value: &Value, op: Op, rhs: &Rhs, variables: &Variables) -> bool {
    let Some(left) = comparable(value) else {
        return false;
    };
    let right = match rhs {
        Rhs::Literal(l) => literal(l),
        Rhs::Var(name) => match variables.get(&**name).and_then(comparable) {
            Some(right) => right,
            None => return false,
        },
        Rhs::Enum(_) => return false,
    };
    let Some(ordering) = order(left, right) else {
        return false;
    };
    match op {
        Op::Eq => ordering == Some(Ordering::Equal),
        Op::Ne => ordering != Some(Ordering::Equal),
        Op::Lt => ordering == Some(Ordering::Less),
        Op::Le => matches!(ordering, Some(Ordering::Less | Ordering::Equal)),
        Op::Gt => ordering == Some(Ordering::Greater),
        Op::Ge => matches!(ordering, Some(Ordering::Greater | Ordering::Equal)),
    }
}

fn filter_matches(filter: &Filter, value: &Value, variables: &Variables) -> bool {
    let mut here = value;
    for (name, _) in &filter.fields {
        match here.get(name) {
            Some(field) => here = field,
            None => return false,
        }
    }
    compare(here, filter.op, &filter.rhs, variables)
}

/// The functions after a selection, applied to one value, up to a series function.
pub(crate) fn apply_then(
    then: &[Spanned<Then>],
    value: Value,
    variables: &Variables,
) -> Option<Value> {
    let mut value = value;
    for step in then {
        value = match &step.item {
            Then::Call(Function::Series(_)) => return Some(value),
            Then::Call(function) => function.apply(&value, variables)?,
            Then::Field(name) => match value {
                Value::Message(fields) => fields.into_iter().find(|(n, _)| **n == **name)?.1,
                _ => return None,
            },
        };
    }
    Some(value)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn vars(pairs: &[(&str, Value)]) -> Variables {
        pairs
            .iter()
            .map(|(n, v)| (n.to_string(), v.clone()))
            .collect()
    }

    fn eval(text: &str, value: &Value) -> Vec<Value> {
        Path::parse(text)
            .unwrap()
            .evaluate(value, &Variables::new())
    }

    fn message(pairs: &[(&str, Value)]) -> Value {
        Value::Message(
            pairs
                .iter()
                .map(|(n, v)| (Arc::from(*n), v.clone()))
                .collect(),
        )
    }

    fn ints(values: &[i64]) -> Value {
        Value::Array(values.iter().map(|i| Value::Int(*i)).collect())
    }

    #[test]
    fn index_should_count_from_the_end_when_negative() {
        let none = Variables::new();
        assert_eq!(index(&Bound::Int(-1), 4, &none), Some(3));
        assert_eq!(index(&Bound::Int(-4), 4, &none), Some(0));
        assert_eq!(index(&Bound::Int(-5), 4, &none), None);
        assert_eq!(index(&Bound::Int(4), 4, &none), None);
    }

    #[test]
    fn index_should_read_a_variable_as_a_whole_number() {
        let v = vars(&[
            ("i", Value::UInt(2)),
            ("f", Value::Float(1.0)),
            ("half", Value::Float(1.5)),
            ("text", Value::String(" 3 ".into())),
            ("bool", Value::Bool(true)),
        ]);
        let at = |name: &str| index(&Bound::Var(Arc::from(name)), 5, &v);
        assert_eq!(at("i"), Some(2));
        assert_eq!(at("f"), Some(1));
        assert_eq!(at("half"), None);
        assert_eq!(at("text"), Some(3));
        assert_eq!(at("bool"), None);
        assert_eq!(at("missing"), None);
    }

    #[test]
    fn index_should_take_a_float_variable_only_while_floats_hold_every_whole_number() {
        let two_53 = 9_007_199_254_740_992.0;
        assert_eq!(whole(&Value::Float(two_53)), Some(1 << 53));
        assert_eq!(whole(&Value::Float(-two_53)), Some(-(1 << 53)));
        assert_eq!(whole(&Value::Float(two_53 + 2.0)), None);
    }

    #[test]
    fn range_should_include_both_ends_and_stop_at_the_end() {
        let none = Variables::new();
        let r = |s: Option<i64>, e: Option<i64>, len| {
            range(
                s.map(Bound::Int).as_ref(),
                e.map(Bound::Int).as_ref(),
                len,
                &none,
            )
        };
        assert_eq!(r(Some(1), Some(2), 5), Some((1, 2)));
        assert_eq!(r(Some(-2), Some(-1), 5), Some((3, 4)));
        assert_eq!(r(None, None, 5), Some((0, 4)));
        assert_eq!(r(Some(3), Some(99), 5), Some((3, 4)));
        assert_eq!(r(Some(-99), Some(0), 5), Some((0, 0)));
        assert_eq!(r(Some(3), Some(2), 5), None);
        assert_eq!(r(None, None, 0), None);
    }

    #[test]
    fn range_should_take_nothing_when_a_variable_is_not_set() {
        let missing = Bound::Var(Arc::from("missing"));
        assert_eq!(range(Some(&missing), None, 5, &Variables::new()), None);
    }

    #[test]
    fn element_should_give_nothing_past_the_end_or_for_what_is_not_an_array() {
        let mut seen = Vec::new();
        for value in [ints(&[1]), Value::Bytes(vec![1]), Value::Int(1)] {
            element(&value, 5, &mut |e| seen.push(e.clone()));
        }
        element(&Value::Int(1), 0, &mut |e| seen.push(e.clone()));
        assert!(seen.is_empty(), "{seen:?}");
    }

    #[test]
    fn compare_should_take_whole_numbers_exactly_across_widths() {
        let big = Value::UInt(u64::MAX);
        let rhs = Rhs::Literal(Literal::Int(i128::from(u64::MAX)));
        assert!(compare(&big, Op::Eq, &rhs, &Variables::new()));
        let one_less = Rhs::Literal(Literal::Int(i128::from(u64::MAX) - 1));
        assert!(compare(&big, Op::Gt, &one_less, &Variables::new()));
    }

    #[test]
    fn compare_should_mix_integers_and_floats() {
        let none = Variables::new();
        assert!(compare(
            &Value::Int(2),
            Op::Lt,
            &Rhs::Literal(Literal::Float(2.5)),
            &none
        ));
        assert!(compare(
            &Value::Float(2.0),
            Op::Eq,
            &Rhs::Literal(Literal::Int(2)),
            &none
        ));
    }

    #[test]
    fn compare_should_apply_each_operator() {
        let none = Variables::new();
        let two = Rhs::Literal(Literal::Int(2));
        let results: Vec<bool> = [Op::Eq, Op::Ne, Op::Lt, Op::Le, Op::Gt, Op::Ge]
            .into_iter()
            .map(|op| compare(&Value::Int(1), op, &two, &none))
            .collect();
        assert_eq!(results, [false, true, true, true, false, false]);
    }

    #[test]
    fn compare_should_order_text_and_booleans() {
        let none = Variables::new();
        let b = Rhs::Literal(Literal::Text(Arc::from("b")));
        assert!(compare(&Value::String("a".into()), Op::Lt, &b, &none));
        let t = Rhs::Literal(Literal::Bool(true));
        assert!(compare(&Value::Bool(false), Op::Lt, &t, &none));
        assert!(compare(&Value::Bool(true), Op::Eq, &t, &none));
    }

    #[test]
    fn compare_should_never_match_unlike_kinds_even_with_not_equal() {
        let none = Variables::new();
        let text = Rhs::Literal(Literal::Text(Arc::from("1")));
        assert!(!compare(&Value::Int(1), Op::Eq, &text, &none));
        assert!(!compare(&Value::Int(1), Op::Ne, &text, &none));
        assert!(!compare(
            &Value::Bool(true),
            Op::Eq,
            &Rhs::Literal(Literal::Int(1)),
            &none
        ));
        assert!(!compare(
            &ints(&[1]),
            Op::Eq,
            &Rhs::Literal(Literal::Int(1)),
            &none
        ));
    }

    #[test]
    fn compare_should_take_nan_as_unequal_to_everything() {
        let none = Variables::new();
        let nan = Value::Float(f64::NAN);
        let rhs = Rhs::Literal(Literal::Float(f64::NAN));
        assert!(!compare(&nan, Op::Eq, &rhs, &none));
        assert!(compare(&nan, Op::Ne, &rhs, &none));
        assert!(!compare(&nan, Op::Le, &rhs, &none));
    }

    #[test]
    fn compare_should_read_variables_and_match_nothing_when_unset() {
        let v = vars(&[("id", Value::Int(1))]);
        let rhs = Rhs::Var(Arc::from("id"));
        assert!(compare(&Value::UInt(1), Op::Eq, &rhs, &v));
        let unset = Rhs::Var(Arc::from("nope"));
        assert!(!compare(&Value::UInt(1), Op::Ne, &unset, &v));
    }

    #[test]
    fn compare_should_match_nothing_for_an_unresolved_enum() {
        let rhs = Rhs::Enum(Arc::from("MOVING"));
        assert!(!compare(&Value::UInt(2), Op::Ne, &rhs, &Variables::new()));
    }

    #[test]
    fn evaluate_should_index_and_slice_bytes_as_numbers() {
        let m = message(&[("data", Value::Bytes(vec![7, 8, 9]))]);
        assert_eq!(eval("/t.data[-1]", &m), [Value::UInt(9)]);
        assert_eq!(eval("/t.data[0:1]", &m), [Value::UInt(7), Value::UInt(8)]);
    }

    #[test]
    fn evaluate_should_give_nothing_for_a_missing_field_or_an_index_on_a_non_array() {
        let m = message(&[("a", Value::Int(1))]);
        assert!(eval("/t.b", &m).is_empty());
        assert!(eval("/t.a[0]", &m).is_empty());
        assert!(eval("/t.a[:]", &m).is_empty());
        assert!(eval("/t.a.b", &m).is_empty());
    }

    #[test]
    fn evaluate_should_give_nothing_when_a_filter_field_is_missing() {
        let m = message(&[("a", Value::Int(1))]);
        assert!(eval("/t{b==1}", &m).is_empty());
    }

    #[test]
    fn evaluate_should_flatten_slices_of_slices() {
        let inner = |a: i64, b: i64| message(&[("v", ints(&[a, b]))]);
        let m = message(&[("items", Value::Array(vec![inner(1, 2), inner(3, 4)]))]);
        assert_eq!(
            eval("/t.items[:].v[:]", &m),
            [1, 2, 3, 4].map(Value::Int).to_vec()
        );
    }

    #[test]
    fn evaluate_should_apply_functions_to_each_value_a_slice_selects() {
        let m = message(&[("v", ints(&[-1, 2, -3]))]);
        assert_eq!(
            eval("/t.v[:].@abs", &m),
            [1.0, 2.0, 3.0].map(Value::Float).to_vec()
        );
    }

    #[test]
    fn evaluate_should_drop_a_value_a_function_cannot_take() {
        let m = message(&[("s", Value::String("x".into()))]);
        assert!(eval("/t.s.@abs", &m).is_empty());
    }

    #[test]
    fn evaluate_should_stop_before_a_series_function() {
        let m = message(&[("v", Value::Int(-3))]);
        assert_eq!(eval("/t.v.@abs.@delta.@negative", &m), [Value::Float(3.0)]);
    }

    #[test]
    fn evaluate_should_give_nothing_for_a_field_of_a_number() {
        let m = message(&[("v", Value::Int(-3))]);
        assert!(eval("/t.v.@abs.x", &m).is_empty());
    }
}
