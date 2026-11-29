//! Reading ROS 1 and CDR messages against a [`Schema`].
//!
//! ROS 1 is packed, little-endian, with strings and sequences prefixed by a 32-bit length
//! and no closing NUL. CDR starts with a 4-byte encapsulation header saying the byte order
//! and version, then aligns each value to its own size counted from after that header: up
//! to 8 bytes in XCDR1, which every ROS 2 middleware writes, and up to 4 in XCDR2. Padding
//! holds whatever was in the writer's memory (`docs/learnings.md`, 2026-11-28), so it is
//! skipped and never checked.
//!
//! XCDR2 adds headers (DDS-XTypes 1.3, 7.4.3.5): a delimiter header (DHEADER, the length
//! of what follows) before an appendable or mutable type and before a sequence or array of
//! anything but primitives and enums, and a member header (EMHEADER) before each member of
//! a mutable type, naming it by id and saying its length. A type's own extensibility
//! decides its headers, except at the top, where the encapsulation header says what the
//! writer wrote.
//!
//! XCDR1 writes a mutable type as a parameter list (PL_CDR, DDS-XTypes 1.3, 7.4.1.2): each
//! member behind a parameter header, a 16-bit id and a 16-bit length, or `PID_EXTENDED`
//! then a 32-bit id and length; in any order; ended by a sentinel. An optional member of
//! any other type sits behind such a header too, and a length of 0 means it is not there.
//! Alignment inside a member is counted from its first byte, and goes on being counted
//! from there after it, until the next header: Fast DDS's serializer (Fast-CDR 2.3,
//! `Cdr.cpp`, "Don't POP(origin)") writes it so, and Foxglove's reader (`@foxglove/cdr`,
//! `CdrReader.memberHeaderV1`) reads it so.
//!
//! A member the message does not carry is shown as Foxglove's reader
//! (`@foxglove/omgidl-serialization`, MessageReader.ts) shows it. Members missing from the
//! end of an appendable type are left out of the value, and so is an optional member that
//! is not there. A member absent from a mutable type has its `@default`, or its type's
//! default (zero, `false`, `""`, empty, or a struct of defaults); see
//! [`Reader::default`]. A default takes no bytes, so how many values the defaults of one
//! message may hold is bounded by [`MOST_DEFAULTS`] beyond its length.

use std::cell::Cell;
use std::sync::Arc;

use crate::definition::Primitive;
use crate::schema::{
    Aggregate, Case, DISCRIMINATOR, Extensibility, Member, Schema, Struct, Ty, Union,
};
use crate::{DecodeError, Value};

/// A sequence of things that take no bytes (empty ROS 1 messages) may not claim more
/// than this many, so a corrupt count cannot make the decoder spin.
const MOST_EMPTY_ELEMENTS: usize = 1 << 20;

/// Types nest no deeper than this. A valid schema cannot nest a type in itself without a
/// sequence between, but a schema is not trusted to be valid.
const DEEPEST: usize = 100;

/// The defaults shown for members a message left out may hold this many values more than
/// the message has bytes. A default takes no bytes, so a schema could otherwise make a
/// small message ask for a huge one (an array of a billion, say, in a mutable struct).
const MOST_DEFAULTS: usize = 1 << 20;

/// The parameter id that says a 32-bit id and length follow (DDS-XTypes 1.3, 7.4.1.2.1).
const PID_EXTENDED: u16 = 0x3f01;

/// The parameter id that ends a parameter list. Ids above it are reserved.
const PID_SENTINEL: u16 = 0x3f02;

/// Reads one message, and says how many of its bytes were read.
pub(crate) fn decode(
    schema: &Schema,
    ros1: bool,
    data: &[u8],
) -> Result<(Value, usize), DecodeError> {
    let mut cursor = if ros1 {
        Cursor::ros1(data)
    } else {
        Cursor::cdr(data)?
    };
    let reader = Reader {
        schema,
        ros1,
        xcdr2: cursor.xcdr2,
        defaults_left: Cell::new(data.len().saturating_add(MOST_DEFAULTS)),
    };
    let stated = cursor.stated;
    let value = reader.aggregate(&mut cursor, 0, "message", stated, 0)?;
    Ok((value, cursor.pos))
}

/// Where reading has got to in a message's bytes.
struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
    little: bool,
    /// Where alignment is counted from: after CDR's header, or from the start of the last
    /// member an XCDR1 parameter header placed.
    base: usize,
    /// The largest alignment: 8 in XCDR1, 4 in XCDR2, none in ROS 1.
    most_align: usize,
    /// CDR strings carry a closing NUL in their length.
    nul: bool,
    xcdr2: bool,
    /// The top type's extensibility, as the encapsulation header states it (CDR only).
    stated: Option<Extensibility>,
}

impl<'a> Cursor<'a> {
    fn ros1(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            little: true,
            base: 0,
            most_align: 1,
            nul: false,
            xcdr2: false,
            stated: None,
        }
    }

    fn cdr(data: &'a [u8]) -> Result<Self, DecodeError> {
        let header = data.get(..4).ok_or(DecodeError::TooShort {
            field: "CDR header".into(),
            needed: 4,
            at: 0,
            len: data.len(),
        })?;
        let representation = header[1];
        // Two numberings of XCDR2 exist: the RTPS one (0x06 to 0x0b) and DDS-XTypes' own
        // (0x10 to 0x15). Both are in use. XCDR1 writes final and appendable types alike.
        let (xcdr2, stated) = match representation {
            0x00 | 0x01 => (false, Some(Extensibility::Final)),
            0x02 | 0x03 => (false, Some(Extensibility::Mutable)),
            0x06 | 0x07 | 0x10 | 0x11 => (true, Some(Extensibility::Final)),
            0x08 | 0x09 | 0x14 | 0x15 => (true, Some(Extensibility::Appendable)),
            0x0a | 0x0b | 0x12 | 0x13 => (true, Some(Extensibility::Mutable)),
            other => return Err(DecodeError::Representation(other)),
        };
        Ok(Self {
            data,
            pos: 4,
            little: representation & 1 == 1,
            base: 4,
            most_align: if xcdr2 { 4 } else { 8 },
            nul: true,
            xcdr2,
            stated,
        })
    }

    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    fn short(&self, field: &str, needed: usize) -> DecodeError {
        DecodeError::TooShort {
            field: field.to_string(),
            needed,
            at: self.pos,
            len: self.data.len(),
        }
    }

    fn align(&mut self, size: usize) {
        let align = size.min(self.most_align);
        if align > 1 {
            let offset = (self.pos - self.base) % align;
            if offset != 0 {
                self.pos += align - offset;
            }
        }
    }

    fn take(&mut self, n: usize, field: &str) -> Result<&'a [u8], DecodeError> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|&end| end <= self.data.len());
        let Some(end) = end else {
            return Err(self.short(field, n));
        };
        let bytes = &self.data[self.pos..end];
        self.pos = end;
        Ok(bytes)
    }

    fn fixed<const N: usize>(&mut self, field: &str) -> Result<[u8; N], DecodeError> {
        self.align(N);
        let mut bytes = [0u8; N];
        bytes.copy_from_slice(self.take(N, field)?);
        if !self.little {
            bytes.reverse();
        }
        Ok(bytes)
    }

    fn u32(&mut self, field: &str) -> Result<u32, DecodeError> {
        self.fixed::<4>(field).map(u32::from_le_bytes)
    }

    fn string(&mut self, field: &str) -> Result<String, DecodeError> {
        let len = self.u32(field)? as usize;
        let bytes = self.take(len, field)?;
        // CDR counts the closing NUL; some writers send a length of 0 for "".
        let text = match (self.nul, bytes.split_last()) {
            (true, Some((0, text))) => text,
            _ => bytes,
        };
        Ok(String::from_utf8_lossy(text).into_owned())
    }

    /// Reads a delimiter header and says where what it delimits ends.
    fn dheader(&mut self, field: &str) -> Result<usize, DecodeError> {
        let len = self.u32(field)? as usize;
        let end = self
            .pos
            .checked_add(len)
            .filter(|&end| end <= self.data.len());
        end.ok_or_else(|| self.short(field, len))
    }

    fn malformed(&self, reason: String) -> DecodeError {
        DecodeError::Malformed {
            at: self.pos,
            reason,
        }
    }
}

/// A member as its member header or parameter header places it.
struct Placed {
    id: u32,
    start: usize,
    end: usize,
}

struct Reader<'s> {
    schema: &'s Schema,
    ros1: bool,
    xcdr2: bool,
    /// Values left to make for members the message left out.
    defaults_left: Cell<usize>,
}

impl Reader<'_> {
    fn aggregate(
        &self,
        cursor: &mut Cursor<'_>,
        index: usize,
        at: &str,
        stated: Option<Extensibility>,
        depth: usize,
    ) -> Result<Value, DecodeError> {
        if depth > DEEPEST {
            return Err(cursor.malformed(format!("`{at}` nests deeper than {DEEPEST} types")));
        }
        match self.schema.types.get(index) {
            Some(Aggregate::Struct(s)) => self.structure(cursor, s, stated, depth),
            Some(Aggregate::Union(u)) => self.union(cursor, u, stated, depth),
            Some(Aggregate::Enum(e)) => {
                let size = if self.xcdr2 { e.size } else { 4 };
                Ok(Value::UInt(self.unsigned(cursor, size, at)?))
            }
            None => Err(cursor.malformed(format!("`{at}` names a type that is not there"))),
        }
    }

    /// A type's extensibility as the writer wrote it: what the encapsulation header states
    /// for the top type, its own declaration for every other.
    fn extensibility(
        &self,
        declared: Extensibility,
        stated: Option<Extensibility>,
    ) -> Extensibility {
        stated.unwrap_or(declared)
    }

    fn structure(
        &self,
        cursor: &mut Cursor<'_>,
        s: &Struct,
        stated: Option<Extensibility>,
        depth: usize,
    ) -> Result<Value, DecodeError> {
        match self.extensibility(s.extensibility, stated) {
            Extensibility::Mutable if !self.xcdr2 => self.by_parameter(cursor, s, depth),
            Extensibility::Mutable => {
                let end = cursor.dheader(&s.name)?;
                self.by_member_header(cursor, s, end, depth)
            }
            Extensibility::Appendable if self.xcdr2 => {
                let end = cursor.dheader(&s.name)?;
                let value = self.in_order(cursor, s, Some(end), depth)?;
                self.close(cursor, end, &s.name)?;
                Ok(value)
            }
            Extensibility::Appendable | Extensibility::Final => {
                self.in_order(cursor, s, None, depth)
            }
        }
    }

    /// Moves to the end of what a delimiter header delimited, past members a newer writer
    /// appended, after checking nothing read ran past it.
    fn close(&self, cursor: &mut Cursor<'_>, end: usize, name: &str) -> Result<(), DecodeError> {
        if cursor.pos > end {
            return Err(cursor.malformed(format!(
                "`{name}` ran past the end its header gave, byte {end}"
            )));
        }
        cursor.pos = end;
        Ok(())
    }

    fn in_order(
        &self,
        cursor: &mut Cursor<'_>,
        s: &Struct,
        end: Option<usize>,
        depth: usize,
    ) -> Result<Value, DecodeError> {
        if s.members.is_empty() && s.one_byte_if_empty && !self.ros1 {
            cursor.take(1, &s.name)?;
        }
        let mut fields = Vec::with_capacity(s.members.len());
        for member in &s.members {
            // An older writer's message, without the members appended since: they are
            // left out, as Foxglove's `readStructType` leaves them.
            if let Some(end) = end
                && cursor.pos >= end
            {
                break;
            }
            let value = if member.optional {
                match self.optional(cursor, member, depth)? {
                    Some(value) => value,
                    None => continue,
                }
            } else {
                self.ty(cursor, &member.ty, &member.name, depth)?
            };
            fields.push((Arc::clone(&member.name), value));
        }
        Ok(Value::Message(fields))
    }

    /// An optional member, or nothing if it is not there: Foxglove's
    /// `readOptionalFinalMember` gives `undefined`, so it is left out. XCDR2 writes a
    /// presence flag before it; XCDR1 a parameter header, whose length is 0 when it is not
    /// there. Foxglove takes a sentinel in its place as a length of 0 too.
    fn optional(
        &self,
        cursor: &mut Cursor<'_>,
        member: &Member,
        depth: usize,
    ) -> Result<Option<Value>, DecodeError> {
        if !self.xcdr2 {
            let Some(placed) = self.parameter_header(cursor, &member.name)? else {
                return Ok(None);
            };
            if placed.start == placed.end {
                return Ok(None);
            }
            return self.placed(cursor, member, &placed, depth).map(Some);
        }
        if cursor.fixed::<1>(&member.name)?[0] == 0 {
            return Ok(None);
        }
        self.ty(cursor, &member.ty, &member.name, depth).map(Some)
    }

    /// Reads a member where its header placed it, checks it ended within what the header
    /// gave, and moves past what it did not read.
    fn placed(
        &self,
        cursor: &mut Cursor<'_>,
        member: &Member,
        placed: &Placed,
        depth: usize,
    ) -> Result<Value, DecodeError> {
        cursor.pos = placed.start;
        let value = self.ty(cursor, &member.ty, &member.name, depth)?;
        self.close(cursor, placed.end, &member.name)?;
        Ok(value)
    }

    /// Reads a member of a mutable type into its place in `values`, by its id. A member
    /// this schema does not know is skipped, as XTypes asks and Foxglove does.
    fn by_id(
        &self,
        cursor: &mut Cursor<'_>,
        s: &Struct,
        placed: &Placed,
        values: &mut [Option<Value>],
        depth: usize,
    ) -> Result<(), DecodeError> {
        if let Some(index) = s.members.iter().position(|m| m.id == placed.id) {
            values[index] = Some(self.placed(cursor, &s.members[index], placed, depth)?);
        }
        cursor.pos = placed.end;
        Ok(())
    }

    fn by_member_header(
        &self,
        cursor: &mut Cursor<'_>,
        s: &Struct,
        end: usize,
        depth: usize,
    ) -> Result<Value, DecodeError> {
        let mut values: Vec<Option<Value>> = vec![None; s.members.len()];
        while cursor.pos < end {
            let placed = self.member_header(cursor, end, &s.name)?;
            self.by_id(cursor, s, &placed, &mut values, depth)?;
        }
        self.with_defaults(cursor, s, values, depth)
    }

    /// A mutable type in XCDR1: its members behind parameter headers, in any order, until
    /// the sentinel, as Foxglove's `readStructType` reads it with `memberHeaderV1`.
    fn by_parameter(
        &self,
        cursor: &mut Cursor<'_>,
        s: &Struct,
        depth: usize,
    ) -> Result<Value, DecodeError> {
        let mut values: Vec<Option<Value>> = vec![None; s.members.len()];
        while let Some(placed) = self.parameter_header(cursor, &s.name)? {
            self.by_id(cursor, s, &placed, &mut values, depth)?;
        }
        self.with_defaults(cursor, s, values, depth)
    }

    /// A mutable type's members in its own order, those the message left out shown as
    /// Foxglove shows them.
    fn with_defaults(
        &self,
        cursor: &Cursor<'_>,
        s: &Struct,
        values: Vec<Option<Value>>,
        depth: usize,
    ) -> Result<Value, DecodeError> {
        let mut fields = Vec::with_capacity(s.members.len());
        for (member, value) in s.members.iter().zip(values) {
            let value = match value {
                Some(value) => value,
                // As Foxglove's `readStructType`: `undefined` if optional, else its default.
                None if member.optional => continue,
                None => self.member_default(cursor, member, depth)?,
            };
            fields.push((Arc::clone(&member.name), value));
        }
        Ok(Value::Message(fields))
    }

    /// Reads a member header (EMHEADER), and its NEXTINT where there is one. With a length
    /// code of 5 to 7, NEXTINT is also the first four bytes of the member itself (a
    /// delimiter header, or a string's or sequence's length), so the member starts at it.
    fn member_header(
        &self,
        cursor: &mut Cursor<'_>,
        end: usize,
        name: &str,
    ) -> Result<Placed, DecodeError> {
        let header = cursor.u32(name)?;
        let id = header & 0x0fff_ffff;
        let code = (header >> 28) & 0x7;
        let (start, len) = match code {
            0..=3 => (cursor.pos, 1usize << code),
            4 => {
                let len = cursor.u32(name)? as usize;
                (cursor.pos, len)
            }
            _ => {
                cursor.align(4);
                let start = cursor.pos;
                let next = cursor.u32(name)? as usize;
                let unit = match code {
                    5 => 1,
                    6 => 4,
                    _ => 8,
                };
                let len = next
                    .checked_mul(unit)
                    .and_then(|n| n.checked_add(4))
                    .ok_or_else(|| {
                        cursor.malformed(format!("`{name}`'s member length overflows"))
                    })?;
                (start, len)
            }
        };
        let member_end = start.checked_add(len).filter(|&e| e <= end);
        let Some(member_end) = member_end else {
            return Err(cursor.malformed(format!(
                "a member of `{name}` (id {id}) claims {len} bytes, past the end of `{name}` at byte {end}"
            )));
        };
        Ok(Placed {
            id,
            start,
            end: member_end,
        })
    }

    /// Reads an XCDR1 parameter header, or `None` for the sentinel that ends a parameter
    /// list, as Foxglove's `CdrReader.memberHeaderV1` reads it: aligned to four; a 16-bit
    /// id whose top two bits are flags, and a 16-bit length; or `PID_EXTENDED`, its length,
    /// and a 32-bit id and length. The must-understand flag is not acted on, as Foxglove
    /// does not; a reserved id or the vendor-specific flag is refused, as Foxglove refuses
    /// them. Alignment is counted from the member's first byte from here on.
    fn parameter_header(
        &self,
        cursor: &mut Cursor<'_>,
        name: &str,
    ) -> Result<Option<Placed>, DecodeError> {
        cursor.align(4);
        let pid = u16::from_le_bytes(cursor.fixed(name)?);
        let short_id = pid & 0x3fff;
        if short_id == PID_SENTINEL {
            cursor.fixed::<2>(name)?;
            return Ok(None);
        }
        if pid & 0x8000 != 0 || short_id > PID_SENTINEL {
            return Err(DecodeError::Unreadable(format!(
                "a parameter of `{name}` with the reserved or vendor-specific id {pid:#06x}"
            )));
        }
        let (id, len) = if short_id == PID_EXTENDED {
            // Its own length, always 8: the id and the length that follow.
            cursor.fixed::<2>(name)?;
            let id = cursor.u32(name)?;
            (id, cursor.u32(name)? as usize)
        } else {
            let len = u16::from_le_bytes(cursor.fixed(name)?);
            (u32::from(short_id), usize::from(len))
        };
        let start = cursor.pos;
        let end = start
            .checked_add(len)
            .filter(|&end| end <= cursor.data.len())
            .ok_or_else(|| cursor.short(name, len))?;
        cursor.base = start;
        Ok(Some(Placed { id, start, end }))
    }

    /// Skips the rest of an XCDR1 parameter list, to just past its sentinel.
    fn skip_parameters(&self, cursor: &mut Cursor<'_>, name: &str) -> Result<(), DecodeError> {
        while let Some(placed) = self.parameter_header(cursor, name)? {
            cursor.pos = placed.end;
        }
        Ok(())
    }

    fn union(
        &self,
        cursor: &mut Cursor<'_>,
        u: &Union,
        stated: Option<Extensibility>,
        depth: usize,
    ) -> Result<Value, DecodeError> {
        let extensibility = self.extensibility(u.extensibility, stated);
        let mutable = extensibility == Extensibility::Mutable;
        if mutable && !self.xcdr2 {
            return self.union_by_parameter(cursor, u, depth);
        }
        let end = match extensibility {
            Extensibility::Final => None,
            _ if !self.xcdr2 => None,
            _ => Some(cursor.dheader(&u.name)?),
        };
        let discriminator = if let (true, Some(end)) = (mutable, end) {
            let placed = self.member_header(cursor, end, &u.name)?;
            cursor.pos = placed.start;
            let value = self.ty(cursor, &u.discriminator, DISCRIMINATOR, depth)?;
            self.close(cursor, placed.end, DISCRIMINATOR)?;
            value
        } else {
            self.ty(cursor, &u.discriminator, DISCRIMINATOR, depth)?
        };
        let case = self.selected(u, &discriminator)?;
        let mut fields = vec![(Arc::from(DISCRIMINATOR), discriminator)];
        if let Some(case) = case {
            let member = &case.member;
            let value = match end {
                Some(end) if mutable && cursor.pos >= end => {
                    self.left_out_of_union(cursor, member, depth)?
                }
                // Foxglove's reader has no rule here and reads on past the end; this one
                // leaves the member out, as an appendable struct's missing members are.
                Some(end) if cursor.pos >= end => None,
                Some(end) if mutable => {
                    let placed = self.member_header(cursor, end, &u.name)?;
                    Some(self.placed(cursor, member, &placed, depth)?)
                }
                _ if member.optional => self.optional(cursor, member, depth)?,
                _ => Some(self.ty(cursor, &member.ty, &member.name, depth)?),
            };
            if let Some(value) = value {
                fields.push((Arc::clone(&member.name), value));
            }
        }
        if let Some(end) = end {
            self.close(cursor, end, &u.name)?;
        }
        Ok(Value::Message(fields))
    }

    /// A mutable union in XCDR1, as Foxglove's `readUnionType` reads one: the
    /// discriminator behind a parameter header, the member it selects behind the next,
    /// then the sentinel. Parameters after that member, or all of them when no case is
    /// selected, are skipped. Member ids are not looked at, as Foxglove does not look at
    /// them.
    fn union_by_parameter(
        &self,
        cursor: &mut Cursor<'_>,
        u: &Union,
        depth: usize,
    ) -> Result<Value, DecodeError> {
        let Some(placed) = self.parameter_header(cursor, &u.name)? else {
            return Err(cursor.malformed(format!("`{}` ends before its discriminator", u.name)));
        };
        cursor.pos = placed.start;
        let discriminator = self.ty(cursor, &u.discriminator, DISCRIMINATOR, depth)?;
        self.close(cursor, placed.end, DISCRIMINATOR)?;
        let case = self.selected(u, &discriminator)?;
        let mut fields = vec![(Arc::from(DISCRIMINATOR), discriminator)];
        if let Some(case) = case {
            let member = &case.member;
            let value = match self.parameter_header(cursor, &u.name)? {
                Some(placed) => {
                    let value = self.placed(cursor, member, &placed, depth)?;
                    self.skip_parameters(cursor, &u.name)?;
                    Some(value)
                }
                None => self.left_out_of_union(cursor, member, depth)?,
            };
            if let Some(value) = value {
                fields.push((Arc::clone(&member.name), value));
            }
        } else {
            self.skip_parameters(cursor, &u.name)?;
        }
        Ok(Value::Message(fields))
    }

    /// The case a union's discriminator selects: the one that names its value, or else
    /// the `default:` case, if there is one.
    fn selected<'u>(
        &self,
        u: &'u Union,
        discriminator: &Value,
    ) -> Result<Option<&'u Case>, DecodeError> {
        let label = match *discriminator {
            Value::Bool(b) => i64::from(b),
            Value::Int(i) => i,
            Value::UInt(u) => i64::try_from(u).unwrap_or(i64::MAX),
            _ => {
                return Err(DecodeError::Unreadable(format!(
                    "`{}`'s discriminator, which is not a number,",
                    u.name
                )));
            }
        };
        Ok(u.cases
            .iter()
            .find(|c| c.labels.contains(&label))
            .or_else(|| u.cases.iter().find(|c| c.default)))
    }

    /// The member of a mutable union that its writer left out, as Foxglove's
    /// `readUnionType` shows it: `undefined` if optional, so left out, else its default.
    fn left_out_of_union(
        &self,
        cursor: &Cursor<'_>,
        member: &Member,
        depth: usize,
    ) -> Result<Option<Value>, DecodeError> {
        if member.optional {
            return Ok(None);
        }
        self.member_default(cursor, member, depth).map(Some)
    }

    fn ty(
        &self,
        cursor: &mut Cursor<'_>,
        ty: &Ty,
        name: &str,
        depth: usize,
    ) -> Result<Value, DecodeError> {
        match ty {
            Ty::Primitive(p) => self.primitive(cursor, *p, name),
            Ty::Named(index) => self.aggregate(cursor, *index, name, None, depth + 1),
            Ty::Sequence(inner) => self.delimited(cursor, inner, name, |cursor| {
                let n = cursor.u32(name)? as usize;
                self.many(cursor, inner, n, name, depth)
            }),
            Ty::Array(inner, dims) => self.delimited(cursor, inner, name, |cursor| {
                self.array(cursor, inner, dims, name, depth)
            }),
        }
    }

    /// Reads a sequence or array, behind the delimiter header XCDR2 writes before a
    /// collection of anything but primitives and enums.
    fn delimited(
        &self,
        cursor: &mut Cursor<'_>,
        element: &Ty,
        name: &str,
        read: impl FnOnce(&mut Cursor<'_>) -> Result<Value, DecodeError>,
    ) -> Result<Value, DecodeError> {
        if !self.xcdr2 || self.schema.rosidl || self.is_primitive(element) {
            return read(cursor);
        }
        let end = cursor.dheader(name)?;
        let value = read(cursor)?;
        self.close(cursor, end, name)?;
        Ok(value)
    }

    fn is_primitive(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Primitive(Primitive::String | Primitive::WString) => false,
            Ty::Primitive(_) => true,
            Ty::Named(index) => matches!(self.schema.types.get(*index), Some(Aggregate::Enum(_))),
            Ty::Sequence(_) | Ty::Array(..) => false,
        }
    }

    fn array(
        &self,
        cursor: &mut Cursor<'_>,
        element: &Ty,
        dims: &[usize],
        name: &str,
        depth: usize,
    ) -> Result<Value, DecodeError> {
        match dims {
            [] => self.ty(cursor, element, name, depth),
            [n] => self.many(cursor, element, *n, name, depth),
            [n, rest @ ..] => {
                let each = rest
                    .iter()
                    .try_fold(self.min_size(element, 0), |acc, d| acc.checked_mul(*d))
                    .unwrap_or(usize::MAX);
                self.check_count(cursor, *n, each, name)?;
                let mut values = Vec::with_capacity(*n);
                for _ in 0..*n {
                    values.push(self.array(cursor, element, rest, name, depth)?);
                }
                Ok(Value::Array(values))
            }
        }
    }

    fn check_count(
        &self,
        cursor: &Cursor<'_>,
        n: usize,
        each: usize,
        name: &str,
    ) -> Result<(), DecodeError> {
        let too_many = if each == 0 {
            n > MOST_EMPTY_ELEMENTS
        } else {
            n.saturating_mul(each) > cursor.remaining()
        };
        if too_many {
            return Err(cursor.short(name, n.saturating_mul(each.max(1))));
        }
        Ok(())
    }

    fn many(
        &self,
        cursor: &mut Cursor<'_>,
        element: &Ty,
        n: usize,
        name: &str,
        depth: usize,
    ) -> Result<Value, DecodeError> {
        if *element == Ty::Primitive(Primitive::UInt8) {
            return Ok(Value::Bytes(cursor.take(n, name)?.to_vec()));
        }
        self.check_count(cursor, n, self.min_size(element, 0), name)?;
        let mut values = Vec::with_capacity(n);
        for _ in 0..n {
            values.push(self.ty(cursor, element, name, depth)?);
        }
        Ok(Value::Array(values))
    }

    /// The fewest bytes a value of this type can take, before alignment: a lower bound, so
    /// that a count the bytes left cannot hold is refused before anything is reserved.
    fn min_size(&self, ty: &Ty, depth: usize) -> usize {
        if depth > DEEPEST {
            return 0;
        }
        match ty {
            Ty::Primitive(p) => p.min_size(),
            Ty::Sequence(_) => 4,
            Ty::Array(inner, dims) => dims
                .iter()
                .try_fold(self.min_size(inner, depth + 1), |acc, d| {
                    acc.checked_mul(*d)
                })
                .unwrap_or(usize::MAX),
            Ty::Named(index) => match self.schema.types.get(*index) {
                Some(Aggregate::Enum(e)) => {
                    if self.xcdr2 {
                        e.size
                    } else {
                        4
                    }
                }
                Some(Aggregate::Union(u)) => {
                    // A delimiter header in XCDR2; a parameter list's sentinel in XCDR1.
                    if u.extensibility == Extensibility::Mutable
                        || (self.xcdr2 && u.extensibility != Extensibility::Final)
                    {
                        4
                    } else {
                        self.min_size(&u.discriminator, depth + 1)
                    }
                }
                Some(Aggregate::Struct(s)) => {
                    // A mutable struct may leave out every member, in XCDR1 too.
                    if s.extensibility == Extensibility::Mutable
                        || (self.xcdr2 && s.extensibility != Extensibility::Final)
                    {
                        return 4;
                    }
                    if s.members.is_empty() && s.one_byte_if_empty && !self.ros1 {
                        return 1;
                    }
                    s.members
                        .iter()
                        .map(|m| {
                            if m.optional {
                                1
                            } else {
                                self.min_size(&m.ty, depth + 1)
                            }
                        })
                        .fold(0usize, usize::saturating_add)
                }
                None => 0,
            },
        }
    }

    /// What a member a mutable type left out is shown as, as Foxglove's `getFieldDefault`
    /// (`@foxglove/omgidl-serialization`, DeserializationInfoCache.ts) makes it: its
    /// `@default`, or else its type's default.
    fn member_default(
        &self,
        cursor: &Cursor<'_>,
        member: &Member,
        depth: usize,
    ) -> Result<Value, DecodeError> {
        match &member.default {
            Some(value) => {
                self.spend(cursor, 1)?;
                Ok(value.clone())
            }
            None => self.default(cursor, &member.ty, depth),
        }
    }

    /// A type's default, as `getFieldDefault` and `#getComplexDeserInfoDefault` make it:
    /// zero, `false` or `""`; an enum's zero, whatever its enumerators, since Foxglove
    /// reads an enum as a `uint32`; a sequence empty; an array full of its element's
    /// default; a struct of its members' defaults, its optional members left out; a union
    /// of its `default:` case's member's default and no discriminator, or else of its
    /// discriminator's zero and the default of the member that zero selects, if any. Each
    /// is shaped as the same type is when read.
    fn default(&self, cursor: &Cursor<'_>, ty: &Ty, depth: usize) -> Result<Value, DecodeError> {
        if depth > DEEPEST {
            return Err(cursor.malformed(format!("a default nests deeper than {DEEPEST} types")));
        }
        Ok(match ty {
            Ty::Primitive(p) => {
                self.spend(cursor, 1)?;
                zero(*p)
            }
            Ty::Sequence(inner) => {
                self.spend(cursor, 1)?;
                if **inner == Ty::Primitive(Primitive::UInt8) {
                    Value::Bytes(Vec::new())
                } else {
                    Value::Array(Vec::new())
                }
            }
            Ty::Array(inner, dims) => self.default_array(cursor, inner, dims, depth)?,
            Ty::Named(index) => {
                self.spend(cursor, 1)?;
                match self.schema.types.get(*index) {
                    Some(Aggregate::Enum(_)) => Value::UInt(0),
                    Some(Aggregate::Struct(s)) => {
                        let mut fields = Vec::with_capacity(s.members.len());
                        for member in s.members.iter().filter(|m| !m.optional) {
                            let value = self.member_default(cursor, member, depth + 1)?;
                            fields.push((Arc::clone(&member.name), value));
                        }
                        Value::Message(fields)
                    }
                    Some(Aggregate::Union(u)) => {
                        let mut fields = Vec::with_capacity(2);
                        let case = match u.cases.iter().find(|c| c.default) {
                            // Foxglove sets the discriminator to `undefined`.
                            Some(case) => Some(case),
                            None => {
                                let zero = self.default(cursor, &u.discriminator, depth + 1)?;
                                fields.push((Arc::from(DISCRIMINATOR), zero));
                                u.cases.iter().find(|c| c.labels.contains(&0))
                            }
                        };
                        if let Some(case) = case {
                            let value = self.member_default(cursor, &case.member, depth + 1)?;
                            fields.push((Arc::clone(&case.member.name), value));
                        }
                        Value::Message(fields)
                    }
                    None => {
                        return Err(
                            cursor.malformed("a default names a type that is not there".into())
                        );
                    }
                }
            }
        })
    }

    /// The default of an array of `dims`, built as [`Reader::array`] reads one.
    fn default_array(
        &self,
        cursor: &Cursor<'_>,
        element: &Ty,
        dims: &[usize],
        depth: usize,
    ) -> Result<Value, DecodeError> {
        let [n, rest @ ..] = dims else {
            return self.default(cursor, element, depth);
        };
        // Spent before anything is reserved for them.
        self.spend(cursor, *n)?;
        if rest.is_empty() && *element == Ty::Primitive(Primitive::UInt8) {
            return Ok(Value::Bytes(vec![0; *n]));
        }
        let mut values = Vec::with_capacity(*n);
        for _ in 0..*n {
            values.push(self.default_array(cursor, element, rest, depth)?);
        }
        Ok(Value::Array(values))
    }

    /// Takes `n` from what the defaults of this message may hold.
    fn spend(&self, cursor: &Cursor<'_>, n: usize) -> Result<(), DecodeError> {
        let left = self.defaults_left.get();
        if n > left {
            return Err(cursor.malformed(format!(
                "showing the members it left out would take more than {MOST_DEFAULTS} values beyond its size"
            )));
        }
        self.defaults_left.set(left - n);
        Ok(())
    }

    fn unsigned(
        &self,
        cursor: &mut Cursor<'_>,
        size: usize,
        name: &str,
    ) -> Result<u64, DecodeError> {
        Ok(match size {
            1 => u64::from(cursor.fixed::<1>(name)?[0]),
            2 => u64::from(u16::from_le_bytes(cursor.fixed(name)?)),
            _ => u64::from(u32::from_le_bytes(cursor.fixed(name)?)),
        })
    }

    fn primitive(
        &self,
        cursor: &mut Cursor<'_>,
        primitive: Primitive,
        name: &str,
    ) -> Result<Value, DecodeError> {
        Ok(match primitive {
            Primitive::Bool => Value::Bool(cursor.fixed::<1>(name)?[0] != 0),
            Primitive::Int8 => Value::Int(i64::from(i8::from_le_bytes(cursor.fixed(name)?))),
            Primitive::UInt8 => Value::UInt(u64::from(cursor.fixed::<1>(name)?[0])),
            Primitive::Int16 => Value::Int(i64::from(i16::from_le_bytes(cursor.fixed(name)?))),
            Primitive::UInt16 => Value::UInt(u64::from(u16::from_le_bytes(cursor.fixed(name)?))),
            Primitive::Int32 => Value::Int(i64::from(i32::from_le_bytes(cursor.fixed(name)?))),
            Primitive::UInt32 => Value::UInt(u64::from(u32::from_le_bytes(cursor.fixed(name)?))),
            Primitive::Int64 => Value::Int(i64::from_le_bytes(cursor.fixed(name)?)),
            Primitive::UInt64 => Value::UInt(u64::from_le_bytes(cursor.fixed(name)?)),
            Primitive::Float32 => Value::Float(f64::from(f32::from_le_bytes(cursor.fixed(name)?))),
            Primitive::Float64 => Value::Float(f64::from_le_bytes(cursor.fixed(name)?)),
            Primitive::String => Value::String(cursor.string(name)?),
            Primitive::WString => return Err(DecodeError::WideString(name.to_string())),
            // ROS 1's time and duration, named as Foxglove names them.
            // A ROS 2 definition may use ROS 1's `time` too; Foxglove reads its seconds
            // signed there, as ROS 2's own time (`@foxglove/rosmsg2-serialization`,
            // MessageReader.ts: `sec: reader.int32()`).
            Primitive::Time => {
                let sec = if self.ros1 {
                    i64::from(u32::from_le_bytes(cursor.fixed(name)?))
                } else {
                    i64::from(i32::from_le_bytes(cursor.fixed(name)?))
                };
                let nsec = u32::from_le_bytes(cursor.fixed(name)?);
                Value::time(sec, nsec)
            }
            Primitive::Duration => {
                let sec = i32::from_le_bytes(cursor.fixed(name)?);
                let nsec = u32::from_le_bytes(cursor.fixed(name)?);
                Value::time(i64::from(sec), nsec)
            }
        })
    }
}

/// A primitive's default, as Foxglove's `PRIMITIVE_DEFAULT_VALUE_GETTERS` give it.
fn zero(primitive: Primitive) -> Value {
    match primitive {
        Primitive::Bool => Value::Bool(false),
        Primitive::Int8 | Primitive::Int16 | Primitive::Int32 | Primitive::Int64 => Value::Int(0),
        Primitive::UInt8 | Primitive::UInt16 | Primitive::UInt32 | Primitive::UInt64 => {
            Value::UInt(0)
        }
        Primitive::Float32 | Primitive::Float64 => Value::Float(0.0),
        Primitive::String | Primitive::WString => Value::String(String::new()),
        Primitive::Time | Primitive::Duration => Value::time(0, 0),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::testing::{fixture, whole};
    use crate::{DecodeError, Decoder, Value};

    fn omgidl(text: &str, root: &str) -> Decoder {
        Decoder::new("cdr", root, "omgidl", text.as_bytes()).unwrap()
    }

    /// Writes a CDR message by hand: the encapsulation header, then values aligned as the
    /// representation it names aligns them.
    struct Writer {
        data: Vec<u8>,
        most_align: usize,
        /// Where alignment is counted from: after the encapsulation header, or from the
        /// start of the last member a parameter header placed, as Fast-CDR counts it.
        origin: usize,
    }

    impl Writer {
        fn new(representation: u8) -> Self {
            let xcdr2 = representation >= 0x06;
            Self {
                data: vec![0x00, representation, 0x00, 0x00],
                most_align: if xcdr2 { 4 } else { 8 },
                origin: 4,
            }
        }

        fn align(&mut self, size: usize) -> &mut Self {
            let align = size.min(self.most_align);
            while !(self.data.len() - self.origin).is_multiple_of(align) {
                self.data.push(0xee);
            }
            self
        }

        fn u8(&mut self, v: u8) -> &mut Self {
            self.data.push(v);
            self
        }

        fn u16(&mut self, v: u16) -> &mut Self {
            self.align(2);
            self.data.extend_from_slice(&v.to_le_bytes());
            self
        }

        /// An XCDR1 parameter header for member `id`, whose length `end_parameter` fills
        /// in; alignment is counted from after it.
        fn parameter(&mut self, id: u16) -> usize {
            self.align(4).u16(id).u16(0);
            self.origin = self.data.len();
            self.data.len()
        }

        fn end_parameter(&mut self, at: usize) -> &mut Self {
            let len = u16::try_from(self.data.len() - at).unwrap();
            self.data[at - 2..at].copy_from_slice(&len.to_le_bytes());
            self
        }

        /// A parameter header with this id and length, and nothing after it.
        fn bare_parameter(&mut self, id: u16, len: u16) -> &mut Self {
            self.align(4).u16(id).u16(len);
            self.origin = self.data.len();
            self
        }

        /// The sentinel that ends a parameter list.
        fn sentinel(&mut self) -> &mut Self {
            self.align(4).u16(0x3f02).u16(0)
        }

        fn u32(&mut self, v: u32) -> &mut Self {
            self.align(4);
            self.data.extend_from_slice(&v.to_le_bytes());
            self
        }

        fn i32(&mut self, v: i32) -> &mut Self {
            self.u32(v as u32)
        }

        fn f64(&mut self, v: f64) -> &mut Self {
            self.align(8);
            self.data.extend_from_slice(&v.to_le_bytes());
            self
        }

        fn string(&mut self, s: &str) -> &mut Self {
            self.u32(s.len() as u32 + 1);
            self.data.extend_from_slice(s.as_bytes());
            self.data.push(0);
            self
        }

        /// A delimiter header whose length is filled in by `close`.
        fn open(&mut self) -> usize {
            self.u32(0);
            self.data.len()
        }

        fn close(&mut self, at: usize) -> &mut Self {
            let len = (self.data.len() - at) as u32;
            self.data[at - 4..at].copy_from_slice(&len.to_le_bytes());
            self
        }

        /// A member header with length code `code` and member id `id`.
        fn member(&mut self, code: u32, id: u32) -> &mut Self {
            self.u32((code << 28) | id)
        }

        fn bytes(&self) -> Vec<u8> {
            self.data.clone()
        }
    }

    #[test]
    fn decode_should_read_what_cyclone_dds_writes_in_xcdr1_and_xcdr2() {
        let schema = fixture("omgidl/schema.idl");
        // pycdr2 shows an optional member that is not there as `None`; Foxglove leaves it
        // out (`readOptionalFinalMember`, and `readStructType` for a mutable struct).
        for (case, root, absent) in [
            ("primitives_xcdr1", "fixture::Primitives", &[][..]),
            ("primitives_xcdr2", "fixture::Primitives", &[]),
            ("reading_xcdr2", "fixture::Reading", &[&["missing"][..]]),
            (
                "status_xcdr2",
                "fixture::Status",
                &[&["reading", "note"], &["absent"]],
            ),
            (
                "default_case_xcdr2",
                "fixture::Reading",
                &[&["note"], &["missing"]],
            ),
        ] {
            let decoder = Decoder::new("cdr", root, "omgidl", &schema).unwrap();
            let data = fixture(&format!("omgidl/{case}.bin"));
            let mut expected: serde_json::Value =
                serde_json::from_slice(&fixture(&format!("omgidl/{case}.json"))).unwrap();
            for path in absent {
                let (last, parents) = path.split_last().unwrap();
                let parent = parents.iter().fold(&mut expected, |v, step| &mut v[*step]);
                let left_out = parent.as_object_mut().unwrap().remove(*last);
                assert_eq!(left_out, Some(serde_json::Value::Null), "{case} {path:?}");
            }

            assert_eq!(whole(&decoder, &data).to_json(), expected, "{case}");
        }
    }

    const POINT: &str = "@appendable struct Point { double x; double y; };";

    #[test]
    fn decode_should_read_an_appendable_struct_behind_its_delimiter_header() {
        let decoder = omgidl(POINT, "Point");
        let mut w = Writer::new(0x15);
        let at = w.open();
        w.f64(1.5).f64(-2.0).close(at);

        assert_eq!(
            whole(&decoder, &w.bytes()).to_json(),
            json!({"x": 1.5, "y": -2.0})
        );
    }

    #[test]
    fn decode_should_skip_members_a_newer_appendable_writer_added() {
        let decoder = omgidl(
            "@appendable struct Point { double x; }; struct Pair { Point p; long after; };",
            "Pair",
        );
        let mut w = Writer::new(0x11);
        let at = w.open();
        w.f64(1.5).f64(99.0).close(at).i32(7);

        assert_eq!(
            whole(&decoder, &w.bytes()).to_json(),
            json!({"p": {"x": 1.5}, "after": 7})
        );
    }

    // Foxglove's `readStructType` (`@foxglove/omgidl-serialization`, MessageReader.ts)
    // stops at the end its delimiter header gives and sets nothing for the members after.
    #[test]
    fn decode_should_leave_out_members_an_older_appendable_writer_left_out() {
        let decoder = omgidl(POINT, "Point");
        let mut w = Writer::new(0x15);
        let at = w.open();
        w.f64(1.5).close(at);

        let point = whole(&decoder, &w.bytes());

        assert_eq!(point.to_json(), json!({"x": 1.5}));
        assert_eq!(point.get("y"), None);
    }

    #[test]
    fn decode_should_read_a_nested_appendable_struct_in_a_final_message_with_its_header() {
        // The encapsulation header says the top is final; the nested type's own
        // extensibility still gives it a delimiter header, as DDS-XTypes says.
        let decoder = omgidl(&format!("{POINT} struct Holder {{ Point p; }};"), "Holder");
        let mut w = Writer::new(0x07);
        let at = w.open();
        w.f64(1.0).f64(2.0).close(at);

        assert_eq!(
            whole(&decoder, &w.bytes()).to_json(),
            json!({"p": {"x": 1.0, "y": 2.0}})
        );
    }

    #[test]
    fn decode_should_take_the_top_types_headers_from_the_encapsulation_header() {
        // Declared final, but the writer says it wrote it delimited.
        let decoder = omgidl("struct Point { double x; };", "Point");
        let mut w = Writer::new(0x09);
        let at = w.open();
        w.f64(3.0).close(at);

        assert_eq!(whole(&decoder, &w.bytes()).to_json(), json!({"x": 3.0}));
    }

    const MUTABLE: &str =
        "@mutable struct M { long a; @id(5) double b; string c; sequence<long> d; };";

    #[test]
    fn decode_should_read_mutable_members_by_id_in_any_order() {
        let decoder = omgidl(MUTABLE, "M");
        let mut w = Writer::new(0x13);
        let at = w.open();
        w.member(3, 5).f64(2.5);
        w.member(2, 0).i32(-4);
        // `c` and `d` take the ids after `b`'s.
        w.member(4, 6).u32(10).string("hello");
        w.member(4, 7).u32(8).u32(1).i32(9);
        w.close(at);

        assert_eq!(
            whole(&decoder, &w.bytes()).to_json(),
            json!({"a": -4, "b": 2.5, "c": "hello", "d": [9]})
        );
    }

    #[test]
    fn decode_should_take_nextint_as_the_members_own_length_with_length_codes_five_to_seven() {
        let decoder = omgidl(MUTABLE, "M");
        let mut w = Writer::new(0x13);
        let at = w.open();
        // LC 5: NEXTINT is the string's length. LC 6: it is the sequence's count, of
        // four bytes each.
        w.member(5, 6).string("hi");
        w.member(6, 7).u32(2).i32(1).i32(2);
        w.close(at);

        assert_eq!(
            whole(&decoder, &w.bytes()).to_json(),
            json!({"a": 0, "b": 0.0, "c": "hi", "d": [1, 2]})
        );
    }

    #[test]
    fn decode_should_skip_mutable_members_it_does_not_know() {
        let decoder = omgidl(MUTABLE, "M");
        let mut w = Writer::new(0x13);
        let at = w.open();
        w.member(4, 77).u32(3).u8(1).u8(2).u8(3);
        w.member(2, 0).i32(11);
        w.close(at);

        assert_eq!(
            whole(&decoder, &w.bytes()).to_json(),
            json!({"a": 11, "b": 0.0, "c": "", "d": []})
        );
    }

    // Foxglove's `readStructType` gives a mutable member it did not read the value of
    // `getFieldDefault` (DeserializationInfoCache.ts): zero, `false` or `""`, an enum's
    // zero whatever its enumerators, a sequence empty, an array full of defaults.
    #[test]
    fn decode_should_give_mutable_members_left_out_their_types_defaults_as_foxglove_does() {
        let decoder = omgidl(
            "enum Kind { @value(5) FIVE, SIX };
             @mutable struct M {
               boolean flag; long count; unsigned long size; double ratio; string label;
               Kind kind; sequence<long> numbers; sequence<octet> raw;
               long pair[2]; octet three[3]; short grid[2][2];
             };",
            "M",
        );
        let mut w = Writer::new(0x13);
        let at = w.open();
        w.close(at);

        let value = whole(&decoder, &w.bytes());

        assert_eq!(
            value.to_json(),
            json!({
                "flag": false, "count": 0, "size": 0, "ratio": 0.0, "label": "", "kind": 0,
                "numbers": [], "raw": [], "pair": [0, 0], "three": [0, 0, 0],
                "grid": [[0, 0], [0, 0]]
            })
        );
        // Shaped as the same members are when read.
        assert_eq!(value.get("raw"), Some(&Value::Bytes(vec![])));
        assert_eq!(value.get("three"), Some(&Value::Bytes(vec![0, 0, 0])));
        assert_eq!(value.get("size"), Some(&Value::UInt(0)));
    }

    // `getFieldDefault` takes a primitive member's `@default` first.
    #[test]
    fn decode_should_give_a_mutable_member_left_out_its_own_default_annotation() {
        let decoder = omgidl(
            r#"const long SEVEN = 7;
               @mutable struct M {
                 @default(SEVEN) long a; @default (value=1.5) double b;
                 @default("none") string c; @default(TRUE) boolean d;
               };"#,
            "M",
        );
        let mut w = Writer::new(0x13);
        let at = w.open();
        w.close(at);

        assert_eq!(
            whole(&decoder, &w.bytes()).to_json(),
            json!({"a": 7, "b": 1.5, "c": "none", "d": true})
        );
    }

    /// An `M` of `idl` with every member left out.
    fn all_left_out(idl: &str) -> serde_json::Value {
        let mut w = Writer::new(0x13);
        let at = w.open();
        w.close(at);
        whole(&omgidl(idl, "M"), &w.bytes()).to_json()
    }

    // `buildFieldDeserInfo` (`@foxglove/omgidl-serialization` 1.2.5) keeps the `@default`
    // of any member that is not a struct or union, and `getFieldDefault` returns it before
    // looking at the member's shape: a sequence is shown as the annotation's one value.
    #[test]
    fn decode_should_give_a_sequence_left_out_its_default_annotations_value_as_foxglove_does() {
        assert_eq!(
            all_left_out(
                r#"@mutable struct M { @default(5) sequence<long> s; @default("x") sequence<string> t; };"#
            ),
            json!({"s": 5, "t": "x"})
        );
    }

    // So is an array, of one dimension or several.
    #[test]
    fn decode_should_give_an_array_left_out_its_default_annotations_value_as_foxglove_does() {
        assert_eq!(
            all_left_out(
                "@mutable struct M { @default(1.5) double pair[2]; @default(2) short grid[2][2]; };"
            ),
            json!({"pair": 1.5, "grid": 2})
        );
    }

    // A sequence of structs is a struct member to `buildFieldDeserInfo`, which keeps no
    // `@default` for one, so `getFieldDefault` gives it an empty sequence.
    #[test]
    fn decode_should_pass_over_a_default_annotation_on_a_sequence_of_structs() {
        assert_eq!(
            all_left_out(
                "struct P { long a; }; @mutable struct M { @default(5) sequence<P> ps; };"
            ),
            json!({"ps": []})
        );
    }

    // `#getComplexDeserInfoDefault` (DeserializationInfoCache.ts) gives a struct its
    // members' defaults, leaving out its optional members.
    #[test]
    fn decode_should_give_a_struct_left_out_its_members_defaults_but_not_its_optional_ones() {
        let decoder = omgidl(
            "struct Inner { long a; @optional long b; sequence<string> c; };
             @mutable struct M { long before; Inner inner; };",
            "M",
        );
        let mut w = Writer::new(0x13);
        let at = w.open();
        w.member(2, 0).i32(7);
        w.close(at);

        let value = whole(&decoder, &w.bytes());

        assert_eq!(
            value.to_json(),
            json!({"before": 7, "inner": {"a": 0, "c": []}})
        );
        assert_eq!(value.at(&["inner", "b"]), None);
    }

    const UNIONS: &str = "enum Kind { NUMBER, TEXT };
        union WithDefault switch (long) { case 1: double number; default: string other; };
        union ByZero switch (Kind) { case NUMBER: double number; case TEXT: string text; };
        union NoZero switch (octet) { case 1: long one; };
        @mutable struct M { WithDefault a; ByZero b; NoZero c; };";

    /// An `M` of [`UNIONS`] with every member left out.
    fn unions_left_out() -> Value {
        let mut w = Writer::new(0x13);
        let at = w.open();
        w.close(at);
        whole(&omgidl(UNIONS, "M"), &w.bytes())
    }

    // `#getComplexDeserInfoDefault` sets the discriminator to `undefined` when a union
    // has a `default:` case, and gives that case's member its default.
    #[test]
    fn decode_should_give_a_union_left_out_its_default_cases_default_and_no_discriminator() {
        assert_eq!(unions_left_out().to_json()["a"], json!({"other": ""}));
    }

    // Otherwise the discriminator is its type's zero, with the member that zero selects.
    #[test]
    fn decode_should_give_a_union_left_out_a_zero_discriminator_and_the_member_it_selects() {
        assert_eq!(
            unions_left_out().to_json()["b"],
            json!({"$discriminator": 0, "number": 0.0})
        );
    }

    #[test]
    fn decode_should_give_a_union_left_out_only_its_zero_when_no_case_takes_zero() {
        assert_eq!(
            unions_left_out().to_json()["c"],
            json!({"$discriminator": 0})
        );
    }

    // `readStructType` sets an optional member it did not read to `undefined`.
    #[test]
    fn decode_should_leave_out_an_optional_mutable_member_the_message_left_out() {
        let decoder = omgidl("@mutable struct M { long a; @optional long b; };", "M");
        let mut w = Writer::new(0x13);
        let at = w.open();
        w.member(2, 0).i32(3);
        w.close(at);

        let value = whole(&decoder, &w.bytes());

        assert_eq!(value.to_json(), json!({"a": 3}));
        assert_eq!(value.get("b"), None);
    }

    // `readUnionType`: a mutable union whose member is not there gives it its default.
    #[test]
    fn decode_should_give_a_mutable_unions_member_left_out_its_default() {
        let decoder = omgidl(
            "@mutable union U switch (long) { case 1: double number; }; struct S { U u; };",
            "S",
        );
        let mut w = Writer::new(0x07);
        let at = w.open();
        w.member(2, 0).i32(1);
        w.close(at);

        assert_eq!(
            whole(&decoder, &w.bytes()).to_json(),
            json!({"u": {"$discriminator": 1, "number": 0.0}})
        );
    }

    // `readUnionType` again, for an optional member: `undefined`.
    #[test]
    fn decode_should_leave_out_a_mutable_unions_optional_member_left_out() {
        let decoder = omgidl(
            "@mutable union U switch (long) { case 1: @optional double number; };
             struct S { U u; };",
            "S",
        );
        let mut w = Writer::new(0x07);
        let at = w.open();
        w.member(2, 0).i32(1);
        w.close(at);

        assert_eq!(
            whole(&decoder, &w.bytes()).to_json(),
            json!({"u": {"$discriminator": 1}})
        );
    }

    // Foxglove's reader reads on past the end here; this one leaves the member out, as an
    // appendable struct's missing members are.
    #[test]
    fn decode_should_leave_out_an_appendable_unions_member_its_writer_left_out() {
        let decoder = omgidl(
            "@appendable union U switch (octet) { case 1: long one; }; struct S { U u; long after; };",
            "S",
        );
        let mut w = Writer::new(0x07);
        let at = w.open();
        w.u8(1).close(at);
        w.i32(6);

        assert_eq!(
            whole(&decoder, &w.bytes()).to_json(),
            json!({"u": {"$discriminator": 1}, "after": 6})
        );
    }

    // `readOptionalFinalMember` gives `undefined` when the presence flag is clear.
    #[test]
    fn decode_should_leave_out_a_unions_optional_member_whose_presence_flag_is_clear() {
        let decoder = omgidl(
            "union U switch (long) { case 1: @optional long one; }; struct S { U u; };",
            "S",
        );
        let mut w = Writer::new(0x07);
        w.i32(1).u8(0);

        assert_eq!(
            whole(&decoder, &w.bytes()).to_json(),
            json!({"u": {"$discriminator": 1}})
        );
    }

    #[test]
    fn decode_should_refuse_defaults_too_large_for_the_message_without_making_them() {
        // Two million values for an eight-byte message. Were the guard broken this would
        // take some 80 MB, which this shared machine can spare; a larger array would not
        // show the guard any better.
        let decoder = omgidl("@mutable struct M { long big[2000000]; };", "M");
        let mut w = Writer::new(0x13);
        let at = w.open();
        w.close(at);

        let error = decoder.decode(&w.bytes()).unwrap_err();

        assert!(matches!(error, DecodeError::Malformed { .. }), "{error:?}");
    }

    #[test]
    fn decode_should_refuse_a_default_for_a_type_nested_in_itself() {
        let decoder = omgidl(
            "struct A; struct A { A a; }; @mutable struct M { A a; };",
            "M",
        );
        let mut w = Writer::new(0x13);
        let at = w.open();
        w.close(at);

        let error = decoder.decode(&w.bytes()).unwrap_err();

        assert!(matches!(error, DecodeError::Malformed { .. }), "{error:?}");
    }

    #[test]
    fn decode_should_refuse_a_member_header_claiming_more_than_its_struct_holds() {
        let decoder = omgidl(
            &format!("{MUTABLE} struct Holder {{ M m; long long after; }};"),
            "Holder",
        );
        let mut w = Writer::new(0x07);
        let at = w.open();
        // Twelve bytes claimed, in a struct of eight: the message holds them, the struct
        // does not.
        w.member(4, 0).u32(12);
        w.close(at);
        w.u32(1).u32(2).u32(3);

        let error = decoder.decode(&w.bytes()).unwrap_err();

        assert!(matches!(error, DecodeError::Malformed { .. }), "{error:?}");
    }

    // Foxglove's `readStructType` reads a mutable struct only where the encapsulation
    // header says the message uses member headers (`CdrReader.usesMemberHeader`): plain
    // CDR at the top is read in order, whatever the type declares.
    #[test]
    fn decode_should_read_a_mutable_top_type_in_order_when_the_encapsulation_says_plain_cdr() {
        let decoder = omgidl(MUTABLE, "M");
        let mut w = Writer::new(0x01);
        w.i32(1).f64(2.5).string("x").u32(1).i32(4);

        assert_eq!(
            whole(&decoder, &w.bytes()).to_json(),
            json!({"a": 1, "b": 2.5, "c": "x", "d": [4]})
        );
    }

    /// A decoder for a type of `fixtures/omgidl/xcdr1.idl`, which `fastcdr.cpp` writes with
    /// Fast-CDR, Fast DDS's serializer.
    fn fast_dds(root: &str) -> Decoder {
        Decoder::new("cdr", root, "omgidl", &fixture("omgidl/xcdr1.idl")).unwrap()
    }

    // Foxglove's `readOptionalFinalMember` reads an XCDR1 optional member behind a parameter
    // header (`CdrReader.memberHeaderV1`) and gives `undefined` for a length of 0. Fast-CDR
    // writes `present` behind a short header, `absent` as a header of length 0 and `far`
    // (`@id(20000)`) behind `PID_EXTENDED`, and counts alignment from the first byte of
    // each, so `after_present` and `pair.value` sit four bytes later than they would were it
    // counted from the message's start.
    #[test]
    fn decode_should_read_optional_members_as_fast_dds_writes_them_in_xcdr1() {
        let value = whole(
            &fast_dds("xcdr1::Optionals"),
            &fixture("omgidl/optionals_xcdr1.bin"),
        );

        assert_eq!(
            value.to_json(),
            json!({
                "present": 7, "after_present": 1.5, "after_absent": -2.0,
                "pair": {"tag": 9, "value": 0.25}, "numbers": [1, -2, 3], "far": 6.5,
                "tail": 42
            })
        );
        assert_eq!(value.get("absent"), None);
    }

    // Foxglove's `readStructType` reads an XCDR1 mutable struct by `memberHeaderV1` until
    // the sentinel. Fast-CDR writes the members in its own type's order, `inner`, `big` and
    // `inners` behind `PID_EXTENDED`, `gain` marked must-understand (read like any other, as
    // Foxglove reads it), a member `extra` the reader does not know (skipped), and no `note`
    // (optional, so left out). `missing` and `level`, which the writer's type lacks, are
    // given `getFieldDefault`'s zero and `@default`. Written in both byte orders.
    #[test]
    fn decode_should_read_a_mutable_struct_as_the_parameter_list_fast_dds_writes() {
        let decoder = fast_dds("xcdr1::Settings");
        for case in ["settings_xcdr1", "settings_xcdr1_be"] {
            let value = whole(&decoder, &fixture(&format!("omgidl/{case}.bin")));

            assert_eq!(
                value.to_json(),
                json!({
                    "gain": 0.5, "name": "arm", "pair": {"tag": 1, "value": 2.5},
                    "pairs": [{"tag": 2, "value": -1.0}, {"tag": 3, "value": 0.125}],
                    "kind": 2, "limit": 100, "missing": 0, "level": 3,
                    "big": u64::MAX, "inner": {"count": 4, "x": -0.25},
                    "inners": [{"count": 5, "x": 1.0}, {"count": -6, "x": 2.0}]
                }),
                "{case}"
            );
            assert_eq!(value.get("note"), None, "{case}");
        }
    }

    // Fast-CDR writes a mutable type as a parameter list wherever it sits, as DDS-XTypes
    // says, though the encapsulation header (plain CDR here) speaks for the top type alone.
    // Foxglove takes that header for every type inside and would read `inner` in order;
    // this reader follows the writer, as it does for XCDR2's headers. `after` is aligned
    // from the first byte of the last parameter, `inner.x`, as Fast-CDR writes it and
    // Foxglove counts. `unknown` selects a case the reader's union lacks: the member the
    // writer wrote for it is skipped, as `readUnionType` skips to the sentinel.
    #[test]
    fn decode_should_read_mutable_types_in_a_final_struct_as_fast_dds_writes_them() {
        let value = whole(
            &fast_dds("xcdr1::Holder"),
            &fixture("omgidl/holder_xcdr1.bin"),
        );

        assert_eq!(
            value.to_json(),
            json!({
                "inner": {"count": 2, "x": 1.5}, "after": -3.25,
                "choice": {"$discriminator": 1, "number": 6.5},
                "unknown": {"$discriminator": 9}, "last": 171
            })
        );
    }

    const OPTIONAL: &str = "struct S { @optional long a; octet after; };";

    // `readOptionalFinalMember` in XCDR1: the member behind its parameter header.
    #[test]
    fn decode_should_read_an_optional_member_behind_its_parameter_header_in_xcdr1() {
        let mut w = Writer::new(0x01);
        let at = w.parameter(0);
        w.i32(-5).end_parameter(at).u8(9);

        assert_eq!(
            whole(&omgidl(OPTIONAL, "S"), &w.bytes()).to_json(),
            json!({"a": -5, "after": 9})
        );
    }

    // `readOptionalFinalMember` gives `undefined` when the length is 0.
    #[test]
    fn decode_should_leave_out_an_optional_member_whose_parameter_length_is_zero_in_xcdr1() {
        let mut w = Writer::new(0x01);
        w.bare_parameter(0, 0).u8(9);

        let value = whole(&omgidl(OPTIONAL, "S"), &w.bytes());

        assert_eq!(value.to_json(), json!({"after": 9}));
        assert_eq!(value.get("a"), None);
    }

    // `memberHeaderV1` gives a sentinel a length of 0, which `readOptionalFinalMember` takes
    // as absent ("this can happen for absent optional members at the end of a struct").
    #[test]
    fn decode_should_take_a_sentinel_in_place_of_an_optional_member_as_absent_in_xcdr1() {
        let mut w = Writer::new(0x01);
        w.sentinel().u8(9);

        assert_eq!(
            whole(&omgidl(OPTIONAL, "S"), &w.bytes()).to_json(),
            json!({"after": 9})
        );
    }

    // Fast-CDR counts alignment from the first byte of the member a parameter header
    // placed, and goes on counting from there after it ("Don't POP(origin)"); Foxglove's
    // `memberHeaderV1` resets its origin there and never restores it.
    #[test]
    fn decode_should_count_alignment_from_the_last_parameters_first_byte_in_xcdr1() {
        let decoder = omgidl("struct S { @optional long a; double b; };", "S");
        let mut w = Writer::new(0x01);
        let at = w.parameter(0);
        w.i32(1).end_parameter(at).f64(2.5);
        // Header, `a`, four bytes of padding, `b`: from the message's start, `b` would need
        // none.
        assert_eq!(w.bytes().len(), 4 + 4 + 4 + 4 + 8);

        assert_eq!(
            whole(&decoder, &w.bytes()).to_json(),
            json!({"a": 1, "b": 2.5})
        );
    }

    #[test]
    fn decode_should_read_a_parameter_named_by_pid_extended_in_xcdr1() {
        let decoder = omgidl("@mutable struct M { @id(20000) long far; };", "M");
        let mut w = Writer::new(0x03);
        // `PID_EXTENDED`, its length of 8, then the member's id and length.
        w.u16(0x3f01).u16(8).u32(20000).u32(4);
        w.origin = w.data.len();
        w.i32(12).sentinel();

        assert_eq!(whole(&decoder, &w.bytes()).to_json(), json!({"far": 12}));
    }

    const PARAMETERS: &str =
        "@mutable struct M { long a; @id(5) double b; string c; @optional long d; };";

    // `readStructType` finds each member by its id, wherever it is.
    #[test]
    fn decode_should_read_xcdr1_parameters_by_id_in_any_order() {
        let mut w = Writer::new(0x03);
        let at = w.parameter(6);
        w.string("hi").end_parameter(at);
        let at = w.parameter(5);
        w.f64(2.5).end_parameter(at);
        let at = w.parameter(7);
        w.i32(8).end_parameter(at);
        let at = w.parameter(0);
        w.i32(-4).end_parameter(at);
        w.sentinel();

        assert_eq!(
            whole(&omgidl(PARAMETERS, "M"), &w.bytes()).to_json(),
            json!({"a": -4, "b": 2.5, "c": "hi", "d": 8})
        );
    }

    // `readStructType` seeks past a member whose id it does not know.
    #[test]
    fn decode_should_skip_xcdr1_parameters_it_does_not_know() {
        let mut w = Writer::new(0x03);
        let at = w.parameter(77);
        w.u8(1).u8(2).u8(3).end_parameter(at);
        let at = w.parameter(0);
        w.i32(11).end_parameter(at);
        w.sentinel();

        assert_eq!(
            whole(&omgidl(PARAMETERS, "M"), &w.bytes()).to_json(),
            json!({"a": 11, "b": 0.0, "c": ""})
        );
    }

    // As in XCDR2, `readStructType` gives a member it did not read `getFieldDefault`'s
    // default, or `undefined` if optional.
    #[test]
    fn decode_should_give_xcdr1_parameters_left_out_their_defaults() {
        let mut w = Writer::new(0x03);
        w.sentinel();

        let value = whole(&omgidl(PARAMETERS, "M"), &w.bytes());

        assert_eq!(value.to_json(), json!({"a": 0, "b": 0.0, "c": ""}));
        assert_eq!(value.get("d"), None);
    }

    #[test]
    fn decode_should_read_a_sequence_of_xcdr1_mutable_structs_that_carry_no_members() {
        // Two sentinels in eight bytes: a mutable struct may carry nothing, so its members'
        // sizes are no lower bound on its own.
        let decoder = omgidl(
            "@mutable struct P { long long a; double b; }; struct S { sequence<P> ps; };",
            "S",
        );
        let mut w = Writer::new(0x01);
        w.u32(2).sentinel().sentinel();

        assert_eq!(
            whole(&decoder, &w.bytes()).to_json(),
            json!({"ps": [{"a": 0, "b": 0.0}, {"a": 0, "b": 0.0}]})
        );
    }

    #[test]
    fn decode_should_refuse_a_parameter_list_that_ends_without_its_sentinel() {
        let mut w = Writer::new(0x03);
        let at = w.parameter(0);
        w.i32(1).end_parameter(at);

        let error = omgidl(PARAMETERS, "M").decode(&w.bytes()).unwrap_err();

        assert!(matches!(error, DecodeError::TooShort { .. }), "{error:?}");
    }

    // `memberHeaderV1` throws on an id above the sentinel's.
    #[test]
    fn decode_should_refuse_a_reserved_parameter_id_as_foxglove_does() {
        let mut w = Writer::new(0x03);
        w.bare_parameter(0x3f03, 0).sentinel();

        let error = omgidl(PARAMETERS, "M").decode(&w.bytes()).unwrap_err();

        assert!(matches!(error, DecodeError::Unreadable(_)), "{error:?}");
    }

    // `memberHeaderV1` throws on the implementation-specific flag.
    #[test]
    fn decode_should_refuse_a_vendor_specific_parameter_as_foxglove_does() {
        let mut w = Writer::new(0x03);
        w.bare_parameter(0x8000, 0).sentinel();

        let error = omgidl(PARAMETERS, "M").decode(&w.bytes()).unwrap_err();

        assert!(matches!(error, DecodeError::Unreadable(_)), "{error:?}");
    }

    #[test]
    fn decode_should_refuse_a_parameter_claiming_more_than_the_message_holds() {
        // The last thing read, so nothing after it would notice.
        let decoder = omgidl("struct S { @optional long a; };", "S");
        let mut w = Writer::new(0x01);
        w.bare_parameter(0, 100).i32(1);

        let error = decoder.decode(&w.bytes()).unwrap_err();

        assert!(matches!(error, DecodeError::TooShort { .. }), "{error:?}");
    }

    #[test]
    fn decode_should_refuse_a_member_running_past_its_parameter_length() {
        let mut w = Writer::new(0x03);
        // `c`, a string of seven bytes with its length, in a parameter of four.
        w.bare_parameter(6, 4).string("hi").sentinel();

        let error = omgidl(PARAMETERS, "M").decode(&w.bytes()).unwrap_err();

        assert!(matches!(error, DecodeError::Malformed { .. }), "{error:?}");
    }

    const PARAMETER_UNION: &str = "@mutable union U switch (long) {
            case 1: double number; case 2: @optional string text;
        };
        struct S { U u; octet after; };";

    /// An `S` of [`PARAMETER_UNION`] whose union holds the discriminator `label` and then
    /// what `member` writes, before its sentinel.
    fn parameter_union(label: i32, member: impl FnOnce(&mut Writer)) -> Value {
        let mut w = Writer::new(0x01);
        let at = w.parameter(0);
        w.i32(label).end_parameter(at);
        member(&mut w);
        w.sentinel().u8(9);
        whole(&omgidl(PARAMETER_UNION, "S"), &w.bytes())
    }

    // `readUnionType` in XCDR1: the discriminator behind one parameter header, the member
    // behind the next.
    #[test]
    fn decode_should_read_an_xcdr1_mutable_unions_member_behind_its_parameter_header() {
        let value = parameter_union(1, |w| {
            let at = w.parameter(1);
            w.f64(2.5).end_parameter(at);
        });

        assert_eq!(
            value.to_json(),
            json!({"u": {"$discriminator": 1, "number": 2.5}, "after": 9})
        );
    }

    // `readUnionType` gives the member its default when the sentinel stands in its place.
    #[test]
    fn decode_should_give_an_xcdr1_mutable_unions_member_left_out_its_default() {
        assert_eq!(
            parameter_union(1, |_| {}).to_json(),
            json!({"u": {"$discriminator": 1, "number": 0.0}, "after": 9})
        );
    }

    // ...and `undefined` if it is optional.
    #[test]
    fn decode_should_leave_out_an_xcdr1_mutable_unions_optional_member_left_out() {
        assert_eq!(
            parameter_union(2, |_| {}).to_json(),
            json!({"u": {"$discriminator": 2}, "after": 9})
        );
    }

    // `readUnionType` skips every parameter to the sentinel when no case is selected.
    #[test]
    fn decode_should_skip_an_xcdr1_mutable_unions_parameters_when_no_case_is_selected() {
        let value = parameter_union(7, |w| {
            let at = w.parameter(3);
            w.i32(1).end_parameter(at);
        });

        assert_eq!(
            value.to_json(),
            json!({"u": {"$discriminator": 7}, "after": 9})
        );
    }

    // Foxglove's `readUnionType` reads the sentinel straight after the member, and would
    // read on from the wrong place here; this reader skips the parameter, as a mutable
    // struct's members it does not know are skipped.
    #[test]
    fn decode_should_skip_parameters_after_an_xcdr1_mutable_unions_member() {
        let value = parameter_union(1, |w| {
            let at = w.parameter(1);
            w.f64(2.5).end_parameter(at);
            let at = w.parameter(9);
            w.u8(1).end_parameter(at);
        });

        assert_eq!(
            value.to_json(),
            json!({"u": {"$discriminator": 1, "number": 2.5}, "after": 9})
        );
    }

    #[test]
    fn decode_should_refuse_an_xcdr1_mutable_union_without_its_discriminator() {
        let mut w = Writer::new(0x01);
        w.sentinel().u8(9);

        let error = omgidl(PARAMETER_UNION, "S").decode(&w.bytes()).unwrap_err();

        assert!(matches!(error, DecodeError::Malformed { .. }), "{error:?}");
    }

    // `readOptionalFinalMember` (`@foxglove/omgidl-serialization`, MessageReader.ts) reads
    // a present member and gives `undefined` for an absent one, so it is left out.
    #[test]
    fn decode_should_read_an_optional_member_behind_its_presence_flag_in_xcdr2() {
        let decoder = omgidl("struct S { @optional long a; @optional long b; };", "S");
        let mut w = Writer::new(0x07);
        w.u8(0).u8(1).i32(42);

        let value = whole(&decoder, &w.bytes());

        assert_eq!(value.to_json(), json!({"b": 42}));
        assert_eq!(value.get("a"), None);
    }

    #[test]
    fn decode_should_read_a_delimiter_header_before_a_sequence_of_strings_in_xcdr2() {
        let decoder = omgidl(
            "struct S { sequence<string> names; sequence<long> numbers; };",
            "S",
        );
        let mut w = Writer::new(0x07);
        let at = w.open();
        w.u32(2).string("a").string("bc").close(at);
        // A sequence of primitives has none.
        w.u32(1).i32(5);

        assert_eq!(
            whole(&decoder, &w.bytes()).to_json(),
            json!({"names": ["a", "bc"], "numbers": [5]})
        );
    }

    #[test]
    fn decode_should_read_no_delimiter_header_before_a_ros2_sequence_of_strings_in_xcdr2() {
        // As Foxglove's ROS 2 reader does (`@foxglove/rosmsg2-serialization` 2.0.3,
        // `MessageReader.ts`): the count, then the strings.
        let decoder = Decoder::new(
            "cdr",
            "pkg/msg/S",
            "ros2msg",
            b"string[] names\nint32[] numbers\n",
        )
        .unwrap();
        let mut w = Writer::new(0x07);
        w.u32(2).string("a").string("bc").u32(1).i32(5);

        assert_eq!(
            whole(&decoder, &w.bytes()).to_json(),
            json!({"names": ["a", "bc"], "numbers": [5]})
        );
    }

    #[test]
    fn decode_should_read_no_delimiter_header_before_a_ros2idl_sequence_of_strings_in_xcdr2() {
        // Foxglove reads `ros2idl` with the same ROS 2 reader as `ros2msg`.
        let decoder = Decoder::new(
            "cdr",
            "pkg/msg/S",
            "ros2idl",
            b"module pkg { module msg { struct S { sequence<string> names; sequence<int32> numbers; }; }; };",
        )
        .unwrap();
        let mut w = Writer::new(0x07);
        w.u32(2).string("a").string("bc").u32(1).i32(5);

        assert_eq!(
            whole(&decoder, &w.bytes()).to_json(),
            json!({"names": ["a", "bc"], "numbers": [5]})
        );
    }

    #[test]
    fn decode_should_read_no_delimiter_headers_in_xcdr1() {
        let decoder = omgidl(
            &format!("{POINT} struct S {{ sequence<string> names; Point p; }};"),
            "S",
        );
        let mut w = Writer::new(0x01);
        w.u32(1).string("a").f64(1.0).f64(2.0);

        assert_eq!(
            whole(&decoder, &w.bytes()).to_json(),
            json!({"names": ["a"], "p": {"x": 1.0, "y": 2.0}})
        );
    }

    #[test]
    fn decode_should_align_a_double_to_eight_after_a_string_in_xcdr1() {
        let decoder = omgidl("struct S { string a; double b; };", "S");
        let mut w = Writer::new(0x01);
        // "abc\0" ends at 8; "abcd\0" would end at 9 and need seven bytes of padding.
        w.string("abcd").f64(0.25);

        assert_eq!(
            whole(&decoder, &w.bytes()).to_json(),
            json!({"a": "abcd", "b": 0.25})
        );
    }

    const EITHER: &str = "enum Kind { NUMBER, TEXT, NOTHING };
        union Either switch (Kind) { case NUMBER: double number; case TEXT: string text; };
        struct S { Either a; Either b; Either c; };";

    #[test]
    fn decode_should_read_the_union_member_its_discriminator_selects() {
        let decoder = omgidl(EITHER, "S");
        let mut w = Writer::new(0x01);
        w.u32(0).f64(1.5);
        w.u32(1).string("x");
        w.u32(2);

        assert_eq!(
            whole(&decoder, &w.bytes()).to_json(),
            json!({
                "a": {"$discriminator": 0, "number": 1.5},
                "b": {"$discriminator": 1, "text": "x"},
                "c": {"$discriminator": 2}
            })
        );
    }

    #[test]
    fn decode_should_read_the_default_case_when_no_label_matches() {
        let decoder = omgidl(
            "union U switch (long) { case 1: long one; default: string other; }; struct S { U u; };",
            "S",
        );
        let mut w = Writer::new(0x01);
        w.i32(9).string("else");

        assert_eq!(
            whole(&decoder, &w.bytes()).to_json(),
            json!({"u": {"$discriminator": 9, "other": "else"}})
        );
    }

    #[test]
    fn decode_should_read_an_appendable_union_behind_its_delimiter_header() {
        let decoder = omgidl(
            "@appendable union U switch (octet) { case 1: long one; }; struct S { U u; long after; };",
            "S",
        );
        let mut w = Writer::new(0x07);
        let at = w.open();
        w.u8(1).i32(5).close(at).i32(6);

        assert_eq!(
            whole(&decoder, &w.bytes()).to_json(),
            json!({"u": {"$discriminator": 1, "one": 5}, "after": 6})
        );
    }

    #[test]
    fn decode_should_read_an_enum_in_as_few_bytes_as_its_bit_bound_in_xcdr2() {
        let decoder = omgidl(
            "@bit_bound(8) enum Small { A, B }; struct S { Small s; octet after; };",
            "S",
        );
        assert_eq!(
            whole(&decoder, &Writer::new(0x07).u8(1).u8(9).bytes()).to_json(),
            json!({"s": 1, "after": 9})
        );
    }

    #[test]
    fn decode_should_read_an_enum_in_four_bytes_in_xcdr1_whatever_its_bit_bound() {
        let decoder = omgidl(
            "@bit_bound(8) enum Small { A, B }; struct S { Small s; octet after; };",
            "S",
        );
        assert_eq!(
            whole(&decoder, &Writer::new(0x01).u32(1).u8(9).bytes()).to_json(),
            json!({"s": 1, "after": 9})
        );
    }

    #[test]
    fn decode_should_nest_an_array_of_several_dimensions() {
        let decoder = omgidl("struct S { short m[2][3]; octet b[2][2]; };", "S");
        let mut w = Writer::new(0x01);
        for v in 1..=6u16 {
            w.align(2);
            w.data.extend_from_slice(&v.to_le_bytes());
        }
        w.u8(1).u8(2).u8(3).u8(4);

        let value = whole(&decoder, &w.bytes());

        assert_eq!(value.to_json()["m"], json!([[1, 2, 3], [4, 5, 6]]));
        assert_eq!(
            value.get("b"),
            Some(&Value::Array(vec![
                Value::Bytes(vec![1, 2]),
                Value::Bytes(vec![3, 4])
            ]))
        );
    }

    #[test]
    fn decode_should_refuse_a_type_nested_in_itself_rather_than_recurse_forever() {
        let decoder = omgidl("struct A; struct A { A a; };", "A");
        let error = decoder.decode(&[0x00, 0x01, 0x00, 0x00]).unwrap_err();
        assert!(matches!(error, DecodeError::Malformed { .. }), "{error:?}");
    }
}
