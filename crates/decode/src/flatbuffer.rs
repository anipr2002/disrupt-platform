//! FlatBuffers (`flatbuffer` messages, `flatbuffer` schemas), read without `unsafe`.
//!
//! The schema is a binary reflection schema, `.bfbs`, as `flatc --schema -b` writes it: a
//! flatbuffer of `reflection.fbs` listing every table, struct and enum, with each field's
//! type, its id and where it is. The schema name is the table's full name,
//! `foxglove.RawImage`. Google's reader of these is built on `unsafe`, which this
//! workspace forbids, so both the schema and the messages are read here, every offset and
//! length checked against the bytes before it is followed.
//!
//! A message is read as Foxglove reads it, through `flatbuffers_reflection`'s
//! `Parser.toObjectLambda` with `readDefaults` (parseFlatbufferSchema.ts in Foxglove's
//! `mcap-support`): fields in the order of their ids, which is the order the schema
//! declares them unless ids were given, deprecated ones too; a scalar the message left out
//! has the schema's default, or is [`Value::Null`] if the schema makes it optional
//! (`= null`); a string, struct, table, vector or union the message left out is left out
//! of the value; a vector of `ubyte` is [`Value::Bytes`]; an enum is its number; a union
//! is the table it holds, beside the `_type` field that says which, and a NONE in a vector
//! of unions is [`Value::Null`].
//!
//! A flatbuffer may point several times at the same table, so a small message could ask
//! for a huge tree. Each table read costs one from a budget as large as the message's
//! length, and tables nest no deeper than [`DEEPEST`].

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Arc;

use crate::definition::{Constant, Definitions, Field, FieldType, MessageType, Primitive, Repeat};
use crate::{DecodeError, Value};

/// Tables nest no deeper than this, as in FlatBuffers' own verifier.
const DEEPEST: usize = 64;

/// The kinds of value `reflection.fbs` names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Base {
    None,
    UType,
    Bool,
    Byte,
    UByte,
    Short,
    UShort,
    Int,
    UInt,
    Long,
    ULong,
    Float,
    Double,
    String,
    Vector,
    Obj,
    Union,
    Array,
    Vector64,
}

impl Base {
    fn from_byte(b: i8) -> Option<Self> {
        Some(match b {
            0 => Base::None,
            1 => Base::UType,
            2 => Base::Bool,
            3 => Base::Byte,
            4 => Base::UByte,
            5 => Base::Short,
            6 => Base::UShort,
            7 => Base::Int,
            8 => Base::UInt,
            9 => Base::Long,
            10 => Base::ULong,
            11 => Base::Float,
            12 => Base::Double,
            13 => Base::String,
            14 => Base::Vector,
            15 => Base::Obj,
            16 => Base::Union,
            17 => Base::Array,
            18 => Base::Vector64,
            _ => return None,
        })
    }

    /// Bytes a scalar takes, or `None` if this is not a scalar.
    fn scalar_size(self) -> Option<usize> {
        Some(match self {
            Base::UType | Base::Bool | Base::Byte | Base::UByte => 1,
            Base::Short | Base::UShort => 2,
            Base::Int | Base::UInt | Base::Float => 4,
            Base::Long | Base::ULong | Base::Double => 8,
            _ => return None,
        })
    }

    fn primitive(self) -> Option<Primitive> {
        Some(match self {
            Base::Bool => Primitive::Bool,
            Base::Byte => Primitive::Int8,
            Base::UType | Base::UByte => Primitive::UInt8,
            Base::Short => Primitive::Int16,
            Base::UShort => Primitive::UInt16,
            Base::Int => Primitive::Int32,
            Base::UInt => Primitive::UInt32,
            Base::Long => Primitive::Int64,
            Base::ULong => Primitive::UInt64,
            Base::Float => Primitive::Float32,
            Base::Double => Primitive::Float64,
            Base::String => Primitive::String,
            _ => return None,
        })
    }
}

/// A field's type, as `reflection.Type` gives it.
#[derive(Debug, Clone, Copy)]
struct Type {
    base: Base,
    /// The element of a vector or array.
    element: Base,
    /// The object of a table or struct; the enum of a union, or of an integer that is one.
    index: Option<usize>,
    fixed_length: usize,
    element_size: usize,
}

#[derive(Debug, Clone)]
struct ReflectedField {
    name: Arc<str>,
    ty: Type,
    id: u16,
    /// Where it is: its vtable slot in a table, its byte offset in a struct.
    offset: u16,
    default_integer: i64,
    default_real: f64,
    optional: bool,
}

#[derive(Debug, Clone)]
struct Object {
    name: String,
    /// In the order of their ids.
    fields: Vec<ReflectedField>,
    is_struct: bool,
    bytesize: usize,
}

#[derive(Debug, Clone)]
struct Enum {
    /// Each value's name and number, and for a union the object it holds.
    values: Vec<(String, i64, Option<usize>)>,
    underlying: Base,
}

/// A reflection schema, read.
#[derive(Debug)]
pub(crate) struct FlatBuffer {
    objects: Vec<Object>,
    enums: Vec<Enum>,
    root: usize,
}

/// A flatbuffer's bytes, read only through checked offsets.
#[derive(Clone, Copy)]
struct Buf<'a> {
    data: &'a [u8],
    /// Whether these bytes are a schema, which decides what a fault is called.
    schema: bool,
}

/// A table: where it is, and its vtable.
#[derive(Clone, Copy)]
struct Table {
    pos: usize,
    vtable: usize,
    vtable_len: usize,
}

impl<'a> Buf<'a> {
    fn fault(&self, at: usize, reason: impl Into<String>) -> DecodeError {
        if self.schema {
            DecodeError::Schema(format!("byte {at}: {}", reason.into()))
        } else {
            DecodeError::Malformed {
                at,
                reason: reason.into(),
            }
        }
    }

    fn bytes(&self, at: usize, len: usize) -> Result<&'a [u8], DecodeError> {
        at.checked_add(len)
            .and_then(|end| self.data.get(at..end))
            .ok_or_else(|| {
                self.fault(
                    at,
                    format!(
                        "{len} bytes needed, {} left",
                        self.data.len().saturating_sub(at)
                    ),
                )
            })
    }

    fn array<const N: usize>(&self, at: usize) -> Result<[u8; N], DecodeError> {
        let mut out = [0u8; N];
        out.copy_from_slice(self.bytes(at, N)?);
        Ok(out)
    }

    fn u8(&self, at: usize) -> Result<u8, DecodeError> {
        Ok(self.array::<1>(at)?[0])
    }

    fn u16(&self, at: usize) -> Result<u16, DecodeError> {
        self.array(at).map(u16::from_le_bytes)
    }

    fn u32(&self, at: usize) -> Result<u32, DecodeError> {
        self.array(at).map(u32::from_le_bytes)
    }

    fn i32(&self, at: usize) -> Result<i32, DecodeError> {
        self.array(at).map(i32::from_le_bytes)
    }

    /// Where the offset stored at `at` points.
    fn follow(&self, at: usize) -> Result<usize, DecodeError> {
        let offset = self.u32(at)? as usize;
        at.checked_add(offset)
            .filter(|&to| to < self.data.len())
            .ok_or_else(|| self.fault(at, format!("an offset of {offset} points past the end")))
    }

    fn table(&self, pos: usize) -> Result<Table, DecodeError> {
        let back = i64::from(self.i32(pos)?);
        let vtable = i64::try_from(pos)
            .ok()
            .map(|pos| pos - back)
            .and_then(|v| usize::try_from(v).ok())
            .ok_or_else(|| self.fault(pos, "a table's vtable is before the start"))?;
        let vtable_len = usize::from(self.u16(vtable)?);
        if vtable_len < 4 || vtable_len % 2 != 0 {
            return Err(self.fault(vtable, format!("a vtable cannot be {vtable_len} bytes")));
        }
        self.bytes(vtable, vtable_len)?;
        Ok(Table {
            pos,
            vtable,
            vtable_len,
        })
    }

    /// Where a table's field is, given its vtable slot, if the table has it.
    fn field(&self, table: Table, slot: u16) -> Result<Option<usize>, DecodeError> {
        let slot = usize::from(slot);
        if slot + 2 > table.vtable_len {
            return Ok(None);
        }
        match self.u16(table.vtable + slot)? {
            0 => Ok(None),
            offset => Ok(Some(table.pos + usize::from(offset))),
        }
    }

    /// A field by its id, as a schema's own tables are read.
    fn field_by_id(&self, table: Table, id: u16) -> Result<Option<usize>, DecodeError> {
        self.field(table, 4 + 2 * id)
    }

    /// A vector at `at`: where its first element is, and how many there are of `each`
    /// bytes, checked against what is left.
    fn vector(&self, at: usize, each: usize) -> Result<(usize, usize), DecodeError> {
        let len = self.u32(at)? as usize;
        let start = at + 4;
        self.bytes(start, len.saturating_mul(each))?;
        Ok((start, len))
    }

    fn string(&self, at: usize) -> Result<String, DecodeError> {
        let len = self.u32(at)? as usize;
        Ok(String::from_utf8_lossy(self.bytes(at + 4, len)?).into_owned())
    }
}

/// Reading `reflection.fbs`'s own tables.
impl Buf<'_> {
    fn schema_string(&self, table: Table, id: u16) -> Result<Option<String>, DecodeError> {
        self.field_by_id(table, id)?
            .map(|at| self.follow(at).and_then(|s| self.string(s)))
            .transpose()
    }

    fn schema_tables(&self, table: Table, id: u16) -> Result<Vec<Table>, DecodeError> {
        let Some(at) = self.field_by_id(table, id)? else {
            return Ok(Vec::new());
        };
        let (start, len) = self.vector(self.follow(at)?, 4)?;
        (0..len)
            .map(|i| self.follow(start + 4 * i).and_then(|t| self.table(t)))
            .collect()
    }

    fn schema_table(&self, table: Table, id: u16) -> Result<Option<Table>, DecodeError> {
        self.field_by_id(table, id)?
            .map(|at| self.follow(at).and_then(|t| self.table(t)))
            .transpose()
    }

    fn schema_scalar<const N: usize>(
        &self,
        table: Table,
        id: u16,
    ) -> Result<Option<[u8; N]>, DecodeError> {
        self.field_by_id(table, id)?
            .map(|at| self.array::<N>(at))
            .transpose()
    }

    fn schema_type(&self, table: Table) -> Result<Type, DecodeError> {
        let base = |id| -> Result<Base, DecodeError> {
            let byte = self.schema_scalar::<1>(table, id)?.map_or(0, |[b]| b as i8);
            Base::from_byte(byte)
                .ok_or_else(|| self.fault(table.pos, format!("no base type {byte}")))
        };
        let index = self
            .schema_scalar::<4>(table, 2)?
            .map_or(-1, i32::from_le_bytes);
        Ok(Type {
            base: base(0)?,
            element: base(1)?,
            index: usize::try_from(index).ok(),
            fixed_length: usize::from(
                self.schema_scalar::<2>(table, 3)?
                    .map_or(0, u16::from_le_bytes),
            ),
            element_size: self
                .schema_scalar::<4>(table, 5)?
                .map_or(0, u32::from_le_bytes) as usize,
        })
    }
}

impl FlatBuffer {
    /// Reads a reflection schema and finds the table named `name` in it.
    pub(crate) fn new(name: &str, schema: &[u8]) -> Result<(Self, Definitions), DecodeError> {
        let buf = Buf {
            data: schema,
            schema: true,
        };
        let root = buf.table(buf.follow(0)?)?;
        let mut objects = Vec::new();
        for table in buf.schema_tables(root, 0)? {
            let mut fields = Vec::new();
            for field in buf.schema_tables(table, 1)? {
                let ty = buf
                    .schema_table(field, 1)?
                    .ok_or_else(|| buf.fault(field.pos, "a field has no type"))?;
                fields.push(ReflectedField {
                    name: Arc::from(buf.schema_string(field, 0)?.unwrap_or_default()),
                    ty: buf.schema_type(ty)?,
                    id: buf
                        .schema_scalar::<2>(field, 2)?
                        .map_or(0, u16::from_le_bytes),
                    offset: buf
                        .schema_scalar::<2>(field, 3)?
                        .map_or(0, u16::from_le_bytes),
                    default_integer: buf
                        .schema_scalar::<8>(field, 4)?
                        .map_or(0, i64::from_le_bytes),
                    default_real: buf
                        .schema_scalar::<8>(field, 5)?
                        .map_or(0.0, f64::from_le_bytes),
                    optional: buf.schema_scalar::<1>(field, 11)?.is_some_and(|[b]| b != 0),
                });
            }
            // A schema lists fields by name; messages read them by id.
            fields.sort_by_key(|f| f.id);
            objects.push(Object {
                name: buf.schema_string(table, 0)?.unwrap_or_default(),
                fields,
                is_struct: buf.schema_scalar::<1>(table, 2)?.is_some_and(|[b]| b != 0),
                bytesize: buf
                    .schema_scalar::<4>(table, 4)?
                    .map_or(0, i32::from_le_bytes)
                    .max(0) as usize,
            });
        }
        let mut enums = Vec::new();
        for table in buf.schema_tables(root, 1)? {
            let mut values = Vec::new();
            for value in buf.schema_tables(table, 1)? {
                let object = match buf.schema_table(value, 3)? {
                    Some(ty) => buf.schema_type(ty)?.index,
                    None => None,
                };
                values.push((
                    buf.schema_string(value, 0)?.unwrap_or_default(),
                    buf.schema_scalar::<8>(value, 1)?
                        .map_or(0, i64::from_le_bytes),
                    object,
                ));
            }
            let underlying = match buf.schema_table(table, 3)? {
                Some(ty) => buf.schema_type(ty)?.base,
                None => Base::Int,
            };
            enums.push(Enum { values, underlying });
        }
        let root = objects
            .iter()
            .position(|o| o.name == name && !o.is_struct)
            .ok_or_else(|| DecodeError::Schema(format!("the schema declares no table `{name}`")))?;
        let reader = Self {
            objects,
            enums,
            root,
        };
        reader.check()?;
        let definitions = reader.definitions();
        Ok((reader, definitions))
    }

    /// Checks every index the schema gives points at something, so reading need not.
    fn check(&self) -> Result<(), DecodeError> {
        for object in &self.objects {
            for field in &object.fields {
                let points = match (field.ty.base, field.ty.element) {
                    (Base::Obj, _) | (Base::Vector | Base::Array, Base::Obj) => {
                        field.ty.index.is_some_and(|i| i < self.objects.len())
                    }
                    (Base::Union, _) | (Base::Vector, Base::Union) => {
                        field.ty.index.is_some_and(|i| i < self.enums.len())
                    }
                    _ => true,
                };
                if !points {
                    return Err(DecodeError::Schema(format!(
                        "`{}.{}` names a type the schema does not have",
                        object.name, field.name
                    )));
                }
            }
        }
        Ok(())
    }

    /// Reads one message.
    pub(crate) fn decode(&self, data: &[u8]) -> Result<Value, DecodeError> {
        let reader = Reader {
            schema: self,
            buf: Buf {
                data,
                schema: false,
            },
            budget: Cell::new(data.len().max(1)),
        };
        let root = reader.buf.follow(0)?;
        reader.table(self.root, root, 0)
    }

    /// The root table and every object it holds, root first. `foxglove.Time` and
    /// `foxglove.Duration` are [`Primitive::Time`] and [`Primitive::Duration`]; a vector
    /// is a sequence and an array a fixed array of their element; an enum is its
    /// underlying integer, with its values as constants of the object holding it; a
    /// union is left out, its `_type` field kept.
    fn definitions(&self) -> Definitions {
        let mut order = vec![self.root];
        let mut index = HashMap::from([(self.root, 0)]);
        let mut next = 0;
        while let Some(&object) = order.get(next) {
            for field in &self.objects[object].fields {
                let held = matches!(
                    (field.ty.base, field.ty.element),
                    (Base::Obj, _) | (Base::Vector | Base::Array, Base::Obj)
                );
                if let (true, Some(inner)) = (held, field.ty.index)
                    && self.time(inner).is_none()
                    && !index.contains_key(&inner)
                {
                    index.insert(inner, order.len());
                    order.push(inner);
                }
            }
            next += 1;
        }
        let types = order
            .iter()
            .map(|&object| {
                let object = &self.objects[object];
                let mut constants: Vec<Constant> = Vec::new();
                let mut fields = Vec::new();
                for field in &object.fields {
                    let (base, repeat) = match field.ty.base {
                        Base::Vector => (field.ty.element, Repeat::Sequence),
                        Base::Array => (field.ty.element, Repeat::Fixed(field.ty.fixed_length)),
                        base => (base, Repeat::Once),
                    };
                    let ty = match (base, field.ty.index) {
                        (Base::Obj, Some(inner)) => match self.time(inner) {
                            Some(time) => FieldType::Primitive(time),
                            None => FieldType::Message(index.get(&inner).copied().unwrap_or(0)),
                        },
                        (base, enum_index) => {
                            let Some(primitive) = base.primitive() else {
                                continue;
                            };
                            if let (Some(e), Some(_)) = (
                                enum_index.and_then(|i| self.enums.get(i)),
                                base.scalar_size(),
                            ) {
                                for (name, value, _) in &e.values {
                                    if !constants.iter().any(|c| &c.name == name) {
                                        constants.push(Constant {
                                            ty: type_name(e.underlying).into(),
                                            name: name.clone(),
                                            value: value.to_string(),
                                        });
                                    }
                                }
                            }
                            FieldType::Primitive(primitive)
                        }
                    };
                    fields.push(Field {
                        name: Arc::clone(&field.name),
                        ty,
                        repeat,
                    });
                }
                MessageType {
                    name: object.name.clone(),
                    fields,
                    constants,
                }
            })
            .collect();
        Definitions { types }
    }

    fn time(&self, object: usize) -> Option<Primitive> {
        match self.objects.get(object).map(|o| o.name.as_str()) {
            Some("foxglove.Time") => Some(Primitive::Time),
            Some("foxglove.Duration") => Some(Primitive::Duration),
            _ => None,
        }
    }
}

/// A scalar type's name, as FlatBuffers writes it.
fn type_name(base: Base) -> &'static str {
    match base {
        Base::Bool => "bool",
        Base::Byte => "byte",
        Base::UByte | Base::UType => "ubyte",
        Base::Short => "short",
        Base::UShort => "ushort",
        Base::Int => "int",
        Base::UInt => "uint",
        Base::Long => "long",
        Base::ULong => "ulong",
        Base::Float => "float",
        Base::Double => "double",
        _ => "",
    }
}

struct Reader<'s, 'a> {
    schema: &'s FlatBuffer,
    buf: Buf<'a>,
    /// Tables left to read.
    budget: Cell<usize>,
}

impl Reader<'_, '_> {
    fn table(&self, object: usize, pos: usize, depth: usize) -> Result<Value, DecodeError> {
        let object = &self.schema.objects[object];
        if depth > DEEPEST {
            return Err(self
                .buf
                .fault(pos, format!("tables nest deeper than {DEEPEST}")));
        }
        let left = self.budget.get();
        if left == 0 {
            return Err(self.buf.fault(
                pos,
                "more tables than the message has bytes: it points at the same ones over and over",
            ));
        }
        self.budget.set(left - 1);
        let table = self.buf.table(pos)?;
        let mut fields = Vec::with_capacity(object.fields.len());
        for field in &object.fields {
            if let Some(value) = self.table_field(object, table, field, depth)? {
                fields.push((Arc::clone(&field.name), value));
            }
        }
        Ok(Value::Message(fields))
    }

    /// A table's field, or nothing if it is left out, as `flatbuffers_reflection`'s
    /// `Parser.toObjectLambda` reads it with `readDefaults`, as Foxglove does
    /// (parseFlatbufferSchema.ts): a scalar that is not there has the schema's default, or
    /// is `null` if optional; a string, struct, table, vector or union that is not there
    /// is `undefined`, and left out.
    fn table_field(
        &self,
        object: &Object,
        table: Table,
        field: &ReflectedField,
        depth: usize,
    ) -> Result<Option<Value>, DecodeError> {
        let at = self.buf.field(table, field.offset)?;
        let ty = field.ty;
        if ty.base.scalar_size().is_some() {
            return match at {
                Some(at) => self.scalar(ty.base, at).map(Some),
                None if field.optional => Ok(Some(Value::Null)),
                None => Ok(Some(default(field))),
            };
        }
        if ty.base == Base::Union {
            return self.union(object, table, field, at, depth);
        }
        let Some(at) = at else {
            return Ok(None);
        };
        match ty.base {
            Base::String => Ok(Some(Value::String(self.buf.string(self.buf.follow(at)?)?))),
            Base::Obj => self.object(ty.index, at, depth).map(Some),
            Base::Vector => self.vector(object, table, field, self.buf.follow(at)?, depth),
            Base::Vector64 => Err(DecodeError::Unreadable(format!(
                "`{}`, a 64-bit vector,",
                field.name
            ))),
            _ => Err(self
                .buf
                .fault(at, format!("`{}` cannot be in a table", field.name))),
        }
    }

    /// A table field holding an object: a struct, inline, or a table, behind an offset.
    fn object(&self, index: Option<usize>, at: usize, depth: usize) -> Result<Value, DecodeError> {
        let index = index.unwrap_or(0);
        if self.schema.objects[index].is_struct {
            self.structure(index, at, depth)
        } else {
            self.table(index, self.buf.follow(at)?, depth + 1)
        }
    }

    fn structure(&self, object: usize, at: usize, depth: usize) -> Result<Value, DecodeError> {
        if depth > DEEPEST {
            return Err(self
                .buf
                .fault(at, format!("structs nest deeper than {DEEPEST}")));
        }
        let object = &self.schema.objects[object];
        let mut fields = Vec::with_capacity(object.fields.len());
        for field in &object.fields {
            let place = at + usize::from(field.offset);
            let value = match field.ty.base {
                Base::Obj => self.structure(field.ty.index.unwrap_or(0), place, depth + 1)?,
                Base::Array => self.array(field.ty, place, depth)?,
                base => self.scalar(base, place)?,
            };
            fields.push((Arc::clone(&field.name), value));
        }
        Ok(Value::Message(fields))
    }

    /// A fixed-length array, inside a struct.
    fn array(&self, ty: Type, at: usize, depth: usize) -> Result<Value, DecodeError> {
        let each = match (ty.element_size, ty.element) {
            (0, Base::Obj) => self.schema.objects[ty.index.unwrap_or(0)].bytesize,
            (0, base) => base.scalar_size().unwrap_or(0),
            (size, _) => size,
        };
        let n = ty.fixed_length;
        if ty.element == Base::UByte {
            return Ok(Value::Bytes(self.buf.bytes(at, n)?.to_vec()));
        }
        self.buf.bytes(at, n.saturating_mul(each))?;
        (0..n)
            .map(|i| match ty.element {
                Base::Obj => self.structure(ty.index.unwrap_or(0), at + i * each, depth + 1),
                base => self.scalar(base, at + i * each),
            })
            .collect::<Result<_, _>>()
            .map(Value::Array)
    }

    /// A vector, or nothing for a vector of unions whose kinds are not there, as
    /// `readVectorOfUnionsLambda` gives `undefined` then.
    fn vector(
        &self,
        object: &Object,
        table: Table,
        field: &ReflectedField,
        at: usize,
        depth: usize,
    ) -> Result<Option<Value>, DecodeError> {
        let ty = field.ty;
        if ty.element == Base::Union {
            let (start, len) = self.buf.vector(at, 4)?;
            let Some(kinds) = self.union_types(object, table, field)? else {
                return Ok(None);
            };
            return (0..len)
                .map(|i| {
                    let kind = kinds.get(i).copied().unwrap_or(0);
                    self.union_member(ty, kind, start + 4 * i, depth)
                })
                .collect::<Result<_, _>>()
                .map(|values| Some(Value::Array(values)));
        }
        let value = match ty.element {
            Base::UByte => {
                let (start, len) = self.buf.vector(at, 1)?;
                Ok(Value::Bytes(self.buf.bytes(start, len)?.to_vec()))
            }
            Base::String => {
                let (start, len) = self.buf.vector(at, 4)?;
                (0..len)
                    .map(|i| {
                        self.buf
                            .follow(start + 4 * i)
                            .and_then(|s| self.buf.string(s))
                            .map(Value::String)
                    })
                    .collect::<Result<_, _>>()
                    .map(Value::Array)
            }
            Base::Obj => {
                let index = ty.index.unwrap_or(0);
                let element = &self.schema.objects[index];
                if element.is_struct {
                    let (start, len) = self.buf.vector(at, element.bytesize)?;
                    (0..len)
                        .map(|i| self.structure(index, start + i * element.bytesize, depth + 1))
                        .collect::<Result<_, _>>()
                        .map(Value::Array)
                } else {
                    let (start, len) = self.buf.vector(at, 4)?;
                    (0..len)
                        .map(|i| self.table(index, self.buf.follow(start + 4 * i)?, depth + 1))
                        .collect::<Result<_, _>>()
                        .map(Value::Array)
                }
            }
            base => {
                let size = base.scalar_size().ok_or_else(|| {
                    self.buf
                        .fault(at, format!("`{}` holds what a vector cannot", field.name))
                })?;
                let (start, len) = self.buf.vector(at, size)?;
                (0..len)
                    .map(|i| self.scalar(base, start + i * size))
                    .collect::<Result<_, _>>()
                    .map(Value::Array)
            }
        };
        value.map(Some)
    }

    /// The `_type` field beside a union, which says which table it holds.
    fn sidecar<'o>(
        &self,
        object: &'o Object,
        field: &ReflectedField,
    ) -> Option<&'o ReflectedField> {
        let name = format!("{}_type", field.name);
        object.fields.iter().find(|f| *f.name == *name)
    }

    /// The table a union holds, or nothing if its kind is NONE or its table is not there,
    /// as `readUnionLambda` gives `undefined` for both.
    fn union(
        &self,
        object: &Object,
        table: Table,
        field: &ReflectedField,
        at: Option<usize>,
        depth: usize,
    ) -> Result<Option<Value>, DecodeError> {
        let kind = match self.sidecar(object, field) {
            Some(sidecar) => match self.buf.field(table, sidecar.offset)? {
                Some(place) => self.buf.u8(place)?,
                None => 0,
            },
            None => 0,
        };
        match at {
            Some(at) if kind != 0 => self.union_member(field.ty, kind, at, depth).map(Some),
            _ => Ok(None),
        }
    }

    /// The kinds of a vector of unions, from the vector of `_type`s beside it, if that is
    /// there.
    fn union_types(
        &self,
        object: &Object,
        table: Table,
        field: &ReflectedField,
    ) -> Result<Option<Vec<u8>>, DecodeError> {
        let Some(sidecar) = self.sidecar(object, field) else {
            return Ok(None);
        };
        let Some(place) = self.buf.field(table, sidecar.offset)? else {
            return Ok(None);
        };
        let (start, len) = self.buf.vector(self.buf.follow(place)?, 1)?;
        Ok(Some(self.buf.bytes(start, len)?.to_vec()))
    }

    /// The table (or struct) a union holds, given which kind it is, behind the offset at
    /// `at`.
    fn union_member(
        &self,
        ty: Type,
        kind: u8,
        at: usize,
        depth: usize,
    ) -> Result<Value, DecodeError> {
        if kind == 0 {
            return Ok(Value::Null);
        }
        let values = &self.schema.enums[ty.index.unwrap_or(0)].values;
        let object = values
            .iter()
            .find(|(_, value, _)| *value == i64::from(kind))
            .and_then(|(_, _, object)| *object)
            .filter(|&o| o < self.schema.objects.len())
            .ok_or_else(|| {
                self.buf.fault(
                    at,
                    format!("a union holds kind {kind}, which the schema does not have"),
                )
            })?;
        let target = self.buf.follow(at)?;
        if self.schema.objects[object].is_struct {
            self.structure(object, target, depth + 1)
        } else {
            self.table(object, target, depth + 1)
        }
    }

    fn scalar(&self, base: Base, at: usize) -> Result<Value, DecodeError> {
        let buf = &self.buf;
        Ok(match base {
            Base::Bool => Value::Bool(buf.u8(at)? != 0),
            Base::Byte => Value::Int(i64::from(i8::from_le_bytes(buf.array(at)?))),
            Base::UType | Base::UByte => Value::UInt(u64::from(buf.u8(at)?)),
            Base::Short => Value::Int(i64::from(i16::from_le_bytes(buf.array(at)?))),
            Base::UShort => Value::UInt(u64::from(buf.u16(at)?)),
            Base::Int => Value::Int(i64::from(buf.i32(at)?)),
            Base::UInt => Value::UInt(u64::from(buf.u32(at)?)),
            Base::Long => Value::Int(i64::from_le_bytes(buf.array(at)?)),
            Base::ULong => Value::UInt(u64::from_le_bytes(buf.array(at)?)),
            Base::Float => Value::Float(f64::from(f32::from_le_bytes(buf.array(at)?))),
            Base::Double => Value::Float(f64::from_le_bytes(buf.array(at)?)),
            other => return Err(buf.fault(at, format!("{other:?} is not a scalar"))),
        })
    }
}

/// The value a table holds for a scalar it left out: the schema's default.
fn default(field: &ReflectedField) -> Value {
    match field.ty.base {
        Base::Bool => Value::Bool(field.default_integer != 0),
        Base::Float | Base::Double => Value::Float(field.default_real),
        Base::UType | Base::UByte | Base::UShort | Base::UInt | Base::ULong => {
            Value::UInt(field.default_integer as u64)
        }
        _ => Value::Int(field.default_integer),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::definition::{FieldType, Primitive, Repeat};
    use crate::testing::{fixture, whole};
    use crate::{DecodeError, Decoder, Value};

    fn test_schema(table: &str) -> Decoder {
        Decoder::new(
            "flatbuffer",
            table,
            "flatbuffer",
            &fixture("flatbuffer/test.bfbs"),
        )
        .unwrap()
    }

    fn foxglove(name: &str) -> Decoder {
        let schema = fixture(&format!("foxglove/flatbuffer/{name}.bfbs"));
        Decoder::new(
            "flatbuffer",
            &format!("foxglove.{name}"),
            "flatbuffer",
            &schema,
        )
        .unwrap()
    }

    fn keys(value: &Value) -> Vec<&str> {
        match value {
            Value::Message(fields) => fields.iter().map(|(k, _)| &**k).collect(),
            other => panic!("{other:?} is not a table"),
        }
    }

    #[test]
    fn decode_should_read_every_kind_of_field_flatc_wrote() {
        let value = whole(
            &test_schema("test.Everything"),
            &fixture("flatbuffer/everything.bin"),
        );

        let pose = |x: f64, flags: [u8; 3], weights: [i64; 2], scale: f64| {
            json!({
                "position": {"x": x, "y": x + 1.0, "z": x + 2.0},
                "flags": flags,
                "weights": weights,
                "scale": scale
            })
        };
        let mut expected = json!({
            "flag": false, "tiny": -100, "small": 200, "short_value": -30000,
            "ushort_value": 60000, "int_value": -2_000_000_000i64, "uint_value": 4_000_000_000u64,
            "long_value": -9_000_000_000_000_000_000i64, "ulong_value": 18_000_000_000_000_000_000u64,
            "float_value": 1.5, "double_value": -2.75, "name": "everything", "colour": 2,
            "maybe": 0, "missing": null,
            "pose": pose(1.0, [1, 2, 3], [-1, 1], 0.5),
            "poses": [pose(4.0, [4, 5, 6], [2, 3], 1.0), pose(7.0, [7, 8, 9], [4, 5], 2.0)],
            "names": ["a", "", "ccc"], "numbers": [1, -2, 3], "raw": [0, 127, 255],
            "shape_type": 2, "shape": {"text": "a label"},
            "shapes_type": [1, 2], "shapes": [{"radius": 2.0}, {"text": "second"}],
            "old": 0,
        });
        let mut child = json!({
            "flag": true, "tiny": -2, "small": 0, "short_value": 0, "ushort_value": 0,
            "int_value": 0, "uint_value": 0, "long_value": 0, "ulong_value": 0,
            "float_value": 0.0, "double_value": 0.25, "name": "child", "colour": 1,
            "maybe": null, "missing": null, "shape_type": 0, "old": 0
        });
        expected["child"] = child.take();
        assert_eq!(value.to_json(), expected);
        assert_eq!(value.get("raw"), Some(&Value::Bytes(vec![0, 127, 255])));
        assert_eq!(
            value.at(&["pose", "flags"]),
            Some(&Value::Bytes(vec![1, 2, 3]))
        );
    }

    #[test]
    fn decode_should_read_fields_in_the_order_of_their_ids() {
        let everything = whole(
            &test_schema("test.Everything"),
            &fixture("flatbuffer/everything.bin"),
        );
        let reordered = whole(
            &test_schema("test.Reordered"),
            &fixture("flatbuffer/reordered.bin"),
        );

        assert_eq!(keys(&reordered), ["first", "second"]);
        assert_eq!(keys(&everything)[..3], ["flag", "tiny", "small"]);
    }

    // `flatbuffers_reflection`'s `Parser.toObjectLambda`, which Foxglove reads with
    // (parseFlatbufferSchema.ts), reads every field the schema lists, deprecated or not,
    // so a deprecated scalar shows its default.
    #[test]
    fn decode_should_read_a_deprecated_field_as_foxglove_does() {
        let value = whole(
            &test_schema("test.Everything"),
            &fixture("flatbuffer/everything.bin"),
        );

        assert_eq!(keys(&value).last(), Some(&"old"));
        assert_eq!(value.get("old"), Some(&Value::Int(0)));
    }

    /// `test.Everything` with nothing set, as flatc wrote it.
    fn empty() -> Value {
        whole(
            &test_schema("test.Everything"),
            &fixture("flatbuffer/empty.bin"),
        )
    }

    // Foxglove reads with `readDefaults` (parseFlatbufferSchema.ts), so
    // `readScalarLambda` gives a scalar that is not there the schema's default.
    #[test]
    fn decode_should_give_scalars_a_table_left_out_the_schemas_defaults() {
        let value = empty();

        assert_eq!(value.get("flag"), Some(&Value::Bool(true)));
        assert_eq!(value.get("tiny"), Some(&Value::Int(-2)));
        assert_eq!(value.get("small"), Some(&Value::UInt(0)));
        assert_eq!(value.get("double_value"), Some(&Value::Float(0.25)));
        assert_eq!(value.get("colour"), Some(&Value::UInt(1)));
        assert_eq!(value.get("shape_type"), Some(&Value::UInt(0)));
    }

    // `readScalarLambda` gives `null` for an optional scalar (`= null`) that is not there,
    // and `toObjectLambda` keeps it.
    #[test]
    fn decode_should_give_null_for_optional_scalars_a_table_left_out() {
        let value = empty();
        for absent in ["maybe", "missing"] {
            assert_eq!(value.get(absent), Some(&Value::Null), "{absent}");
        }
    }

    // The string, table, vector and union readers give `undefined` for a field that is not
    // there, and `toObjectLambda` sets nothing for it.
    #[test]
    fn decode_should_leave_out_strings_structs_tables_vectors_and_unions_a_table_left_out() {
        let value = empty();
        for absent in [
            "name",
            "pose",
            "poses",
            "names",
            "numbers",
            "raw",
            "shape",
            "shapes_type",
            "shapes",
            "child",
        ] {
            assert_eq!(value.get(absent), None, "{absent}");
        }
    }

    /// Where field `id` of the root table of a message says the field is: its slot in the
    /// table's vtable.
    fn vtable_slot(data: &[u8], id: usize) -> usize {
        let root = u32::from_le_bytes(data[..4].try_into().unwrap()) as usize;
        let vtable = (root as i64
            - i64::from(i32::from_le_bytes(data[root..root + 4].try_into().unwrap())))
            as usize;
        vtable + 4 + 2 * id
    }

    // `readUnionLambda` gives `undefined` when the `_type` says a kind but the table is
    // not there.
    #[test]
    fn decode_should_leave_out_a_union_whose_table_is_not_there() {
        let mut data = fixture("flatbuffer/everything.bin");
        // `shape` is field 21.
        let slot = vtable_slot(&data, 21);
        data[slot..slot + 2].copy_from_slice(&[0, 0]);

        let value = whole(&test_schema("test.Everything"), &data);

        assert_eq!(value.get("shape_type"), Some(&Value::UInt(2)));
        assert_eq!(value.get("shape"), None);
    }

    // `readVectorOfUnionsLambda` gives `undefined` when the vector of kinds is not there.
    #[test]
    fn decode_should_leave_out_a_vector_of_unions_whose_kinds_are_not_there() {
        let mut data = fixture("flatbuffer/everything.bin");
        // `shapes_type` is field 22.
        let slot = vtable_slot(&data, 22);
        data[slot..slot + 2].copy_from_slice(&[0, 0]);

        let value = whole(&test_schema("test.Everything"), &data);

        assert_eq!(value.get("shapes"), None);
    }

    #[test]
    fn decode_should_read_a_raw_image_flatc_wrote_with_foxgloves_schema() {
        let value = whole(
            &foxglove("RawImage"),
            &fixture("foxglove/flatbuffer/raw_image.bin"),
        );

        assert_eq!(
            value.to_json(),
            json!({
                "timestamp": {"sec": 1_700_000_000, "nsec": 5},
                "frame_id": "camera", "width": 2, "height": 1, "encoding": "rgb8", "step": 6,
                "data": [1, 2, 3, 4, 5, 255]
            })
        );
        assert_eq!(
            value.get("data"),
            Some(&Value::Bytes(vec![1, 2, 3, 4, 5, 255]))
        );
    }

    #[test]
    fn decode_should_read_a_scene_update_with_foxgloves_schema() {
        let value = whole(
            &foxglove("SceneUpdate"),
            &fixture("foxglove/flatbuffer/scene_update.bin"),
        )
        .to_json();

        assert_eq!(value["deletions"][0]["type"], json!(1));
        let entity = &value["entities"][0];
        assert_eq!(entity["lifetime"], json!({"sec": -1, "nsec": 500_000_000}));
        assert_eq!(
            entity["metadata"],
            json!([{"key": "owner", "value": "bench"}])
        );
        assert_eq!(entity["cubes"][0]["pose"]["orientation"]["w"], json!(1.0));
        assert_eq!(entity["lines"][0]["type"], json!(1));
        assert_eq!(
            entity["lines"][0]["points"][1],
            json!({"x": 2.0, "y": 0.5, "z": -1.0})
        );
        assert_eq!(entity["lines"][0]["indices"], json!([0, 1, 0]));
        assert_eq!(entity["models"][0]["data"], json!([9, 8, 7]));
        // Not written, so left out.
        assert!(!entity.as_object().unwrap().contains_key("arrows"));
    }

    #[test]
    fn definitions_should_list_the_root_table_and_what_it_holds() {
        let decoder = foxglove("SceneUpdate");
        let definitions = decoder.definitions();
        assert_eq!(definitions.types[0].name, "foxglove.SceneUpdate");
        let entity = definitions
            .types
            .iter()
            .find(|t| t.name == "foxglove.SceneEntity")
            .unwrap();
        let shape = |name: &str| {
            let f = entity.fields.iter().find(|f| &*f.name == name).unwrap();
            (f.ty, f.repeat)
        };
        assert_eq!(
            shape("timestamp"),
            (FieldType::Primitive(Primitive::Time), Repeat::Once)
        );
        assert_eq!(
            shape("lifetime"),
            (FieldType::Primitive(Primitive::Duration), Repeat::Once)
        );
        assert!(
            matches!(shape("cubes"), (FieldType::Message(i), Repeat::Sequence) if definitions.types[i].name == "foxglove.CubePrimitive")
        );
        let model = definitions
            .types
            .iter()
            .find(|t| t.name == "foxglove.ModelPrimitive")
            .unwrap();
        let data = model.fields.iter().find(|f| &*f.name == "data").unwrap();
        assert_eq!(
            (data.ty, data.repeat),
            (FieldType::Primitive(Primitive::UInt8), Repeat::Sequence)
        );
    }

    // Foxglove's datatypes list every field the schema does (`typeForField` in
    // parseFlatbufferSchema.ts), as its reader reads them.
    #[test]
    fn definitions_should_list_a_deprecated_field_as_foxglove_does() {
        let decoder = test_schema("test.Everything");
        let old = decoder.definitions().types[0]
            .fields
            .iter()
            .find(|f| &*f.name == "old")
            .map(|f| (f.ty, f.repeat));
        assert_eq!(
            old,
            Some((FieldType::Primitive(Primitive::Int32), Repeat::Once))
        );
    }

    #[test]
    fn definitions_should_keep_enum_values_as_constants_of_the_table_holding_them() {
        let decoder = foxglove("SceneUpdate");
        let line = decoder
            .definitions()
            .types
            .iter()
            .find(|t| t.name == "foxglove.LinePrimitive")
            .unwrap();
        let constants: Vec<(&str, &str, &str)> = line
            .constants
            .iter()
            .map(|c| (&*c.ty, &*c.name, &*c.value))
            .collect();
        assert_eq!(
            constants,
            [
                ("ubyte", "LINE_STRIP", "0"),
                ("ubyte", "LINE_LOOP", "1"),
                ("ubyte", "LINE_LIST", "2")
            ]
        );
    }

    #[test]
    fn definitions_should_show_a_structs_array_as_a_fixed_array() {
        let decoder = test_schema("test.Everything");
        let pose = decoder
            .definitions()
            .types
            .iter()
            .find(|t| t.name == "test.Pose")
            .unwrap();
        let weights = pose.fields.iter().find(|f| &*f.name == "weights").unwrap();
        assert_eq!(
            (weights.ty, weights.repeat),
            (FieldType::Primitive(Primitive::Int16), Repeat::Fixed(2))
        );
    }

    #[test]
    fn new_should_say_which_table_the_schema_does_not_declare() {
        let error = Decoder::new(
            "flatbuffer",
            "test.Missing",
            "flatbuffer",
            &fixture("flatbuffer/test.bfbs"),
        )
        .unwrap_err();
        assert!(
            matches!(&error, DecodeError::Schema(reason) if reason.contains("test.Missing")),
            "{error:?}"
        );
    }

    #[test]
    fn new_should_refuse_a_struct_as_the_root() {
        let error = Decoder::new(
            "flatbuffer",
            "test.Vec3",
            "flatbuffer",
            &fixture("flatbuffer/test.bfbs"),
        )
        .unwrap_err();
        assert!(matches!(error, DecodeError::Schema(_)), "{error:?}");
    }

    #[test]
    fn new_should_refuse_bytes_that_are_not_a_reflection_schema() {
        let error = Decoder::new(
            "flatbuffer",
            "test.Everything",
            "flatbuffer",
            &[0xff, 0xff, 0xff, 0x7f, 1, 2],
        )
        .unwrap_err();
        assert!(matches!(error, DecodeError::Schema(_)), "{error:?}");
    }

    #[test]
    fn decode_should_refuse_a_root_offset_past_the_end() {
        let error = test_schema("test.Everything")
            .decode(&[0x00, 0x10, 0x00, 0x00])
            .unwrap_err();
        assert!(
            matches!(error, DecodeError::Malformed { at: 0, .. }),
            "{error:?}"
        );
    }

    #[test]
    fn decode_should_refuse_a_vector_longer_than_the_message_without_reserving_for_it() {
        let mut data = fixture("flatbuffer/everything.bin");
        // `raw`: a length of 3, then 0, 127, 255.
        let at = data
            .windows(7)
            .position(|w| w == [3, 0, 0, 0, 0, 127, 255])
            .unwrap();
        data[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());

        let error = test_schema("test.Everything").decode(&data).unwrap_err();

        assert!(matches!(error, DecodeError::Malformed { .. }), "{error:?}");
    }

    #[test]
    fn decode_should_refuse_a_union_of_a_kind_the_schema_does_not_have() {
        let decoder = test_schema("test.Everything");
        let mut data = fixture("flatbuffer/everything.bin");
        let root = u32::from_le_bytes(data[..4].try_into().unwrap()) as usize;
        // `shape_type` is field 20.
        let slot = vtable_slot(&data, 20);
        let offset = u16::from_le_bytes(data[slot..slot + 2].try_into().unwrap()) as usize;
        data[root + offset] = 9;

        let error = decoder.decode(&data).unwrap_err();

        assert!(
            matches!(&error, DecodeError::Malformed { reason, .. } if reason.contains("kind 9")),
            "{error:?}"
        );
    }

    /// A chain of `test.Node` tables, each holding `width` offsets to the next, built by
    /// hand, since nothing that writes flatbuffers points at one table twice.
    fn chain(levels: usize, width: usize) -> Vec<u8> {
        let mut data = Vec::new();
        let put = |data: &mut Vec<u8>, bytes: &[u8]| data.extend_from_slice(bytes);
        put(&mut data, &0u32.to_le_bytes()); // the root offset, filled in below
        // A vtable for a node with children (6 bytes, padded), and one for a leaf.
        put(&mut data, &[6, 0, 8, 0, 4, 0, 0, 0]);
        put(&mut data, &[4, 0, 4, 0]);
        let first = data.len();
        data[..4].copy_from_slice(&(first as u32).to_le_bytes());
        let table_len = 8 + 4 + 4 * width;
        for _ in 0..levels {
            let at = data.len();
            put(&mut data, &((at - 4) as i32).to_le_bytes());
            put(&mut data, &4u32.to_le_bytes());
            put(&mut data, &(width as u32).to_le_bytes());
            let next = at + table_len;
            for slot in 0..width {
                let here = at + 12 + 4 * slot;
                put(&mut data, &((next - here) as u32).to_le_bytes());
            }
        }
        let leaf = data.len();
        put(&mut data, &((leaf - 12) as i32).to_le_bytes());
        data
    }

    #[test]
    fn decode_should_read_a_chain_of_tables_built_by_hand() {
        let value = whole(&test_schema("test.Node"), &chain(3, 2));
        let leaf = value
            .at(&["children", "1", "children", "0", "children", "1"])
            .unwrap();
        assert_eq!(leaf, &Value::Message(vec![]));
    }

    #[test]
    fn decode_should_stop_at_tables_nested_deeper_than_flatbuffers_allows() {
        let error = test_schema("test.Node").decode(&chain(70, 1)).unwrap_err();
        assert!(
            matches!(&error, DecodeError::Malformed { reason, .. } if reason.contains("deeper")),
            "{error:?}"
        );
    }

    #[test]
    fn decode_should_stop_a_message_that_points_at_the_same_tables_over_and_over() {
        // Twelve levels of two offsets each to the next: 8,191 tables from 260 bytes, few
        // enough to read if the budget were broken, as forty levels would not be.
        let error = test_schema("test.Node").decode(&chain(12, 2)).unwrap_err();
        assert!(
            matches!(&error, DecodeError::Malformed { reason, .. } if reason.contains("over and over")),
            "{error:?}"
        );
    }

    /// Where `test.Everything.child`'s type index is in a reflection schema.
    fn child_type_index(schema: &[u8]) -> usize {
        let buf = super::Buf {
            data: schema,
            schema: true,
        };
        let root = buf.table(buf.follow(0).unwrap()).unwrap();
        for object in buf.schema_tables(root, 0).unwrap() {
            if buf.schema_string(object, 0).unwrap().as_deref() != Some("test.Everything") {
                continue;
            }
            for field in buf.schema_tables(object, 1).unwrap() {
                if buf.schema_string(field, 0).unwrap().as_deref() == Some("child") {
                    let ty = buf.schema_table(field, 1).unwrap().unwrap();
                    return buf.field_by_id(ty, 2).unwrap().unwrap();
                }
            }
        }
        panic!("no test.Everything.child");
    }

    #[test]
    fn new_should_refuse_a_schema_naming_a_type_it_does_not_have() {
        let mut schema = fixture("flatbuffer/test.bfbs");
        let at = child_type_index(&schema);
        schema[at..at + 4].copy_from_slice(&999i32.to_le_bytes());

        let error =
            Decoder::new("flatbuffer", "test.Everything", "flatbuffer", &schema).unwrap_err();

        assert!(
            matches!(&error, DecodeError::Schema(reason) if reason.contains("child")),
            "{error:?}"
        );
    }
}
