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
//! writer wrote. A member the message does not carry, at the end of an appendable type,
//! absent from a mutable one or optional and not present, becomes [`Value::Null`].

use std::sync::Arc;

use crate::definition::Primitive;
use crate::schema::{Aggregate, DISCRIMINATOR, Extensibility, Member, Schema, Struct, Ty, Union};
use crate::{DecodeError, Value};

/// A sequence of things that take no bytes (empty ROS 1 messages) may not claim more
/// than this many, so a corrupt count cannot make the decoder spin.
const MOST_EMPTY_ELEMENTS: usize = 1 << 20;

/// Types nest no deeper than this. A valid schema cannot nest a type in itself without a
/// sequence between, but a schema is not trusted to be valid.
const DEEPEST: usize = 100;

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
    /// Where alignment is counted from: after CDR's header.
    base: usize,
    /// The largest alignment: 8 in XCDR1, 4 in XCDR2, none in ROS 1.
    most_align: usize,
    /// CDR strings carry a closing NUL in their length.
    nul: bool,
    xcdr2: bool,
    /// The top type's extensibility, as the encapsulation header states it (XCDR2 only).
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
        // (0x10 to 0x15). Both are in use.
        let (xcdr2, stated) = match representation {
            0x00 | 0x01 => (false, None),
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

/// A member as its member header places it.
struct Placed {
    id: u32,
    start: usize,
    end: usize,
}

struct Reader<'s> {
    schema: &'s Schema,
    ros1: bool,
    xcdr2: bool,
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

    fn extensibility(
        &self,
        declared: Extensibility,
        stated: Option<Extensibility>,
    ) -> Extensibility {
        if self.xcdr2 {
            stated.unwrap_or(declared)
        } else {
            declared
        }
    }

    fn structure(
        &self,
        cursor: &mut Cursor<'_>,
        s: &Struct,
        stated: Option<Extensibility>,
        depth: usize,
    ) -> Result<Value, DecodeError> {
        match self.extensibility(s.extensibility, stated) {
            Extensibility::Mutable if !self.xcdr2 => Err(DecodeError::Unreadable(format!(
                "`{}`, a mutable type in XCDR1 (a parameter list),",
                s.name
            ))),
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
                "`{name}` ran past the end its delimiter header gave, byte {end}"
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
            let value = match end {
                // An older writer's message, without the members appended since.
                Some(end) if cursor.pos >= end => Value::Null,
                _ if member.optional => self.optional(cursor, member, depth)?,
                _ => self.ty(cursor, &member.ty, &member.name, depth)?,
            };
            fields.push((Arc::clone(&member.name), value));
        }
        Ok(Value::Message(fields))
    }

    fn optional(
        &self,
        cursor: &mut Cursor<'_>,
        member: &Member,
        depth: usize,
    ) -> Result<Value, DecodeError> {
        if !self.xcdr2 {
            return Err(DecodeError::Unreadable(format!(
                "`{}`, an optional member in XCDR1,",
                member.name
            )));
        }
        if cursor.fixed::<1>(&member.name)?[0] == 0 {
            return Ok(Value::Null);
        }
        self.ty(cursor, &member.ty, &member.name, depth)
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
            // A member this schema does not know is skipped, as XTypes asks.
            if let Some(index) = s.members.iter().position(|m| m.id == placed.id) {
                let member = &s.members[index];
                cursor.pos = placed.start;
                let value = self.ty(cursor, &member.ty, &member.name, depth)?;
                self.close(cursor, placed.end, &member.name)?;
                values[index] = Some(value);
            }
            cursor.pos = placed.end;
        }
        Ok(Value::Message(
            s.members
                .iter()
                .zip(values)
                .map(|(m, v)| (Arc::clone(&m.name), v.unwrap_or(Value::Null)))
                .collect(),
        ))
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

    fn union(
        &self,
        cursor: &mut Cursor<'_>,
        u: &Union,
        stated: Option<Extensibility>,
        depth: usize,
    ) -> Result<Value, DecodeError> {
        let extensibility = self.extensibility(u.extensibility, stated);
        let mutable = match extensibility {
            Extensibility::Mutable if !self.xcdr2 => {
                return Err(DecodeError::Unreadable(format!(
                    "`{}`, a mutable union in XCDR1,",
                    u.name
                )));
            }
            Extensibility::Mutable => true,
            _ => false,
        };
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
        let label = match discriminator {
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
        let mut fields = vec![(Arc::from(DISCRIMINATOR), discriminator)];
        let case = u
            .cases
            .iter()
            .find(|c| c.labels.contains(&label))
            .or_else(|| u.cases.iter().find(|c| c.default));
        if let Some(case) = case {
            let member = &case.member;
            let value = match end {
                Some(end) if cursor.pos >= end => Value::Null,
                Some(end) if mutable => {
                    let placed = self.member_header(cursor, end, &u.name)?;
                    cursor.pos = placed.start;
                    let value = self.ty(cursor, &member.ty, &member.name, depth)?;
                    self.close(cursor, placed.end, &member.name)?;
                    value
                }
                _ if member.optional => self.optional(cursor, member, depth)?,
                _ => self.ty(cursor, &member.ty, &member.name, depth)?,
            };
            fields.push((Arc::clone(&member.name), value));
        }
        if let Some(end) = end {
            self.close(cursor, end, &u.name)?;
        }
        Ok(Value::Message(fields))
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
                    if self.xcdr2 && u.extensibility != Extensibility::Final {
                        4
                    } else {
                        self.min_size(&u.discriminator, depth + 1)
                    }
                }
                Some(Aggregate::Struct(s)) => {
                    if self.xcdr2 && s.extensibility != Extensibility::Final {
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
            Primitive::Time => {
                let sec = u32::from_le_bytes(cursor.fixed(name)?);
                let nsec = u32::from_le_bytes(cursor.fixed(name)?);
                Value::time(i64::from(sec), nsec)
            }
            Primitive::Duration => {
                let sec = i32::from_le_bytes(cursor.fixed(name)?);
                let nsec = u32::from_le_bytes(cursor.fixed(name)?);
                Value::time(i64::from(sec), nsec)
            }
        })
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
    }

    impl Writer {
        fn new(representation: u8) -> Self {
            let xcdr2 = representation >= 0x06;
            Self {
                data: vec![0x00, representation, 0x00, 0x00],
                most_align: if xcdr2 { 4 } else { 8 },
            }
        }

        fn align(&mut self, size: usize) -> &mut Self {
            let align = size.min(self.most_align);
            while !(self.data.len() - 4).is_multiple_of(align) {
                self.data.push(0xee);
            }
            self
        }

        fn u8(&mut self, v: u8) -> &mut Self {
            self.data.push(v);
            self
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
        for (case, root) in [
            ("primitives_xcdr1", "fixture::Primitives"),
            ("primitives_xcdr2", "fixture::Primitives"),
            ("reading_xcdr2", "fixture::Reading"),
            ("status_xcdr2", "fixture::Status"),
            ("default_case_xcdr2", "fixture::Reading"),
        ] {
            let decoder = Decoder::new("cdr", root, "omgidl", &schema).unwrap();
            let data = fixture(&format!("omgidl/{case}.bin"));
            let expected: serde_json::Value =
                serde_json::from_slice(&fixture(&format!("omgidl/{case}.json"))).unwrap();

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

    #[test]
    fn decode_should_give_null_for_members_an_older_appendable_writer_left_out() {
        let decoder = omgidl(POINT, "Point");
        let mut w = Writer::new(0x15);
        let at = w.open();
        w.f64(1.5).close(at);

        assert_eq!(
            whole(&decoder, &w.bytes()).to_json(),
            json!({"x": 1.5, "y": null})
        );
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
            json!({"a": null, "b": null, "c": "hi", "d": [1, 2]})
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
            json!({"a": 11, "b": null, "c": null, "d": null})
        );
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

    #[test]
    fn decode_should_refuse_a_mutable_type_in_xcdr1() {
        let decoder = omgidl(MUTABLE, "M");
        let error = decoder
            .decode(&Writer::new(0x01).i32(1).bytes())
            .unwrap_err();
        assert!(matches!(error, DecodeError::Unreadable(_)), "{error:?}");
    }

    #[test]
    fn decode_should_read_an_optional_member_behind_its_presence_flag_in_xcdr2() {
        let decoder = omgidl("struct S { @optional long a; @optional long b; };", "S");
        let mut w = Writer::new(0x07);
        w.u8(0).u8(1).i32(42);

        assert_eq!(
            whole(&decoder, &w.bytes()).to_json(),
            json!({"a": null, "b": 42})
        );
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
