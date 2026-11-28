//! Compiled readers: from a message's bytes to what a path selects, without decoding the
//! rest of the message.
//!
//! A checked path becomes a [`Plan`] per layout (ROS 1; CDR in XCDR1 and in XCDR2, picked
//! by each message's header). The plan moves over the fields before the one wanted, using
//! [`crate::layout`]'s tables where sizes are fixed and walking where they are not, and
//! decodes only what the path ends on. Everything before the first string or sequence
//! sits at a known offset, so a path into a message with no variable-size field before
//! its target is a single read at a constant offset ([`Reader::offset`]).
//!
//! The values match [`disrupt_decode::Decoder`]'s exactly, so a compiled reader and an
//! evaluation of the decoded message agree; the tests hold them to it on every captured
//! message.

use std::sync::Arc;

use disrupt_decode::{Definitions, FieldType, Primitive, Repeat, Value};

use crate::Variables;
use crate::check::{Checked, Resolved};
use crate::eval;
use crate::layout::{
    Count, DEEPEST, Elem, ElemKind, Layouts, Rules, Skip, pad, primitive_layout, push_skip,
};
use crate::syntax::{Bound, Op, Rhs, Spanned, Then};

/// A sequence of things that take no bytes (empty ROS 1 messages) may not claim more than
/// this many, so a corrupt count cannot make a reader spin. The decoder's limit.
const MOST_EMPTY_ELEMENTS: usize = 1 << 20;

/// How a channel's messages are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    /// ROS 1, packed.
    Ros1,
    /// CDR, as ROS 2 writes it; the header of each message says which version and byte
    /// order.
    Cdr,
}

impl Encoding {
    /// The encoding a channel names (`ros1`, `cdr`), if a reader can be compiled for it.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "ros1" => Some(Encoding::Ros1),
            "cdr" => Some(Encoding::Cdr),
            _ => None,
        }
    }
}

/// Why a message's bytes could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReadError {
    /// The message ended before what the path needed.
    #[error("the message ends at byte {len}, but {needed} bytes were needed from byte {at}")]
    TooShort {
        /// Where the bytes were needed from.
        at: usize,
        /// How many.
        needed: usize,
        /// The message's length.
        len: usize,
    },
    /// The CDR header names a representation ROS 2 does not write.
    #[error(
        "CDR representation {0:#04x} cannot be read (parameter lists and delimited types are not ROS 2's)"
    )]
    Representation(u8),
    /// A wide string is in the way, which nothing here reads yet.
    #[error("a wide string comes before what the path reads, and wide strings cannot be read yet")]
    WideString,
    /// Messages nested deeper than any real definition does.
    #[error("the definition nests messages more than {DEEPEST} deep")]
    TooDeep,
}

/// What a value at the end of a selection is read as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shape {
    Primitive(Primitive),
    /// `sec` of a ROS 1 time (unsigned) or duration (signed), as the decoder gives it.
    Sec {
        duration: bool,
    },
    Nsec,
    /// A message or an array, decoded whole.
    Whole(FieldType, Repeat),
}

/// What a compiled reader does from where it is in a message's bytes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Plan {
    /// Read the value here.
    Emit(Shape),
    /// Go to this byte of the message, then go on.
    At(usize, Box<Plan>),
    /// Move past these, then go on.
    Seek(Vec<Skip>, Box<Plan>),
    /// One element of the array here.
    Index {
        count: Count,
        elem: Elem,
        bound: Bound,
        then: Box<Plan>,
    },
    /// A range of elements of the array here.
    Slice {
        count: Count,
        elem: Elem,
        start: Option<Bound>,
        end: Option<Bound>,
        then: Box<Plan>,
    },
    /// Read `test` from here, and go on from here only if it compares true.
    Filter {
        test: Box<Plan>,
        op: Op,
        rhs: Rhs,
        then: Box<Plan>,
    },
}

/// Where a plan being built has got to.
#[derive(Debug, Clone, Copy)]
enum Here {
    Value(FieldType, Repeat),
    Time { duration: bool, nsec: bool },
}

struct Builder<'a> {
    definitions: &'a Definitions,
    layouts: &'a Layouts,
}

fn seek(skips: Vec<Skip>, then: Plan) -> Plan {
    if skips.is_empty() {
        then
    } else {
        Plan::Seek(skips, Box::new(then))
    }
}

impl Builder<'_> {
    /// The plan for a whole message, with everything before the first move whose size
    /// varies folded into one offset.
    fn root(&self, steps: &[Resolved]) -> Plan {
        let base = self.layouts.rules.base();
        let plan = self.plan(steps, Here::Value(FieldType::Message(0), Repeat::Once));
        let (offset, rest) = match plan {
            Plan::Seek(mut skips, then) => match skips.first() {
                Some(Skip::Fixed(table)) => {
                    let offset = table.at(0);
                    skips.remove(0);
                    (offset, seek(skips, *then))
                }
                _ => (0, Plan::Seek(skips, then)),
            },
            other => (0, other),
        };
        Plan::At(base.saturating_add(offset), Box::new(rest))
    }

    fn plan(&self, steps: &[Resolved], start: Here) -> Plan {
        let mut skips = Vec::new();
        let mut here = start;
        for (i, step) in steps.iter().enumerate() {
            let rest = &steps[i + 1..];
            match step {
                Resolved::Field { message, index } => {
                    let fields = &self.definitions.types[*message].fields;
                    for field in &fields[..*index] {
                        self.layouts.push_field(&mut skips, field.ty, field.repeat);
                    }
                    let field = &fields[*index];
                    here = Here::Value(field.ty, field.repeat);
                }
                Resolved::TimePart { duration, nsec } => {
                    if *nsec {
                        let sec = self
                            .layouts
                            .field_table(FieldType::Primitive(Primitive::UInt32), Repeat::Once);
                        if let Some(sec) = sec {
                            push_skip(&mut skips, Skip::Fixed(sec));
                        }
                    }
                    here = Here::Time {
                        duration: *duration,
                        nsec: *nsec,
                    };
                }
                Resolved::Index {
                    bound,
                    elem,
                    repeat,
                } => {
                    let then = self.plan(rest, Here::Value(*elem, Repeat::Once));
                    return seek(
                        skips,
                        Plan::Index {
                            count: Count::of(*repeat),
                            elem: self.layouts.elem(*elem),
                            bound: bound.clone(),
                            then: Box::new(then),
                        },
                    );
                }
                Resolved::Slice {
                    start,
                    end,
                    elem,
                    repeat,
                } => {
                    let then = self.plan(rest, Here::Value(*elem, Repeat::Once));
                    return seek(
                        skips,
                        Plan::Slice {
                            count: Count::of(*repeat),
                            elem: self.layouts.elem(*elem),
                            start: start.clone(),
                            end: end.clone(),
                            then: Box::new(then),
                        },
                    );
                }
                Resolved::Filter { fields, op, rhs } => {
                    let test = self.plan(fields, here);
                    let then = self.plan(rest, here);
                    return seek(
                        skips,
                        Plan::Filter {
                            test: Box::new(test),
                            op: *op,
                            rhs: rhs.clone(),
                            then: Box::new(then),
                        },
                    );
                }
            }
        }
        let shape = match here {
            Here::Time {
                duration,
                nsec: false,
            } => Shape::Sec { duration },
            Here::Time { nsec: true, .. } => Shape::Nsec,
            Here::Value(FieldType::Primitive(p), Repeat::Once) => Shape::Primitive(p),
            Here::Value(ty, repeat) => Shape::Whole(ty, repeat),
        };
        seek(skips, Plan::Emit(shape))
    }
}

#[derive(Debug, Clone)]
struct Program {
    layouts: Layouts,
    plan: Plan,
}

#[derive(Debug, Clone)]
enum Programs {
    Ros1(Box<Program>),
    Cdr {
        xcdr1: Box<Program>,
        xcdr2: Box<Program>,
    },
}

/// The names of a ROS 1 time's fields, shared by every time a reader gives.
#[derive(Debug, Clone)]
struct TimeNames {
    sec: Arc<str>,
    nsec: Arc<str>,
}

/// A path compiled against a definition: reads what the path selects straight from a
/// message's bytes. Made by [`Checked::compile`].
#[derive(Debug, Clone)]
pub struct Reader {
    definitions: Arc<Definitions>,
    programs: Programs,
    then: Vec<Spanned<Then>>,
    names: TimeNames,
}

pub(crate) fn compile(checked: &Checked, encoding: Encoding) -> Reader {
    let program = |rules| {
        let layouts = Layouts::new(&checked.definitions, rules);
        let plan = Builder {
            definitions: &checked.definitions,
            layouts: &layouts,
        }
        .root(&checked.resolved);
        Box::new(Program { layouts, plan })
    };
    let programs = match encoding {
        Encoding::Ros1 => Programs::Ros1(program(Rules::ROS1)),
        Encoding::Cdr => Programs::Cdr {
            xcdr1: program(Rules::XCDR1),
            xcdr2: program(Rules::XCDR2),
        },
    };
    Reader {
        definitions: Arc::clone(&checked.definitions),
        programs,
        then: checked.path.then.clone(),
        names: TimeNames {
            sec: Arc::from("sec"),
            nsec: Arc::from("nsec"),
        },
    }
}

impl Reader {
    /// What the path selects from one message, with its functions applied up to a series
    /// function: the same values as [`Checked::evaluate`] on the decoded message.
    pub fn read(&self, data: &[u8], variables: &Variables) -> Result<Vec<Value>, ReadError> {
        let mut out = Vec::new();
        self.read_into(data, variables, &mut out)?;
        Ok(out)
    }

    /// Like [`Reader::read`], adding the values to `out`, so that one buffer can serve
    /// many messages.
    pub fn read_into(
        &self,
        data: &[u8],
        variables: &Variables,
        out: &mut Vec<Value>,
    ) -> Result<(), ReadError> {
        self.walk(data, variables, &mut |value| {
            if let Some(value) = eval::apply_then(&self.then, value, variables) {
                out.push(value);
            }
            true
        })
    }

    /// The first value the path selects from one message, reading no further: for a
    /// path without a slice, its value. What a plot reads from each message.
    pub fn read_first(
        &self,
        data: &[u8],
        variables: &Variables,
    ) -> Result<Option<Value>, ReadError> {
        let mut first = None;
        self.walk(data, variables, &mut |value| {
            first = eval::apply_then(&self.then, value, variables);
            first.is_none()
        })?;
        Ok(first)
    }

    /// The byte of the message the path's value is read from, when nothing before it
    /// varies in size, so that reading it is one load: for CDR, as XCDR1 lays it out,
    /// which is what ROS 2 writes, counting the 4-byte header.
    pub fn offset(&self) -> Option<usize> {
        let program = match &self.programs {
            Programs::Ros1(program) => &**program,
            Programs::Cdr { xcdr1, .. } => &**xcdr1,
        };
        let Plan::At(offset, then) = &program.plan else {
            return None;
        };
        let align = match **then {
            Plan::Emit(Shape::Primitive(p)) => primitive_layout(p)?.0,
            Plan::Emit(Shape::Sec { .. } | Shape::Nsec) => 4,
            _ => return None,
        };
        let rules = program.layouts.rules;
        Some(offset + pad(offset - rules.base(), align.min(rules.cap)))
    }

    fn walk(
        &self,
        data: &[u8],
        variables: &Variables,
        sink: &mut dyn FnMut(Value) -> bool,
    ) -> Result<(), ReadError> {
        let (program, cursor) = match &self.programs {
            Programs::Ros1(program) => (&**program, Cursor::ros1(data)),
            Programs::Cdr { xcdr1, xcdr2 } => {
                let cursor = Cursor::cdr(data)?;
                (if cursor.cap == 8 { &**xcdr1 } else { &**xcdr2 }, cursor)
            }
        };
        let walker = Walker {
            definitions: &self.definitions,
            layouts: &program.layouts,
            variables,
            names: &self.names,
        };
        walker.run(&program.plan, cursor, sink)?;
        Ok(())
    }
}

/// Where reading has got to in a message's bytes.
#[derive(Debug, Clone, Copy)]
struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
    /// Where alignment is counted from: after CDR's header.
    base: usize,
    cap: usize,
    little: bool,
    cdr: bool,
}

impl<'a> Cursor<'a> {
    fn ros1(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            base: 0,
            cap: 1,
            little: true,
            cdr: false,
        }
    }

    fn cdr(data: &'a [u8]) -> Result<Self, ReadError> {
        let Some(&[_, representation, _, _]) = data.get(..4) else {
            return Err(ReadError::TooShort {
                at: 0,
                needed: 4,
                len: data.len(),
            });
        };
        let cap = match representation {
            // CDR_BE, CDR_LE: XCDR1, as ROS 2 writes it.
            0x00 | 0x01 => 8,
            // PLAIN_CDR2 in both numberings that exist.
            0x06 | 0x07 | 0x10 | 0x11 => 4,
            other => return Err(ReadError::Representation(other)),
        };
        Ok(Self {
            data,
            pos: 4,
            base: 4,
            cap,
            little: representation & 1 == 1,
            cdr: true,
        })
    }

    fn phase(&self) -> usize {
        (self.pos - self.base) % 8
    }

    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    fn align(&mut self, align: usize) {
        self.pos += pad(self.pos - self.base, align.min(self.cap));
    }

    fn advance(&mut self, n: usize) -> Result<(), ReadError> {
        match self.pos.checked_add(n) {
            Some(end) if end <= self.data.len() => {
                self.pos = end;
                Ok(())
            }
            _ => Err(ReadError::TooShort {
                at: self.pos,
                needed: n,
                len: self.data.len(),
            }),
        }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], ReadError> {
        let start = self.pos;
        self.advance(n)?;
        Ok(&self.data[start..self.pos])
    }

    fn fixed<const N: usize>(&mut self) -> Result<[u8; N], ReadError> {
        self.align(N);
        let mut bytes = [0u8; N];
        bytes.copy_from_slice(self.take(N)?);
        if !self.little {
            bytes.reverse();
        }
        Ok(bytes)
    }

    fn u32(&mut self) -> Result<u32, ReadError> {
        self.fixed::<4>().map(u32::from_le_bytes)
    }

    fn skip_string(&mut self) -> Result<(), ReadError> {
        let len = self.u32()? as usize;
        self.advance(len)
    }

    fn string(&mut self) -> Result<String, ReadError> {
        let len = self.u32()? as usize;
        let bytes = self.take(len)?;
        // CDR counts the closing NUL; some writers send a length of 0 for "".
        let text = match (self.cdr, bytes.split_last()) {
            (true, Some((0, text))) => text,
            _ => bytes,
        };
        Ok(String::from_utf8_lossy(text).into_owned())
    }

    /// Refuses a count of elements the rest of the message cannot hold, before anything
    /// is walked or reserved for it.
    fn check_count(&self, n: usize, min_size: usize) -> Result<(), ReadError> {
        let too_many = if min_size == 0 {
            n > MOST_EMPTY_ELEMENTS
        } else {
            n.saturating_mul(min_size) > self.remaining()
        };
        if too_many {
            return Err(ReadError::TooShort {
                at: self.pos,
                needed: n.saturating_mul(min_size.max(1)),
                len: self.data.len(),
            });
        }
        Ok(())
    }
}

struct Walker<'a> {
    definitions: &'a Definitions,
    layouts: &'a Layouts,
    variables: &'a Variables,
    names: &'a TimeNames,
}

impl Walker<'_> {
    /// Runs a plan from `cursor`, giving each value to `sink`; `false` once the sink wants
    /// no more.
    fn run(
        &self,
        plan: &Plan,
        mut cursor: Cursor<'_>,
        sink: &mut dyn FnMut(Value) -> bool,
    ) -> Result<bool, ReadError> {
        match plan {
            Plan::Emit(shape) => {
                let value = self.shape(*shape, &mut cursor)?;
                Ok(sink(value))
            }
            Plan::At(offset, then) => {
                cursor.pos = *offset;
                self.run(then, cursor, sink)
            }
            Plan::Seek(skips, then) => {
                for skip in skips {
                    self.skip(skip, &mut cursor, 0)?;
                }
                self.run(then, cursor, sink)
            }
            Plan::Index {
                count,
                elem,
                bound,
                then,
            } => {
                let n = self.count(*count, elem, &mut cursor)?;
                let Some(i) = eval::index(bound, n, self.variables) else {
                    return Ok(true);
                };
                self.skip_elements(elem, i, &mut cursor, 0)?;
                self.run(then, cursor, sink)
            }
            Plan::Slice {
                count,
                elem,
                start,
                end,
                then,
            } => {
                let n = self.count(*count, elem, &mut cursor)?;
                let Some((first, last)) =
                    eval::range(start.as_ref(), end.as_ref(), n, self.variables)
                else {
                    return Ok(true);
                };
                self.skip_elements(elem, first, &mut cursor, 0)?;
                for i in first..=last {
                    if !self.run(then, cursor, sink)? {
                        return Ok(false);
                    }
                    if i < last {
                        self.skip_elements(elem, 1, &mut cursor, 0)?;
                    }
                }
                Ok(true)
            }
            Plan::Filter {
                test,
                op,
                rhs,
                then,
            } => {
                let mut found = None;
                self.run(test, cursor, &mut |value| {
                    found = Some(value);
                    false
                })?;
                let passes =
                    found.is_some_and(|value| eval::compare(&value, *op, rhs, self.variables));
                if passes {
                    self.run(then, cursor, sink)
                } else {
                    Ok(true)
                }
            }
        }
    }

    fn count(
        &self,
        count: Count,
        elem: &Elem,
        cursor: &mut Cursor<'_>,
    ) -> Result<usize, ReadError> {
        let n = match count {
            Count::Fixed(n) => n,
            Count::Read => cursor.u32()? as usize,
        };
        cursor.check_count(n, elem.min_size)?;
        Ok(n)
    }

    fn skip(&self, skip: &Skip, cursor: &mut Cursor<'_>, depth: usize) -> Result<(), ReadError> {
        match skip {
            Skip::Fixed(table) => cursor.advance(table.at(cursor.phase())),
            Skip::String => cursor.skip_string(),
            Skip::WString => Err(ReadError::WideString),
            Skip::Many { count, elem } => {
                let n = self.count(*count, elem, cursor)?;
                self.skip_elements(elem, n, cursor, depth)
            }
            Skip::Message(m) => self.skip_message(*m, cursor, depth + 1),
        }
    }

    fn skip_message(
        &self,
        m: usize,
        cursor: &mut Cursor<'_>,
        depth: usize,
    ) -> Result<(), ReadError> {
        if depth > DEEPEST {
            return Err(ReadError::TooDeep);
        }
        for skip in &self.layouts.skips[m] {
            self.skip(skip, cursor, depth)?;
        }
        Ok(())
    }

    fn skip_elements(
        &self,
        elem: &Elem,
        k: usize,
        cursor: &mut Cursor<'_>,
        depth: usize,
    ) -> Result<(), ReadError> {
        if k == 0 {
            return Ok(());
        }
        match &elem.kind {
            ElemKind::Primitive { align, size } => {
                cursor.align(*align);
                cursor.advance(k.saturating_mul(*size))
            }
            ElemKind::Fixed(table) => {
                for _ in 0..k {
                    cursor.advance(table.at(cursor.phase()))?;
                }
                Ok(())
            }
            ElemKind::String => {
                for _ in 0..k {
                    cursor.skip_string()?;
                }
                Ok(())
            }
            ElemKind::WString => Err(ReadError::WideString),
            ElemKind::Message(m) => {
                for _ in 0..k {
                    self.skip_message(*m, cursor, depth + 1)?;
                }
                Ok(())
            }
        }
    }

    fn shape(&self, shape: Shape, cursor: &mut Cursor<'_>) -> Result<Value, ReadError> {
        match shape {
            Shape::Primitive(p) => self.primitive(p, cursor),
            Shape::Sec { duration } => {
                let bytes = cursor.fixed::<4>()?;
                Ok(Value::Int(if duration {
                    i64::from(i32::from_le_bytes(bytes))
                } else {
                    i64::from(u32::from_le_bytes(bytes))
                }))
            }
            Shape::Nsec => Ok(Value::UInt(u64::from(cursor.u32()?))),
            Shape::Whole(ty, repeat) => self.value(ty, repeat, cursor, 0),
        }
    }

    fn time(&self, sec: i64, nsec: u32) -> Value {
        Value::Message(vec![
            (Arc::clone(&self.names.sec), Value::Int(sec)),
            (Arc::clone(&self.names.nsec), Value::UInt(u64::from(nsec))),
        ])
    }

    fn primitive(&self, p: Primitive, cursor: &mut Cursor<'_>) -> Result<Value, ReadError> {
        Ok(match p {
            Primitive::Bool => Value::Bool(cursor.fixed::<1>()?[0] != 0),
            Primitive::Int8 => Value::Int(i64::from(i8::from_le_bytes(cursor.fixed()?))),
            Primitive::UInt8 => Value::UInt(u64::from(cursor.fixed::<1>()?[0])),
            Primitive::Int16 => Value::Int(i64::from(i16::from_le_bytes(cursor.fixed()?))),
            Primitive::UInt16 => Value::UInt(u64::from(u16::from_le_bytes(cursor.fixed()?))),
            Primitive::Int32 => Value::Int(i64::from(i32::from_le_bytes(cursor.fixed()?))),
            Primitive::UInt32 => Value::UInt(u64::from(u32::from_le_bytes(cursor.fixed()?))),
            Primitive::Int64 => Value::Int(i64::from_le_bytes(cursor.fixed()?)),
            Primitive::UInt64 => Value::UInt(u64::from_le_bytes(cursor.fixed()?)),
            Primitive::Float32 => Value::Float(f64::from(f32::from_le_bytes(cursor.fixed()?))),
            Primitive::Float64 => Value::Float(f64::from_le_bytes(cursor.fixed()?)),
            Primitive::String => Value::String(cursor.string()?),
            Primitive::WString => return Err(ReadError::WideString),
            Primitive::Time => {
                let sec = u32::from_le_bytes(cursor.fixed()?);
                let nsec = u32::from_le_bytes(cursor.fixed()?);
                self.time(i64::from(sec), nsec)
            }
            Primitive::Duration => {
                let sec = i32::from_le_bytes(cursor.fixed()?);
                let nsec = u32::from_le_bytes(cursor.fixed()?);
                self.time(i64::from(sec), nsec)
            }
        })
    }

    fn value(
        &self,
        ty: FieldType,
        repeat: Repeat,
        cursor: &mut Cursor<'_>,
        depth: usize,
    ) -> Result<Value, ReadError> {
        match repeat {
            Repeat::Once => self.one(ty, cursor, depth),
            Repeat::Fixed(n) => self.many(ty, n, cursor, depth),
            Repeat::Sequence => {
                let n = cursor.u32()? as usize;
                self.many(ty, n, cursor, depth)
            }
        }
    }

    fn many(
        &self,
        ty: FieldType,
        n: usize,
        cursor: &mut Cursor<'_>,
        depth: usize,
    ) -> Result<Value, ReadError> {
        if ty == FieldType::Primitive(Primitive::UInt8) {
            return Ok(Value::Bytes(cursor.take(n)?.to_vec()));
        }
        cursor.check_count(n, self.layouts.elem(ty).min_size)?;
        let mut items = Vec::with_capacity(n);
        for _ in 0..n {
            items.push(self.one(ty, cursor, depth)?);
        }
        Ok(Value::Array(items))
    }

    fn one(
        &self,
        ty: FieldType,
        cursor: &mut Cursor<'_>,
        depth: usize,
    ) -> Result<Value, ReadError> {
        match ty {
            FieldType::Primitive(p) => self.primitive(p, cursor),
            FieldType::Message(m) => self.message(m, cursor, depth + 1),
        }
    }

    fn message(&self, m: usize, cursor: &mut Cursor<'_>, depth: usize) -> Result<Value, ReadError> {
        if depth > DEEPEST {
            return Err(ReadError::TooDeep);
        }
        let ty = &self.definitions.types[m];
        // ROS 2 gives an empty message one byte, so that it is something in DDS.
        if ty.fields.is_empty() && cursor.cdr {
            cursor.advance(1)?;
        }
        let mut fields = Vec::with_capacity(ty.fields.len());
        for field in &ty.fields {
            let value = self.value(field.ty, field.repeat, cursor, depth)?;
            fields.push((Arc::clone(&field.name), value));
        }
        Ok(Value::Message(fields))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Path;

    fn reader(definition: &str, path: &str, encoding: Encoding) -> Reader {
        let definitions =
            Definitions::parse("pkg/T", definition, encoding == Encoding::Ros1).unwrap();
        Path::parse(path)
            .unwrap()
            .check(&definitions)
            .unwrap()
            .compile(encoding)
    }

    fn none() -> Variables {
        Variables::new()
    }

    #[test]
    fn from_name_should_know_ros1_and_cdr_only() {
        assert_eq!(Encoding::from_name("ros1"), Some(Encoding::Ros1));
        assert_eq!(Encoding::from_name("cdr"), Some(Encoding::Cdr));
        assert_eq!(Encoding::from_name("protobuf"), None);
    }

    #[test]
    fn offset_should_be_known_when_nothing_before_varies() {
        // geometry_msgs/Twist: linear.y is the second double.
        let twist = "Vector3 linear\nVector3 angular\n===\nMSG: pkg/Vector3\nfloat64 x\nfloat64 y\nfloat64 z\n";
        assert_eq!(
            reader(twist, "/t.linear.y", Encoding::Ros1).offset(),
            Some(8)
        );
        assert_eq!(
            reader(twist, "/t.angular.z", Encoding::Cdr).offset(),
            Some(4 + 40)
        );
        assert_eq!(
            reader(twist, "/t.linear.x", Encoding::Cdr).offset(),
            Some(4)
        );
    }

    #[test]
    fn offset_should_count_alignment_padding() {
        let text = "uint8 a\nfloat64 b\n";
        assert_eq!(reader(text, "/t.b", Encoding::Cdr).offset(), Some(4 + 8));
        assert_eq!(reader(text, "/t.b", Encoding::Ros1).offset(), Some(1));
    }

    #[test]
    fn offset_should_be_known_for_the_parts_of_a_ros1_time() {
        let text = "uint32 seq\ntime stamp\n";
        assert_eq!(
            reader(text, "/t.stamp.nsec", Encoding::Ros1).offset(),
            Some(8)
        );
    }

    #[test]
    fn offset_should_be_unknown_after_a_string_or_for_a_whole_message() {
        let text = "string s\nfloat64 x\n";
        assert_eq!(reader(text, "/t.x", Encoding::Ros1).offset(), None);
        assert_eq!(reader("float64 x\n", "/t", Encoding::Ros1).offset(), None);
    }

    #[test]
    fn read_should_refuse_a_cdr_header_it_cannot_read() {
        let r = reader("uint32 a\n", "/t.a", Encoding::Cdr);
        assert_eq!(
            r.read(&[0, 0x03, 0, 0, 1, 0, 0, 0], &none()),
            Err(ReadError::Representation(0x03))
        );
        assert!(matches!(
            r.read(&[0, 1], &none()),
            Err(ReadError::TooShort { needed: 4, .. })
        ));
    }

    #[test]
    fn read_should_say_where_a_short_message_ends() {
        let r = reader("uint32 a\nfloat64 b\n", "/t.b", Encoding::Ros1);
        assert_eq!(
            r.read(&[1, 0, 0, 0, 0, 0], &none()),
            Err(ReadError::TooShort {
                at: 4,
                needed: 8,
                len: 6
            })
        );
    }

    #[test]
    fn read_should_refuse_a_string_longer_than_the_message() {
        let r = reader("string s\nfloat64 b\n", "/t.b", Encoding::Ros1);
        assert!(matches!(
            r.read(&u32::MAX.to_le_bytes(), &none()),
            Err(ReadError::TooShort { .. })
        ));
    }

    #[test]
    fn read_should_refuse_a_count_the_message_cannot_hold() {
        let r = reader("string[] names\nfloat64 b\n", "/t.b", Encoding::Ros1);
        assert!(matches!(
            r.read(&u32::MAX.to_le_bytes(), &none()),
            Err(ReadError::TooShort { at: 4, .. })
        ));
    }

    #[test]
    fn read_should_refuse_a_huge_count_of_empty_messages() {
        let text = "Empty[] e\nuint8 b\n===\nMSG: pkg/Empty\n";
        let r = reader(text, "/t.b", Encoding::Ros1);
        let mut data = u32::MAX.to_le_bytes().to_vec();
        data.push(1);
        assert!(matches!(
            r.read(&data, &none()),
            Err(ReadError::TooShort { .. })
        ));
        let mut few = 3u32.to_le_bytes().to_vec();
        few.push(7);
        assert_eq!(r.read(&few, &none()), Ok(vec![Value::UInt(7)]));
    }

    #[test]
    fn read_should_refuse_to_pass_a_wide_string() {
        let r = reader("wstring w\nuint8 b\n", "/t.b", Encoding::Ros1);
        assert_eq!(r.read(&[0; 8], &none()), Err(ReadError::WideString));
        let r = reader("wstring[] w\nuint8 b\n", "/t.b", Encoding::Ros1);
        assert_eq!(
            r.read(&[1, 0, 0, 0, 0, 0, 0, 0, 0], &none()),
            Err(ReadError::WideString)
        );
        let r = reader("wstring w\n", "/t.w", Encoding::Ros1);
        assert_eq!(r.read(&[0; 8], &none()), Err(ReadError::WideString));
    }

    #[test]
    fn read_should_refuse_a_definition_that_contains_itself() {
        let r = reader("pkg/T[] again\nuint8 b\n", "/t.b", Encoding::Ros1);
        // Each level holds one more level, and then none.
        let mut data = Vec::new();
        for _ in 0..100 {
            data.extend_from_slice(&1u32.to_le_bytes());
        }
        data.extend_from_slice(&0u32.to_le_bytes());
        data.resize(data.len() + 101, 0);
        assert_eq!(r.read(&data, &none()), Err(ReadError::TooDeep));
    }

    #[test]
    fn read_first_should_stop_at_the_first_value() {
        let r = reader("string[] v\n", "/t.v[:]", Encoding::Ros1);
        let mut data = 2u32.to_le_bytes().to_vec();
        data.extend_from_slice(&1u32.to_le_bytes());
        data.push(b'a');
        // The second string claims more than is there: reading only the first must not
        // need it.
        data.extend_from_slice(&100u32.to_le_bytes());
        assert_eq!(
            r.read_first(&data, &none()),
            Ok(Some(Value::String("a".into())))
        );
        assert!(r.read(&data, &none()).is_err());
    }

    #[test]
    fn read_first_should_skip_values_a_function_drops() {
        let r = reader("float64[] v\n", "/t.v.@quat_xyzw", Encoding::Ros1);
        let mut data = 1u32.to_le_bytes().to_vec();
        data.extend_from_slice(&1.0f64.to_le_bytes());
        assert_eq!(r.read_first(&data, &none()), Ok(None));
    }

    #[test]
    fn read_into_should_add_to_what_is_there() {
        let r = reader("uint8 a\n", "/t.a", Encoding::Ros1);
        let mut out = vec![Value::Bool(true)];
        r.read_into(&[9], &none(), &mut out).unwrap();
        assert_eq!(out, [Value::Bool(true), Value::UInt(9)]);
    }

    #[test]
    fn read_should_skip_strings_in_an_array_of_them() {
        let r = reader("string[] s\n", "/t.s[2]", Encoding::Cdr);
        let mut data = vec![0, 1, 0, 0];
        data.extend_from_slice(&3u32.to_le_bytes());
        for word in ["a", "bb", "ccc"] {
            let padding = (4 - (data.len() - 4) % 4) % 4;
            data.extend(std::iter::repeat_n(0xaa, padding));
            data.extend_from_slice(&(word.len() as u32 + 1).to_le_bytes());
            data.extend_from_slice(word.as_bytes());
            data.push(0);
        }
        assert_eq!(
            r.read(&data, &none()),
            Ok(vec![Value::String("ccc".into())])
        );
    }
}
