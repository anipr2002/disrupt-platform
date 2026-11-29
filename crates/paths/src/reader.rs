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
    Count, DEEPEST, Elem, ElemKind, Layouts, Rules, Skip, Table, pad, primitive_layout, push_skip,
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
    /// Go to this byte, move past these, and read the value there: a whole path with no
    /// index, slice or filter, which is most of what plots read, in one step.
    Read {
        at: usize,
        skips: Vec<Skip>,
        shape: Shape,
    },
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
        let at = base.saturating_add(offset);
        match rest {
            Plan::Emit(shape) => Plan::Read {
                at,
                skips: Vec::new(),
                shape,
            },
            Plan::Seek(skips, then) => match *then {
                Plan::Emit(shape) => Plan::Read { at, skips, shape },
                then => Plan::At(at, Box::new(Plan::Seek(skips, Box::new(then)))),
            },
            rest => Plan::At(at, Box::new(rest)),
        }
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
                        // Past `sec`, a 32-bit value.
                        let sec = Table::value(4.min(self.layouts.rules.cap), 4);
                        push_skip(&mut skips, Skip::Fixed(sec));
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
        if self.then.is_empty() {
            return self.walk(data, variables, &mut |value| {
                out.push(value);
                true
            });
        }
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
        if self.then.is_empty() {
            self.walk(data, variables, &mut |value| {
                first = Some(value);
                false
            })?;
        } else {
            self.walk(data, variables, &mut |value| {
                first = eval::apply_then(&self.then, value, variables);
                first.is_none()
            })?;
        }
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
        let Plan::Read {
            at: offset,
            skips,
            shape,
        } = &program.plan
        else {
            return None;
        };
        if !skips.is_empty() {
            return None;
        }
        let align = match shape {
            Shape::Primitive(p) => primitive_layout(*p)?.0,
            Shape::Sec { .. } | Shape::Nsec => 4,
            Shape::Whole(..) => return None,
        };
        let rules = program.layouts.rules;
        Some(offset + pad(offset - rules.base(), align.min(rules.cap)))
    }

    /// The path's value from one message as a number: what a plot reads. Booleans count
    /// as 0 and 1, as in [`Value::as_f64`]; `None` when the path selects nothing, or
    /// something that is not a number. The same as `read_first` then `as_f64`, but a path
    /// with no index, slice, filter or function into a numeric field is read straight to
    /// the number, without making a [`Value`].
    pub fn read_number(
        &self,
        data: &[u8],
        variables: &Variables,
    ) -> Result<Option<f64>, ReadError> {
        if self.then.is_empty() {
            let (program, mut cursor) = self.start(data)?;
            if let Plan::Read { at, skips, shape } = &program.plan {
                cursor.pos = *at;
                let walker = self.walker(program, variables);
                for skip in skips {
                    walker.skip(skip, &mut cursor, 0)?;
                }
                if let Some(number) = cursor.number(*shape) {
                    return number.map(Some);
                }
            }
        }
        Ok(self
            .read_first(data, variables)?
            .and_then(|value| value.as_f64()))
    }

    /// The program for a message's layout, and a cursor at its start.
    fn start<'a>(&self, data: &'a [u8]) -> Result<(&Program, Cursor<'a>), ReadError> {
        Ok(match &self.programs {
            Programs::Ros1(program) => (&**program, Cursor::ros1(data)),
            Programs::Cdr { xcdr1, xcdr2 } => {
                let cursor = Cursor::cdr(data)?;
                (if cursor.cap == 8 { &**xcdr1 } else { &**xcdr2 }, cursor)
            }
        })
    }

    fn walker<'a>(&'a self, program: &'a Program, variables: &'a Variables) -> Walker<'a> {
        Walker {
            definitions: &self.definitions,
            layouts: &program.layouts,
            variables,
            names: &self.names,
        }
    }

    fn walk<F: FnMut(Value) -> bool>(
        &self,
        data: &[u8],
        variables: &Variables,
        sink: &mut F,
    ) -> Result<(), ReadError> {
        let (program, cursor) = self.start(data)?;
        self.walker(program, variables)
            .run(&program.plan, cursor, sink)?;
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

    /// Where the cursor is counted from the end of CDR's header; a table takes it modulo 8.
    fn phase(&self) -> usize {
        self.pos - self.base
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

    /// A number read straight from here, for a shape that is one; `None` for any other
    /// shape. Gives what `Value::as_f64` gives for the decoded value.
    fn number(&mut self, shape: Shape) -> Option<Result<f64, ReadError>> {
        let p = match shape {
            Shape::Primitive(p) => p,
            // A `time`'s seconds are signed in ROS 2 and unsigned in ROS 1, as Foxglove reads
            // them (`rosmsg2-serialization`'s `int32 sec`, `rosmsg-serialization`'s `uint32`).
            Shape::Sec { duration: false } if self.cdr => {
                return Some(self.fixed().map(|b| f64::from(i32::from_le_bytes(b))));
            }
            Shape::Sec { duration: false } | Shape::Nsec => return Some(self.u32().map(f64::from)),
            Shape::Sec { duration: true } => {
                return Some(self.fixed().map(|b| f64::from(i32::from_le_bytes(b))));
            }
            Shape::Whole(..) => return None,
        };
        Some(match p {
            Primitive::Bool => self.fixed::<1>().map(|b| f64::from(u8::from(b[0] != 0))),
            Primitive::Int8 => self.fixed().map(|b| f64::from(i8::from_le_bytes(b))),
            Primitive::UInt8 => self.fixed().map(|b| f64::from(u8::from_le_bytes(b))),
            Primitive::Int16 => self.fixed().map(|b| f64::from(i16::from_le_bytes(b))),
            Primitive::UInt16 => self.fixed().map(|b| f64::from(u16::from_le_bytes(b))),
            Primitive::Int32 => self.fixed().map(|b| f64::from(i32::from_le_bytes(b))),
            Primitive::UInt32 => self.fixed().map(|b| f64::from(u32::from_le_bytes(b))),
            Primitive::Int64 => self.fixed().map(|b| i64::from_le_bytes(b) as f64),
            Primitive::UInt64 => self.fixed().map(|b| u64::from_le_bytes(b) as f64),
            Primitive::Float32 => self.fixed().map(|b| f64::from(f32::from_le_bytes(b))),
            Primitive::Float64 => self.fixed().map(f64::from_le_bytes),
            Primitive::String | Primitive::WString | Primitive::Time | Primitive::Duration => {
                return None;
            }
        })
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
    fn run<F: FnMut(Value) -> bool>(
        &self,
        plan: &Plan,
        mut cursor: Cursor<'_>,
        sink: &mut F,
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
            Plan::Read { at, skips, shape } => {
                cursor.pos = *at;
                for skip in skips {
                    self.skip(skip, &mut cursor, 0)?;
                }
                let value = self.shape(*shape, &mut cursor)?;
                Ok(sink(value))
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
                let passes = self
                    .test(test, cursor)?
                    .is_some_and(|value| eval::compare(&value, *op, rhs, self.variables));
                if passes {
                    self.run(then, cursor, sink)
                } else {
                    Ok(true)
                }
            }
        }
    }

    /// The value a filter's test reads. Not generic, so that a filter inside a filter's
    /// test does not make the compiler instantiate `run` without end.
    fn test(&self, plan: &Plan, cursor: Cursor<'_>) -> Result<Option<Value>, ReadError> {
        let mut found = None;
        self.run(plan, cursor, &mut |value| {
            found = Some(value);
            false
        })?;
        Ok(found)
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
            Skip::Message(m) => self.skip_message(*m, cursor, depth),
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
            self.skip(skip, cursor, depth + 1)?;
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
                    self.skip_message(*m, cursor, depth)?;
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
                // A duration's seconds are signed everywhere, a time's only in ROS 2.
                Ok(Value::Int(if duration || cursor.cdr {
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
            // Signed seconds in ROS 2, unsigned in ROS 1, as in `number` and the decoder.
            Primitive::Time => {
                let sec = if cursor.cdr {
                    i64::from(i32::from_le_bytes(cursor.fixed()?))
                } else {
                    i64::from(u32::from_le_bytes(cursor.fixed()?))
                };
                let nsec = u32::from_le_bytes(cursor.fixed()?);
                self.time(sec, nsec)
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
            FieldType::Message(m) => self.message(m, cursor, depth),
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
            let value = self.value(field.ty, field.repeat, cursor, depth + 1)?;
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
    fn readers_should_be_shareable_across_decoding_threads() {
        fn shareable<T: Send + Sync>() {}
        shareable::<Reader>();
        shareable::<Checked>();
        shareable::<Path>();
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
    fn read_should_take_a_times_seconds_as_signed_in_ros2() {
        let r = reader("time t\n", "/t.t.sec", Encoding::Cdr);
        let mut bytes = vec![0x00, 0x01, 0x00, 0x00];
        bytes.extend_from_slice(&u32::MAX.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());

        assert_eq!(r.read(&bytes, &none()), Ok(vec![Value::Int(-1)]));
        assert_eq!(r.read_number(&bytes, &none()), Ok(Some(-1.0)));
    }

    #[test]
    fn read_should_take_a_whole_times_seconds_as_signed_in_ros2() {
        let r = reader("time t\n", "/t.t", Encoding::Cdr);
        let mut bytes = vec![0x00, 0x01, 0x00, 0x00];
        bytes.extend_from_slice(&u32::MAX.to_le_bytes());
        bytes.extend_from_slice(&7u32.to_le_bytes());

        let read = r.read(&bytes, &none()).unwrap();

        assert_eq!(
            read.iter().map(Value::to_json).collect::<Vec<_>>(),
            [serde_json::json!({"sec": -1, "nsec": 7})]
        );
    }

    #[test]
    fn read_should_take_a_times_seconds_as_unsigned_in_ros1() {
        let r = reader("time t\n", "/t.t.sec", Encoding::Ros1);
        let mut bytes = u32::MAX.to_le_bytes().to_vec();
        bytes.extend_from_slice(&0u32.to_le_bytes());

        assert_eq!(
            r.read(&bytes, &none()),
            Ok(vec![Value::Int(i64::from(u32::MAX))])
        );
        assert_eq!(
            r.read_number(&bytes, &none()),
            Ok(Some(f64::from(u32::MAX)))
        );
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
        assert_eq!(
            r.read(&u32::MAX.to_le_bytes(), &none()),
            Err(ReadError::TooShort {
                at: 4,
                needed: u32::MAX as usize * 4,
                len: 4
            })
        );
    }

    #[test]
    fn read_should_take_a_count_the_message_holds_exactly() {
        let r = reader("string[] s\n", "/t.s", Encoding::Ros1);
        let mut data = 2u32.to_le_bytes().to_vec();
        data.extend_from_slice(&[0; 8]);
        assert_eq!(
            r.read(&data, &none()),
            Ok(vec![Value::Array(vec![Value::String(String::new()); 2])])
        );
    }

    #[test]
    fn read_should_take_more_bytes_than_empty_messages_may_number() {
        // A count above the limit on empty elements is fine for elements that take bytes.
        let r = reader("uint8[] blob\nuint8 b\n", "/t.b", Encoding::Ros1);
        let n = MOST_EMPTY_ELEMENTS + 5;
        let mut data = (n as u32).to_le_bytes().to_vec();
        data.resize(4 + n, 0);
        data.push(7);
        assert_eq!(r.read(&data, &none()), Ok(vec![Value::UInt(7)]));
    }

    #[test]
    fn read_should_take_empty_messages_up_to_the_limit_and_no_more() {
        let r = reader(
            "Empty[] e\nuint8 b\n===\nMSG: pkg/Empty\n",
            "/t.b",
            Encoding::Ros1,
        );
        let with = |n: usize| {
            let mut data = (n as u32).to_le_bytes().to_vec();
            data.push(7);
            r.read(&data, &none())
        };
        assert_eq!(with(MOST_EMPTY_ELEMENTS), Ok(vec![Value::UInt(7)]));
        assert_eq!(
            with(MOST_EMPTY_ELEMENTS + 1),
            Err(ReadError::TooShort {
                at: 4,
                needed: MOST_EMPTY_ELEMENTS + 1,
                len: 5
            })
        );
    }

    #[test]
    fn read_should_not_need_what_follows_the_last_element_of_a_slice() {
        let r = reader(
            "Item[] items\n===\nMSG: pkg/Item\nuint8 a\nstring s\n",
            "/t.items[:].a",
            Encoding::Ros1,
        );
        let mut data = 2u32.to_le_bytes().to_vec();
        data.push(1);
        data.extend_from_slice(&0u32.to_le_bytes());
        data.push(2);
        // The last element's string claims more than is there.
        data.extend_from_slice(&100u32.to_le_bytes());
        assert_eq!(
            r.read(&data, &none()),
            Ok(vec![Value::UInt(1), Value::UInt(2)])
        );
    }

    /// A type `levels` messages deep: each holds the next and a string, so that none has
    /// a fixed size, and the deepest holds only a string.
    fn chain(levels: usize, after: &str) -> String {
        let mut text = format!("L1 next\n{after}");
        for level in 1..=levels {
            text.push_str(&format!("===\nMSG: pkg/L{level}\n"));
            if level < levels {
                text.push_str(&format!("L{} next\n", level + 1));
            }
            text.push_str("string s\n");
        }
        text
    }

    #[test]
    fn read_should_decode_a_message_nested_as_deep_as_allowed_and_no_deeper() {
        // The root, then DEEPEST levels below it.
        let deepest = reader(&chain(DEEPEST, ""), "/t", Encoding::Ros1);
        assert!(deepest.read(&vec![0; 4 * DEEPEST], &none()).is_ok());
        let deeper = reader(&chain(DEEPEST + 1, ""), "/t", Encoding::Ros1);
        assert_eq!(
            deeper.read(&vec![0; 4 * (DEEPEST + 1)], &none()),
            Err(ReadError::TooDeep)
        );
    }

    #[test]
    fn read_should_skip_a_message_nested_as_deep_as_allowed_and_no_deeper() {
        // The skip begins at L1, so L1 and DEEPEST levels below it.
        let read = |levels: usize| {
            let r = reader(&chain(levels, "uint8 after\n"), "/t.after", Encoding::Ros1);
            let mut data = vec![0; 4 * levels];
            data.push(9);
            r.read(&data, &none())
        };
        assert_eq!(read(DEEPEST + 1), Ok(vec![Value::UInt(9)]));
        assert_eq!(read(DEEPEST + 2), Err(ReadError::TooDeep));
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
    fn read_should_refuse_a_whole_message_that_contains_itself_too_deep() {
        let r = reader("pkg/T[] again\nuint8 b\n", "/t", Encoding::Ros1);
        let mut data = Vec::new();
        for _ in 0..100 {
            data.extend_from_slice(&1u32.to_le_bytes());
        }
        data.extend_from_slice(&0u32.to_le_bytes());
        data.resize(data.len() + 101, 0);
        assert_eq!(r.read(&data, &none()), Err(ReadError::TooDeep));
    }

    #[test]
    fn offset_should_be_unknown_for_a_path_with_an_index_or_filter() {
        assert_eq!(
            reader("float64[2] v\n", "/t.v[0]", Encoding::Ros1).offset(),
            None
        );
        assert_eq!(
            reader("uint8 a\nuint8 b\n", "/t{a==1}.b", Encoding::Ros1).offset(),
            None
        );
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
    fn read_number_should_read_each_numeric_primitive_straight() {
        let text = "bool b\nint8 i8\nuint8 u8\nint16 i16\nuint16 u16\nint32 i32\nuint32 u32\nint64 i64\nuint64 u64\nfloat32 f32\nfloat64 f64\n";
        let mut data = vec![1, 0xff, 0xfe];
        data.extend_from_slice(&(-3i16).to_le_bytes());
        data.extend_from_slice(&4u16.to_le_bytes());
        data.extend_from_slice(&(-5i32).to_le_bytes());
        data.extend_from_slice(&6u32.to_le_bytes());
        data.extend_from_slice(&(-7i64).to_le_bytes());
        data.extend_from_slice(&8u64.to_le_bytes());
        data.extend_from_slice(&0.5f32.to_le_bytes());
        data.extend_from_slice(&9.25f64.to_le_bytes());
        let numbers: Vec<f64> = [
            "b", "i8", "u8", "i16", "u16", "i32", "u32", "i64", "u64", "f32", "f64",
        ]
        .iter()
        .map(|field| {
            let r = reader(text, &format!("/t.{field}"), Encoding::Ros1);
            r.read_number(&data, &none()).unwrap().unwrap()
        })
        .collect();
        assert_eq!(
            numbers,
            [1.0, -1.0, 254.0, -3.0, 4.0, -5.0, 6.0, -7.0, 8.0, 0.5, 9.25]
        );
    }

    #[test]
    fn read_number_should_read_the_parts_of_a_ros1_time_and_duration() {
        let text = "time t\nduration d\n";
        let mut data = 7u32.to_le_bytes().to_vec();
        data.extend_from_slice(&8u32.to_le_bytes());
        data.extend_from_slice(&(-9i32).to_le_bytes());
        data.extend_from_slice(&10u32.to_le_bytes());
        let read = |path: &str| reader(text, path, Encoding::Ros1).read_number(&data, &none());
        assert_eq!(read("/t.t.sec"), Ok(Some(7.0)));
        assert_eq!(read("/t.t.nsec"), Ok(Some(8.0)));
        assert_eq!(read("/t.d.sec"), Ok(Some(-9.0)));
        assert_eq!(read("/t.d.nsec"), Ok(Some(10.0)));
    }

    #[test]
    fn read_number_should_give_none_for_what_is_not_a_number() {
        let text = "string s\ntime t\n";
        let mut data = 1u32.to_le_bytes().to_vec();
        data.push(b'a');
        data.extend_from_slice(&[0; 8]);
        for path in ["/t.s", "/t.t", "/t"] {
            assert_eq!(
                reader(text, path, Encoding::Ros1).read_number(&data, &none()),
                Ok(None),
                "{path}"
            );
        }
    }

    #[test]
    fn read_number_should_say_when_the_message_is_too_short() {
        let r = reader("float64 x\n", "/t.x", Encoding::Cdr);
        assert!(matches!(
            r.read_number(&[0, 1, 0, 0, 1], &none()),
            Err(ReadError::TooShort { .. })
        ));
        assert!(matches!(
            r.read_number(&[0, 1], &none()),
            Err(ReadError::TooShort { .. })
        ));
    }

    #[test]
    fn read_number_should_apply_functions_through_the_general_path() {
        let r = reader("float64 x\n", "/t.x.@abs", Encoding::Ros1);
        assert_eq!(
            r.read_number(&(-2.5f64).to_le_bytes(), &none()),
            Ok(Some(2.5))
        );
        let r = reader("float64[] v\n", "/t.v[1]", Encoding::Ros1);
        let mut data = 2u32.to_le_bytes().to_vec();
        data.extend_from_slice(&1.0f64.to_le_bytes());
        data.extend_from_slice(&2.0f64.to_le_bytes());
        assert_eq!(r.read_number(&data, &none()), Ok(Some(2.0)));
    }

    #[test]
    fn read_should_drop_a_value_a_function_cannot_take() {
        let r = reader("float64[] v\n", "/t.v.@quat_xyzw", Encoding::Ros1);
        let mut data = 1u32.to_le_bytes().to_vec();
        data.extend_from_slice(&1.0f64.to_le_bytes());
        assert_eq!(r.read(&data, &none()), Ok(vec![]));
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
