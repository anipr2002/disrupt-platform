//! Where values sit in a message's bytes, worked out from its definition once.
//!
//! ROS 1 packs values one after another. CDR aligns each primitive to its own size,
//! counted from the end of its 4-byte header, up to 8 bytes in XCDR1 and 4 in XCDR2; a
//! nested message has no alignment of its own. So in CDR how many bytes a run of
//! fixed-size fields takes depends on where it starts, modulo 8. A [`Table`] holds the
//! answer for each of the eight starting points; tables compose, so a run of fields of
//! any length, nested messages and fixed arrays included, becomes one table, and moving
//! past it at run time is one lookup and one addition. Everything else (strings and
//! sequences) is walked: a length is read and that many bytes passed over.

use std::array;

use disrupt_decode::{Definitions, FieldType, Primitive, Repeat};

/// Messages nested more than this many levels below where a read or a move past one
/// begins are taken to be a definition that refers to itself.
pub(crate) const DEEPEST: usize = 64;

/// How an encoding lays values out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Rules {
    /// The largest alignment: 1 in ROS 1, which packs, 8 in XCDR1, 4 in XCDR2.
    pub(crate) cap: usize,
    /// CDR gives an empty message one byte, so that it is something in DDS.
    pub(crate) cdr: bool,
}

impl Rules {
    pub(crate) const ROS1: Rules = Rules { cap: 1, cdr: false };
    pub(crate) const XCDR1: Rules = Rules { cap: 8, cdr: true };
    pub(crate) const XCDR2: Rules = Rules { cap: 4, cdr: true };

    /// Where alignment is counted from.
    pub(crate) fn base(self) -> usize {
        if self.cdr { 4 } else { 0 }
    }
}

/// The padding that brings a position at `phase` to a multiple of `align`.
///
/// Alignments are powers of two (1, 2, 4 or 8), so this is a mask, not a division: it is
/// on the path of every value a reader reads.
pub(crate) fn pad(phase: usize, align: usize) -> usize {
    debug_assert!(align.is_power_of_two(), "alignment {align}");
    phase.wrapping_neg() & (align - 1)
}

/// The bytes a run of fixed-size values takes, padding included, for each place it can
/// start: the position counted from the end of CDR's header, modulo 8.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Table(pub(crate) [usize; 8]);

impl Table {
    /// Nothing at all.
    pub(crate) const NONE: Table = Table([0; 8]);

    /// One value of `size` bytes aligned to `align`.
    pub(crate) fn value(align: usize, size: usize) -> Table {
        Table(array::from_fn(|phase| pad(phase, align) + size))
    }

    /// This run, then `next` from wherever this one ends.
    pub(crate) fn then(self, next: Table) -> Table {
        Table(array::from_fn(|phase| {
            let first = self.0[phase];
            first.saturating_add(next.0[(phase + first % 8) % 8])
        }))
    }

    /// This run `n` times over, by repeated squaring so that a fixed array of a million
    /// elements costs twenty compositions.
    pub(crate) fn times(self, mut n: usize) -> Table {
        let mut result = Table::NONE;
        let mut power = self;
        while n > 0 {
            if n & 1 == 1 {
                result = result.then(power);
            }
            power = power.then(power);
            n >>= 1;
        }
        result
    }

    /// The bytes the run takes from `phase`.
    pub(crate) fn at(&self, phase: usize) -> usize {
        self.0[phase % 8]
    }
}

/// The natural alignment and the size of a primitive that has a fixed size. A ROS 1 time
/// or duration is two 32-bit values.
pub(crate) fn primitive_layout(p: Primitive) -> Option<(usize, usize)> {
    match p {
        Primitive::Bool | Primitive::Int8 | Primitive::UInt8 => Some((1, 1)),
        Primitive::Int16 | Primitive::UInt16 => Some((2, 2)),
        Primitive::Int32 | Primitive::UInt32 | Primitive::Float32 => Some((4, 4)),
        Primitive::Int64 | Primitive::UInt64 | Primitive::Float64 => Some((8, 8)),
        Primitive::Time | Primitive::Duration => Some((4, 8)),
        Primitive::String | Primitive::WString => None,
    }
}

/// How to move past one element of an array.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ElemKind {
    /// A fixed-size primitive: every element after the first is already aligned, so `k`
    /// of them are one alignment and `k × size` bytes.
    Primitive {
        align: usize,
        size: usize,
    },
    /// A message of fixed size, whose length still depends on where it starts.
    Fixed(Table),
    String,
    WString,
    /// A message whose size varies, walked field by field.
    Message(usize),
}

/// An array's element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Elem {
    pub(crate) kind: ElemKind,
    /// The fewest bytes one can take, to refuse a count the message cannot hold before
    /// walking it.
    pub(crate) min_size: usize,
}

/// How many elements an array has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Count {
    Fixed(usize),
    /// A 32-bit count written before the elements.
    Read,
}

impl Count {
    pub(crate) fn of(repeat: Repeat) -> Count {
        match repeat {
            Repeat::Fixed(n) => Count::Fixed(n),
            Repeat::Once | Repeat::Sequence => Count::Read,
        }
    }
}

/// One move past part of a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Skip {
    /// Fixed-size values: one lookup.
    Fixed(Table),
    String,
    /// A wide string, whose layout nothing here reads yet.
    WString,
    /// An array whose size varies: a count, or elements whose size varies, or both.
    Many {
        count: Count,
        elem: Elem,
    },
    /// A message whose size varies.
    Message(usize),
}

/// Adds a move, merging it into the one before when both are fixed.
pub(crate) fn push_skip(skips: &mut Vec<Skip>, skip: Skip) {
    if let (Some(Skip::Fixed(before)), Skip::Fixed(table)) = (skips.last_mut(), &skip) {
        *before = before.then(*table);
    } else {
        skips.push(skip);
    }
}

/// The layout of every type in a definition, for one encoding.
#[derive(Debug, Clone)]
pub(crate) struct Layouts {
    pub(crate) rules: Rules,
    /// Each message type's table, if it has a fixed size.
    tables: Vec<Option<Table>>,
    /// How to move past a message of each type.
    pub(crate) skips: Vec<Vec<Skip>>,
    min_sizes: Vec<usize>,
}

impl Layouts {
    pub(crate) fn new(definitions: &Definitions, rules: Rules) -> Self {
        let count = definitions.types.len();
        let mut tables = vec![None; count];
        let mut sizes = vec![None; count];
        for m in 0..count {
            table(definitions, rules, m, 0, &mut tables);
            min_size(definitions, rules, m, 0, &mut sizes);
        }
        let mut layouts = Layouts {
            rules,
            tables: tables.into_iter().map(Option::flatten).collect(),
            skips: Vec::new(),
            min_sizes: sizes.into_iter().map(|s| s.unwrap_or(0)).collect(),
        };
        layouts.skips = definitions
            .types
            .iter()
            .map(|ty| {
                let mut skips = Vec::new();
                for field in &ty.fields {
                    layouts.push_field(&mut skips, field.ty, field.repeat);
                }
                skips
            })
            .collect();
        layouts
    }

    fn primitive_table(&self, p: Primitive) -> Option<Table> {
        primitive_layout(p).map(|(align, size)| Table::value(align.min(self.rules.cap), size))
    }

    /// The table of a field, if it has a fixed size.
    pub(crate) fn field_table(&self, ty: FieldType, repeat: Repeat) -> Option<Table> {
        let one = match ty {
            FieldType::Primitive(p) => self.primitive_table(p)?,
            FieldType::Message(m) => (*self.tables.get(m)?)?,
        };
        match repeat {
            Repeat::Once => Some(one),
            Repeat::Fixed(n) => Some(one.times(n)),
            Repeat::Sequence => None,
        }
    }

    /// Adds the move past one field.
    pub(crate) fn push_field(&self, skips: &mut Vec<Skip>, ty: FieldType, repeat: Repeat) {
        if let Some(table) = self.field_table(ty, repeat) {
            push_skip(skips, Skip::Fixed(table));
            return;
        }
        let skip = match (ty, repeat) {
            (_, Repeat::Fixed(_) | Repeat::Sequence) => Skip::Many {
                count: Count::of(repeat),
                elem: self.elem(ty),
            },
            (FieldType::Primitive(Primitive::WString), Repeat::Once) => Skip::WString,
            // The only other primitive without a fixed size.
            (FieldType::Primitive(_), Repeat::Once) => Skip::String,
            (FieldType::Message(m), Repeat::Once) => Skip::Message(m),
        };
        skips.push(skip);
    }

    pub(crate) fn elem(&self, ty: FieldType) -> Elem {
        match ty {
            FieldType::Primitive(p) => match (primitive_layout(p), p) {
                (Some((align, size)), _) => Elem {
                    kind: ElemKind::Primitive { align, size },
                    min_size: size,
                },
                (None, Primitive::WString) => Elem {
                    kind: ElemKind::WString,
                    min_size: 4,
                },
                (None, _) => Elem {
                    kind: ElemKind::String,
                    min_size: 4,
                },
            },
            FieldType::Message(m) => {
                let min_size = self.min_sizes.get(m).copied().unwrap_or(0);
                let kind = match self.tables.get(m).copied().flatten() {
                    Some(table) => ElemKind::Fixed(table),
                    None => ElemKind::Message(m),
                };
                Elem { kind, min_size }
            }
        }
    }
}

/// A message type's table, if its size is fixed, kept in `memo` once known.
fn table(
    definitions: &Definitions,
    rules: Rules,
    m: usize,
    depth: usize,
    memo: &mut Vec<Option<Option<Table>>>,
) -> Option<Table> {
    if depth > DEEPEST {
        return None;
    }
    if let Some(known) = memo.get(m).copied().flatten() {
        return known;
    }
    let ty = definitions.types.get(m)?;
    let found = if ty.fields.is_empty() {
        Some(if rules.cdr {
            Table::value(1, 1)
        } else {
            Table::NONE
        })
    } else {
        ty.fields.iter().try_fold(Table::NONE, |run, field| {
            let one = match field.ty {
                FieldType::Primitive(p) => {
                    let (align, size) = primitive_layout(p)?;
                    Table::value(align.min(rules.cap), size)
                }
                FieldType::Message(sub) => table(definitions, rules, sub, depth + 1, memo)?,
            };
            let field_table = match field.repeat {
                Repeat::Once => one,
                Repeat::Fixed(n) => one.times(n),
                Repeat::Sequence => return None,
            };
            Some(run.then(field_table))
        })
    };
    memo[m] = Some(found);
    found
}

/// The fewest bytes a message type can take, before alignment.
fn min_size(
    definitions: &Definitions,
    rules: Rules,
    m: usize,
    depth: usize,
    memo: &mut Vec<Option<usize>>,
) -> usize {
    if depth > DEEPEST {
        return 0;
    }
    if let Some(known) = memo.get(m).copied().flatten() {
        return known;
    }
    let Some(ty) = definitions.types.get(m) else {
        return 0;
    };
    let size = if ty.fields.is_empty() {
        usize::from(rules.cdr)
    } else {
        ty.fields
            .iter()
            .map(|field| {
                let one = match field.ty {
                    FieldType::Primitive(p) => primitive_layout(p).map_or(4, |(_, size)| size),
                    FieldType::Message(sub) => min_size(definitions, rules, sub, depth + 1, memo),
                };
                match field.repeat {
                    Repeat::Once => one,
                    Repeat::Fixed(n) => one.saturating_mul(n),
                    Repeat::Sequence => 4,
                }
            })
            .fold(0, usize::saturating_add)
    };
    memo[m] = Some(size);
    size
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layouts(text: &str, rules: Rules) -> (Definitions, Layouts) {
        let definitions = Definitions::parse("pkg/T", text, true).unwrap();
        let layouts = Layouts::new(&definitions, rules);
        (definitions, layouts)
    }

    #[test]
    fn pad_should_bring_a_position_to_a_multiple_of_the_alignment() {
        let pads: Vec<usize> = (0..10).map(|phase| pad(phase, 4)).collect();
        assert_eq!(pads, [0, 3, 2, 1, 0, 3, 2, 1, 0, 3]);
        assert_eq!(pad(13, 1), 0);
        assert_eq!(pad(13, 8), 3);
    }

    #[test]
    fn table_should_pad_a_value_to_its_alignment_from_each_start() {
        assert_eq!(Table::value(8, 8).0, [8, 15, 14, 13, 12, 11, 10, 9]);
        assert_eq!(Table::value(4, 4).0, [4, 7, 6, 5, 4, 7, 6, 5]);
        assert_eq!(Table::value(1, 1).0, [1; 8]);
    }

    #[test]
    fn then_should_start_the_second_run_where_the_first_ends() {
        // A byte, then a double: from 0 the double waits for 8.
        let run = Table::value(1, 1).then(Table::value(8, 8));
        assert_eq!(run.at(0), 16);
        assert_eq!(run.at(7), 9);
    }

    #[test]
    fn times_should_equal_composing_one_by_one() {
        let element = Table::value(1, 1).then(Table::value(8, 8));
        let mut by_hand = Table::NONE;
        for _ in 0..13 {
            by_hand = by_hand.then(element);
        }
        assert_eq!(element.times(13), by_hand);
        assert_eq!(element.times(0), Table::NONE);
    }

    #[test]
    fn times_should_saturate_rather_than_overflow() {
        let huge = Table::value(8, 8).times(usize::MAX);
        assert!(huge.0.iter().all(|&n| n > 1 << 40));
    }

    #[test]
    fn layouts_should_give_a_fixed_message_one_table() {
        let (_, l) = layouts("uint8 a\nfloat64 b\n", Rules::XCDR1);
        assert_eq!(
            l.skips[0],
            [Skip::Fixed(Table::value(1, 1).then(Table::value(8, 8)))]
        );
        let (_, l) = layouts("uint8 a\nfloat64 b\n", Rules::ROS1);
        assert_eq!(l.skips[0], [Skip::Fixed(Table([9; 8]))]);
    }

    #[test]
    fn layouts_should_cap_alignment_at_four_in_xcdr2() {
        let (_, l) = layouts("uint32 a\nfloat64 b\n", Rules::XCDR2);
        assert_eq!(
            l.skips[0],
            [Skip::Fixed(Table([12, 15, 14, 13, 12, 15, 14, 13]))]
        );
    }

    #[test]
    fn layouts_should_walk_strings_and_merge_the_fixed_runs_around_them() {
        let (_, l) = layouts(
            "uint32 a\nuint32 b\nstring s\nuint8 c\nuint8 d\n",
            Rules::ROS1,
        );
        assert_eq!(
            l.skips[0],
            [
                Skip::Fixed(Table([8; 8])),
                Skip::String,
                Skip::Fixed(Table([2; 8]))
            ]
        );
    }

    #[test]
    fn layouts_should_take_fixed_arrays_of_fixed_values_as_one_table() {
        let (_, l) = layouts("float64[3] v\n", Rules::ROS1);
        assert_eq!(l.skips[0], [Skip::Fixed(Table([24; 8]))]);
    }

    #[test]
    fn layouts_should_walk_sequences_and_arrays_of_strings() {
        let (_, l) = layouts("float64[] v\nstring[2] s\n", Rules::ROS1);
        assert_eq!(
            l.skips[0],
            [
                Skip::Many {
                    count: Count::Read,
                    elem: Elem {
                        kind: ElemKind::Primitive { align: 8, size: 8 },
                        min_size: 8
                    }
                },
                Skip::Many {
                    count: Count::Fixed(2),
                    elem: Elem {
                        kind: ElemKind::String,
                        min_size: 4
                    }
                },
            ]
        );
    }

    #[test]
    fn layouts_should_walk_a_nested_message_whose_size_varies() {
        let text = "Inner a\nInner[] b\nwstring w\n===\nMSG: pkg/Inner\nstring s\n";
        let (_, l) = layouts(text, Rules::ROS1);
        assert_eq!(l.skips[0][0], Skip::Message(1));
        assert!(matches!(
            &l.skips[0][1],
            Skip::Many {
                count: Count::Read,
                elem: Elem {
                    kind: ElemKind::Message(1),
                    min_size: 4
                }
            }
        ));
        assert_eq!(l.skips[0][2], Skip::WString);
    }

    #[test]
    fn layouts_should_give_an_empty_message_one_byte_in_cdr_only() {
        let text = "Empty e\n===\nMSG: pkg/Empty\n";
        let (_, cdr) = layouts(text, Rules::XCDR1);
        assert_eq!(cdr.skips[0], [Skip::Fixed(Table([1; 8]))]);
        let (_, ros1) = layouts(text, Rules::ROS1);
        assert_eq!(ros1.skips[0], [Skip::Fixed(Table::NONE)]);
        assert_eq!(ros1.elem(FieldType::Message(1)).min_size, 0);
        assert_eq!(cdr.elem(FieldType::Message(1)).min_size, 1);
    }

    #[test]
    fn elem_should_know_a_fixed_message_by_its_table() {
        let text = "Point[] p\n===\nMSG: pkg/Point\nfloat64 x\nfloat64 y\n";
        let (_, l) = layouts(text, Rules::XCDR1);
        assert_eq!(
            l.elem(FieldType::Message(1)),
            Elem {
                kind: ElemKind::Fixed(Table::value(8, 8).then(Table::value(8, 8))),
                min_size: 16
            }
        );
    }

    #[test]
    fn layouts_should_take_a_ros1_time_as_eight_bytes() {
        let (_, l) = layouts("time t\nduration d\n", Rules::ROS1);
        assert_eq!(l.skips[0], [Skip::Fixed(Table([16; 8]))]);
    }

    #[test]
    fn layouts_should_take_a_type_the_definition_does_not_hold_as_unknown() {
        let mut definitions =
            Definitions::parse("pkg/T", "Inner a\n===\nMSG: pkg/Inner\nuint8 x\n", true).unwrap();
        definitions.types[0].fields[0].ty = FieldType::Message(9);
        let l = Layouts::new(&definitions, Rules::ROS1);
        assert_eq!(l.elem(FieldType::Message(9)).min_size, 0);
        let mut memo = vec![None; 2];
        assert_eq!(
            min_size(&definitions, Rules::ROS1, 9, 0, &mut vec![None; 10]),
            0
        );
        assert_eq!(table(&definitions, Rules::ROS1, 9, 0, &mut memo), None);
    }

    /// A type `levels` messages deep, each holding only the next, the deepest one byte.
    fn fixed_chain(levels: usize) -> Definitions {
        let mut text = String::from("L1 next\n");
        for level in 1..=levels {
            text.push_str(&format!("===\nMSG: pkg/L{level}\n"));
            if level < levels {
                text.push_str(&format!("L{} next\n", level + 1));
            } else {
                text.push_str("uint8 v\n");
            }
        }
        Definitions::parse("pkg/T", &text, true).unwrap()
    }

    #[test]
    fn layouts_should_size_a_message_nested_as_deep_as_allowed_and_no_deeper() {
        let deepest = Layouts::new(&fixed_chain(DEEPEST), Rules::ROS1);
        assert_eq!(deepest.skips[0], [Skip::Fixed(Table([1; 8]))]);
        assert_eq!(deepest.elem(FieldType::Message(0)).min_size, 1);
        let deeper = Layouts::new(&fixed_chain(DEEPEST + 1), Rules::ROS1);
        assert_eq!(deeper.skips[0], [Skip::Message(1)]);
        assert_eq!(deeper.elem(FieldType::Message(0)).min_size, 0);
    }

    #[test]
    fn layouts_should_not_loop_on_a_definition_that_contains_itself() {
        let text = "pkg/T[2] again\n";
        let (_, l) = layouts(text, Rules::ROS1);
        assert!(matches!(l.skips[0][0], Skip::Many { .. }));
    }
}
