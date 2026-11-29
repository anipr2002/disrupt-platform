//! The types every CDR-family schema becomes, whatever language it was written in.
//!
//! ROS 1 and ROS 2 message definitions (`ros1msg`, `ros2msg`), ROS 2 IDL and OMG IDL all
//! describe the same kinds of thing: structures of primitives, strings, sequences, arrays
//! and other structures, and in IDL also enums and unions, with an extensibility that
//! decides which headers XCDR2 writes. They are parsed into these types, read by one
//! reader ([`crate::cdr`]), and shown to callers as [`Definitions`].

use std::sync::Arc;

use crate::Value;
use crate::definition::{Constant, Definitions, Field, FieldType, MessageType, Primitive, Repeat};

/// What XCDR2 writes around a structure or union (DDS-XTypes 1.3, 7.4.3.5). XCDR1 and
/// ROS 1 write the first two alike.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Extensibility {
    /// Members in order, nothing around them.
    Final,
    /// A delimiter header giving the length, then members in order; a reader stops at the
    /// end, so a writer may append members a reader does not know.
    Appendable,
    /// A delimiter header, then each member behind a header naming it.
    Mutable,
}

/// What a member holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ty {
    /// A primitive or a string.
    Primitive(Primitive),
    /// A structure, union or enum, by its index in [`Schema::types`].
    Named(usize),
    /// A count, then that many.
    Sequence(Box<Ty>),
    /// Exactly this many, in each dimension, with no count written.
    Array(Box<Ty>, Vec<usize>),
}

/// One member of a structure, or one case of a union.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Member {
    pub name: Arc<str>,
    pub ty: Ty,
    /// The member id a mutable structure's member headers, or XCDR1's parameter headers,
    /// name it by.
    pub id: u32,
    /// Written only when present: behind a flag in XCDR2, behind a parameter header in
    /// XCDR1, by its header when mutable.
    pub optional: bool,
    /// What its `@default` annotation gives it, for a member of primitives or enums, one
    /// or a collection of them: what it is shown as when a mutable type leaves it out. One
    /// value even for a sequence or array, as Foxglove shows it.
    pub default: Option<Value>,
}

/// A structure.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Struct {
    pub name: String,
    pub extensibility: Extensibility,
    pub members: Vec<Member>,
    /// ROS 2 writes one byte for a message with no fields, so that it is something in DDS.
    pub one_byte_if_empty: bool,
    pub constants: Vec<Constant>,
}

/// One case of a union: the member it holds and the discriminator values that select it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Case {
    pub labels: Vec<i64>,
    pub default: bool,
    pub member: Member,
}

/// A union: a discriminator, then the one member it selects, if any.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Union {
    pub name: String,
    pub extensibility: Extensibility,
    pub discriminator: Ty,
    pub cases: Vec<Case>,
}

/// An enum, written as an unsigned number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Enum {
    pub name: String,
    /// Bytes each value takes in XCDR2, from `@bit_bound`: 1, 2 or 4. XCDR1 always takes 4.
    pub size: usize,
    pub enumerators: Vec<(String, i64)>,
}

/// A named type.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Aggregate {
    Struct(Struct),
    Union(Union),
    Enum(Enum),
}

/// A type and everything it uses; the first is the one the messages are.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Schema {
    pub types: Vec<Aggregate>,
    /// ROS described these types (`ros1msg`, `ros2msg`, `ros2idl`), so they are read as
    /// Foxglove's ROS 2 reader reads them: in XCDR2, no delimiter header before a sequence
    /// or array of strings or messages, though DDS-XTypes writes one. Foxglove reads each
    /// with `reader.sequenceLength()` alone (`@foxglove/rosmsg2-serialization` 2.0.3,
    /// `MessageReader.ts`), and ROS 2 middleware writes XCDR1, which has none anyway.
    pub rosidl: bool,
}

/// The union discriminator's name in a decoded union, as Foxglove and DDS-JSON name it.
pub(crate) const DISCRIMINATOR: &str = "$discriminator";

impl Schema {
    /// The schema ROS message definitions describe: every type final, in order.
    pub(crate) fn from_definitions(definitions: &Definitions, ros2: bool) -> Self {
        let types = definitions
            .types
            .iter()
            .map(|ty| {
                let members = ty
                    .fields
                    .iter()
                    .zip(0..)
                    .map(|(field, id)| {
                        let one = match field.ty {
                            FieldType::Primitive(p) => Ty::Primitive(p),
                            FieldType::Message(index) => Ty::Named(index),
                        };
                        let ty = match field.repeat {
                            Repeat::Once => one,
                            Repeat::Fixed(n) => Ty::Array(Box::new(one), vec![n]),
                            Repeat::Sequence => Ty::Sequence(Box::new(one)),
                        };
                        Member {
                            name: Arc::clone(&field.name),
                            ty,
                            id,
                            optional: false,
                            default: None,
                        }
                    })
                    .collect();
                Aggregate::Struct(Struct {
                    name: ty.name.clone(),
                    extensibility: Extensibility::Final,
                    members,
                    one_byte_if_empty: ros2,
                    constants: ty.constants.clone(),
                })
            })
            .collect();
        Schema {
            types,
            rosidl: true,
        }
    }

    /// Puts the type at `root` first, as [`Definitions`] and the reader expect, and points
    /// every reference at its new place.
    pub(crate) fn rooted(mut types: Vec<Aggregate>, root: usize) -> Self {
        if root != 0 && root < types.len() {
            types.swap(0, root);
            let remap = |index: usize| match index {
                0 => root,
                i if i == root => 0,
                i => i,
            };
            for aggregate in &mut types {
                match aggregate {
                    Aggregate::Struct(s) => {
                        for member in &mut s.members {
                            remap_ty(&mut member.ty, &remap);
                        }
                    }
                    Aggregate::Union(u) => {
                        remap_ty(&mut u.discriminator, &remap);
                        for case in &mut u.cases {
                            remap_ty(&mut case.member.ty, &remap);
                        }
                    }
                    Aggregate::Enum(_) => {}
                }
            }
        }
        Schema {
            types,
            rosidl: false,
        }
    }

    /// The schema as [`Definitions`], which describe the decoded value's shape: an enum is
    /// its number (`uint32`) and is listed as a type of its own whose constants are its
    /// enumerators; a union is a type whose fields are its discriminator and every case;
    /// a sequence of sequences, or an array of several dimensions, is listed as one
    /// sequence or one array of the innermost type.
    pub(crate) fn definitions(&self) -> Definitions {
        let types = self
            .types
            .iter()
            .map(|aggregate| match aggregate {
                Aggregate::Struct(s) => MessageType {
                    name: s.name.clone(),
                    fields: s.members.iter().map(|m| self.field(m)).collect(),
                    constants: s.constants.clone(),
                },
                Aggregate::Union(u) => {
                    let discriminator = Member {
                        name: Arc::from(DISCRIMINATOR),
                        ty: u.discriminator.clone(),
                        id: 0,
                        optional: false,
                        default: None,
                    };
                    MessageType {
                        name: u.name.clone(),
                        fields: std::iter::once(&discriminator)
                            .chain(u.cases.iter().map(|c| &c.member))
                            .map(|m| self.field(m))
                            .collect(),
                        constants: Vec::new(),
                    }
                }
                Aggregate::Enum(e) => MessageType {
                    name: e.name.clone(),
                    fields: Vec::new(),
                    constants: e
                        .enumerators
                        .iter()
                        .map(|(name, value)| Constant {
                            ty: "uint32".into(),
                            name: name.clone(),
                            value: value.to_string(),
                        })
                        .collect(),
                },
            })
            .collect();
        Definitions { types }
    }

    fn field(&self, member: &Member) -> Field {
        let (ty, repeat) = self.shape(&member.ty);
        Field {
            name: Arc::clone(&member.name),
            ty,
            repeat,
        }
    }

    fn shape(&self, ty: &Ty) -> (FieldType, Repeat) {
        match ty {
            Ty::Primitive(p) => (FieldType::Primitive(*p), Repeat::Once),
            Ty::Named(index) => match self.types.get(*index) {
                Some(Aggregate::Enum(_)) | None => {
                    (FieldType::Primitive(Primitive::UInt32), Repeat::Once)
                }
                Some(_) => (FieldType::Message(*index), Repeat::Once),
            },
            Ty::Sequence(inner) => (self.shape(inner).0, Repeat::Sequence),
            Ty::Array(inner, dims) => match self.shape(inner) {
                (inner, Repeat::Fixed(n)) => (
                    inner,
                    Repeat::Fixed(dims.iter().product::<usize>().saturating_mul(n)),
                ),
                (inner, Repeat::Sequence) => (inner, Repeat::Sequence),
                (inner, Repeat::Once) => (inner, Repeat::Fixed(dims.iter().product())),
            },
        }
    }
}

fn remap_ty(ty: &mut Ty, remap: &impl Fn(usize) -> usize) {
    match ty {
        Ty::Primitive(_) => {}
        Ty::Named(index) => *index = remap(*index),
        Ty::Sequence(inner) | Ty::Array(inner, _) => remap_ty(inner, remap),
    }
}
