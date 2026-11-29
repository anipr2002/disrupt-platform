//! Message definitions as ROS writes them (`ros1msg`, `ros2msg`), parsed and resolved.
//!
//! A bridge sends a type's definition with everything it depends on: the type's own text,
//! then each dependency after a line of `=` and a line `MSG: package/Type`. Field types name
//! other types in full (`geometry_msgs/Point`) or by name alone (`Point`, in the same
//! package as the type using it; `Header`, in ROS 1, meaning `std_msgs/Header`). Comments
//! start with `#`; constants are `TYPE NAME=VALUE`; a ROS 2 field may have a default after
//! its name. Constants and defaults say nothing about a message's bytes and are kept or
//! skipped accordingly.

use std::collections::HashMap;
use std::sync::Arc;

use crate::DecodeError;

/// A value written in a fixed number of bytes, or a string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Primitive {
    /// One byte, 0 or not.
    Bool,
    /// Signed 8-bit; ROS 1's `byte`.
    Int8,
    /// Unsigned 8-bit; `uint8`, `char`, and ROS 2's `byte`.
    UInt8,
    /// Signed 16-bit.
    Int16,
    /// Unsigned 16-bit.
    UInt16,
    /// Signed 32-bit.
    Int32,
    /// Unsigned 32-bit.
    UInt32,
    /// Signed 64-bit.
    Int64,
    /// Unsigned 64-bit.
    UInt64,
    /// 32-bit float.
    Float32,
    /// 64-bit float.
    Float64,
    /// Text.
    String,
    /// Wide text, which nothing here reads yet.
    WString,
    /// ROS 1's `time`: seconds and nanoseconds, the seconds unsigned in ROS 1 and signed
    /// in a ROS 2 definition, as Foxglove reads each.
    Time,
    /// ROS 1's `duration`: signed seconds and nanoseconds.
    Duration,
}

impl Primitive {
    fn parse(name: &str, ros1: bool) -> Option<Self> {
        Some(match name {
            "bool" => Primitive::Bool,
            "int8" => Primitive::Int8,
            "byte" if ros1 => Primitive::Int8,
            "uint8" | "char" | "byte" => Primitive::UInt8,
            "int16" => Primitive::Int16,
            "uint16" => Primitive::UInt16,
            "int32" => Primitive::Int32,
            "uint32" => Primitive::UInt32,
            "int64" => Primitive::Int64,
            "uint64" => Primitive::UInt64,
            "float32" => Primitive::Float32,
            "float64" => Primitive::Float64,
            "string" => Primitive::String,
            "wstring" => Primitive::WString,
            "time" => Primitive::Time,
            "duration" => Primitive::Duration,
            _ => return None,
        })
    }

    /// The fewest bytes it can take, before alignment.
    pub(crate) fn min_size(self) -> usize {
        match self {
            Primitive::Bool | Primitive::Int8 | Primitive::UInt8 => 1,
            Primitive::Int16 | Primitive::UInt16 => 2,
            Primitive::Int32 | Primitive::UInt32 | Primitive::Float32 => 4,
            Primitive::String | Primitive::WString => 4,
            Primitive::Int64
            | Primitive::UInt64
            | Primitive::Float64
            | Primitive::Time
            | Primitive::Duration => 8,
        }
    }
}

/// What a field holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldType {
    /// A primitive.
    Primitive(Primitive),
    /// Another message, by its index in [`Definitions::types`].
    Message(usize),
}

/// Whether a field holds one value or several.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repeat {
    /// One.
    Once,
    /// Exactly this many, with no count written.
    Fixed(usize),
    /// A count, then that many. A ROS 2 bound (`[<=5]`) changes nothing on the wire.
    Sequence,
}

/// One field of a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// Its name.
    pub name: Arc<str>,
    /// What it holds.
    pub ty: FieldType,
    /// How many.
    pub repeat: Repeat,
}

/// A constant a message type declares, as written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Constant {
    /// Its type, as written.
    pub ty: String,
    /// Its name.
    pub name: String,
    /// Its value, as written.
    pub value: String,
}

/// One message type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageType {
    /// Its full name, `package/Type`.
    pub name: String,
    /// Its fields, in order.
    pub fields: Vec<Field>,
    /// Its constants.
    pub constants: Vec<Constant>,
}

/// A type and everything it depends on, resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Definitions {
    /// Every type; the first is the one the messages are.
    pub types: Vec<MessageType>,
}

/// ROS 2's time types. ROS 2 names their nanoseconds `nanosec`; Foxglove reads both as
/// ROS 1's time is read, `{sec, nsec}` (`@foxglove/rosmsg`'s `normalizeType` in
/// buildRos2Type.ts, `@foxglove/ros2idl-parser`'s `parseRos2idl`), so they are named so
/// here, and a path written in Foxglove finds the same field. Only the name changes: each
/// is still a message of an `int32` and a `uint32`.
pub(crate) const ROS2_TIMES: [&str; 2] = ["builtin_interfaces/Time", "builtin_interfaces/Duration"];

/// The name a field of a type named `type_name` is shown by: `nsec` for the nanoseconds
/// of one of [`ROS2_TIMES`], its own name otherwise.
pub(crate) fn shown_name(type_name: &str, field: &Arc<str>) -> Arc<str> {
    if &**field == "nanosec" && ROS2_TIMES.contains(&type_name) {
        Arc::from("nsec")
    } else {
        Arc::clone(field)
    }
}

/// A field before the type it names is found.
struct Unresolved {
    name: Arc<str>,
    ty: Result<Primitive, String>,
    repeat: Repeat,
    line: usize,
}

impl Definitions {
    /// Parses a definition with its dependencies, for messages of type `name`. `ros1` picks
    /// ROS 1's meanings of `byte` and of a bare `Header`.
    pub fn parse(name: &str, text: &str, ros1: bool) -> Result<Self, DecodeError> {
        let root = normalize(name);
        let mut sections: Vec<(String, Vec<Unresolved>, Vec<Constant>)> =
            vec![(root.clone(), Vec::new(), Vec::new())];
        let mut expect_name = false;

        for (index, raw) in text.lines().enumerate() {
            let line = index + 1;
            let trimmed = raw.trim();
            if trimmed.len() >= 3 && trimmed.bytes().all(|b| b == b'=') {
                expect_name = true;
                continue;
            }
            if expect_name {
                if trimmed.is_empty() {
                    continue;
                }
                let Some(dependency) = trimmed.strip_prefix("MSG:") else {
                    return Err(DecodeError::Definition {
                        line,
                        reason: format!(
                            "expected `MSG: package/Type` after a separator, found `{trimmed}`"
                        ),
                    });
                };
                sections.push((normalize(dependency.trim()), Vec::new(), Vec::new()));
                expect_name = false;
                continue;
            }
            let Some((ty, rest)) = trimmed.split_once(char::is_whitespace) else {
                // Blank, or a lone word: nothing a message holds.
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    continue;
                }
                return Err(DecodeError::Definition {
                    line,
                    reason: format!("`{trimmed}` names no field"),
                });
            };
            if ty.starts_with('#') {
                continue;
            }
            let rest = rest.trim();
            let (fields, constants) = match sections.last_mut() {
                Some((_, fields, constants)) => (fields, constants),
                None => continue,
            };
            // A constant: `TYPE NAME=VALUE`. A string constant's value runs to the end of
            // the line, `#` and all.
            if let Some((name, value)) = rest.split_once('=')
                && !name.trim().contains(char::is_whitespace)
                && !name.contains('#')
            {
                let value = if ty.starts_with("string") {
                    value.trim()
                } else {
                    value.split('#').next().unwrap_or_default().trim()
                };
                constants.push(Constant {
                    ty: ty.to_string(),
                    name: name.trim().to_string(),
                    value: value.to_string(),
                });
                continue;
            }
            let rest = rest.split('#').next().unwrap_or_default();
            // A field: `TYPE NAME`, and in ROS 2 perhaps a default after it.
            let Some(field_name) = rest.split_whitespace().next() else {
                return Err(DecodeError::Definition {
                    line,
                    reason: format!("`{ty}` has no field name"),
                });
            };
            let (base, repeat) = parse_repeat(ty).ok_or_else(|| DecodeError::Definition {
                line,
                reason: format!("`{ty}` is not a type"),
            })?;
            // A bounded string, `string<=10`, is a string on the wire.
            let base = base.split_once("<=").map_or(base, |(b, _)| b);
            let ty = Primitive::parse(base, ros1).ok_or_else(|| base.to_string());
            fields.push(Unresolved {
                name: Arc::from(field_name),
                ty,
                repeat,
                line,
            });
        }

        if !ros1 {
            // Foxglove reads ROS 2's times as primitives and never looks for their
            // definitions, so a writer may leave them out.
            for time in ROS2_TIMES {
                let wanted = sections.iter().any(|(name, fields, _)| {
                    let package = name.split('/').next().unwrap_or_default();
                    fields.iter().any(
                        |f| matches!(&f.ty, Err(named) if resolve(named, package, false) == time),
                    )
                });
                if wanted && !sections.iter().any(|(name, _, _)| name == time) {
                    let field = |name: &str, ty| Unresolved {
                        name: Arc::from(name),
                        ty: Ok(ty),
                        repeat: Repeat::Once,
                        line: 0,
                    };
                    sections.push((
                        time.to_string(),
                        vec![
                            field("sec", Primitive::Int32),
                            field("nanosec", Primitive::UInt32),
                        ],
                        Vec::new(),
                    ));
                }
            }
        }

        let index: HashMap<String, usize> = sections
            .iter()
            .enumerate()
            .map(|(i, (name, _, _))| (name.clone(), i))
            .collect();
        let mut types = Vec::with_capacity(sections.len());
        for (name, fields, constants) in &sections {
            let package = name.split('/').next().unwrap_or_default();
            let fields = fields
                .iter()
                .map(|f| {
                    let ty = match &f.ty {
                        Ok(primitive) => FieldType::Primitive(*primitive),
                        Err(named) => {
                            let full = resolve(named, package, ros1);
                            let found = index.get(&full).ok_or_else(|| DecodeError::Definition {
                                line: f.line,
                                reason: format!(
                                    "`{name}` uses `{full}`, whose definition was not sent with it"
                                ),
                            })?;
                            FieldType::Message(*found)
                        }
                    };
                    Ok(Field {
                        name: if ros1 {
                            Arc::clone(&f.name)
                        } else {
                            shown_name(name, &f.name)
                        },
                        ty,
                        repeat: f.repeat,
                    })
                })
                .collect::<Result<_, DecodeError>>()?;
            types.push(MessageType {
                name: name.clone(),
                fields,
                constants: constants.clone(),
            });
        }
        Ok(Definitions { types })
    }
}

/// `pkg/msg/Type` and `pkg/Type` are the same type.
fn normalize(name: &str) -> String {
    name.trim().replacen("/msg/", "/", 1)
}

fn resolve(named: &str, package: &str, ros1: bool) -> String {
    if named.contains('/') {
        normalize(named)
    } else if ros1 && named == "Header" {
        "std_msgs/Header".to_string()
    } else {
        format!("{package}/{named}")
    }
}

/// `type[]`, `type[N]`, `type[<=N]`, or `type`.
fn parse_repeat(ty: &str) -> Option<(&str, Repeat)> {
    let Some((base, bracket)) = ty.split_once('[') else {
        return Some((ty, Repeat::Once));
    };
    let inside = bracket.strip_suffix(']')?;
    let repeat = if inside.is_empty() || inside.starts_with("<=") {
        Repeat::Sequence
    } else {
        Repeat::Fixed(inside.parse().ok()?)
    };
    Some((base, repeat))
}

#[cfg(test)]
mod tests {
    use super::*;

    const POSE_ROS2: &str = include_str!("../fixtures/ros2/fixture_pose/schema");
    const POSE_ROS1: &str = include_str!("../fixtures/ros1/fixture_pose/schema");
    const LOG_ROS2: &str = include_str!("../fixtures/ros2/rosout/schema");

    fn names(defs: &Definitions, index: usize) -> Vec<&str> {
        defs.types[index].fields.iter().map(|f| &*f.name).collect()
    }

    fn type_named<'a>(defs: &'a Definitions, name: &str) -> &'a MessageType {
        defs.types
            .iter()
            .find(|t| t.name == name)
            .expect("the type is there")
    }

    #[test]
    fn parse_should_resolve_a_real_ros2_definition_with_its_dependencies() {
        let defs = Definitions::parse("geometry_msgs/msg/PoseStamped", POSE_ROS2, false).unwrap();

        assert_eq!(defs.types[0].name, "geometry_msgs/PoseStamped");
        assert_eq!(names(&defs, 0), ["header", "pose"]);
        // `Pose` alone means the same package's Pose.
        let pose = &defs.types[0].fields[1];
        assert!(
            matches!(pose.ty, FieldType::Message(i) if defs.types[i].name == "geometry_msgs/Pose")
        );
        // Quaternion's fields carry defaults (`float64 w 1`), which are not fields.
        let quaternion = type_named(&defs, "geometry_msgs/Quaternion");
        assert_eq!(quaternion.fields.len(), 4);
        assert!(
            quaternion
                .fields
                .iter()
                .all(|f| f.ty == FieldType::Primitive(Primitive::Float64))
        );
    }

    fn fields<'a>(defs: &'a Definitions, name: &str) -> Vec<(&'a str, FieldType)> {
        type_named(defs, name)
            .fields
            .iter()
            .map(|f| (&*f.name, f.ty))
            .collect()
    }

    /// The name and shape of ROS 2's time types, as Foxglove reads them.
    const SEC_NSEC: [(&str, FieldType); 2] = [
        ("sec", FieldType::Primitive(Primitive::Int32)),
        ("nsec", FieldType::Primitive(Primitive::UInt32)),
    ];

    // Foxglove reads both as ROS 1's `{sec, nsec}`: `@foxglove/rosmsg` (buildRos2Type.ts,
    // `normalizeType`) makes them its `time` and `duration`, which
    // `@foxglove/rosmsg2-serialization` (MessageReader.ts) reads as `{sec, nsec}`.
    #[test]
    fn parse_should_name_ros2_times_nanoseconds_nsec_as_foxglove_does() {
        let text = format!(
            "builtin_interfaces/Duration wait\n{POSE_ROS2}\n{}\nMSG: builtin_interfaces/Duration\nint32 sec\nuint32 nanosec\n",
            "=".repeat(80)
        );
        let defs = Definitions::parse("geometry_msgs/msg/PoseStamped", &text, false).unwrap();

        assert_eq!(fields(&defs, "builtin_interfaces/Time"), SEC_NSEC);
        assert_eq!(fields(&defs, "builtin_interfaces/Duration"), SEC_NSEC);
    }

    #[test]
    fn parse_should_keep_a_field_named_nanosec_in_any_other_type() {
        let defs = Definitions::parse("pkg/Stamp", "int32 sec\nuint32 nanosec\n", false).unwrap();
        assert_eq!(names(&defs, 0), ["sec", "nanosec"]);
    }

    // Foxglove never needs their definitions, since it reads them as primitives
    // (buildRos2Type.ts, `normalizeType`), so a writer may leave them out.
    #[test]
    fn parse_should_know_ros2s_times_when_the_definition_leaves_them_out() {
        let defs = Definitions::parse(
            "pkg/Times",
            "builtin_interfaces/Time stamp\nbuiltin_interfaces/msg/Duration[] waits\n",
            false,
        )
        .unwrap();

        assert_eq!(fields(&defs, "builtin_interfaces/Time"), SEC_NSEC);
        assert_eq!(fields(&defs, "builtin_interfaces/Duration"), SEC_NSEC);
    }

    #[test]
    fn parse_should_read_ros1_header_and_time() {
        let defs = Definitions::parse("geometry_msgs/PoseStamped", POSE_ROS1, true).unwrap();

        let header = type_named(&defs, "std_msgs/Header");
        assert_eq!(
            header
                .fields
                .iter()
                .map(|f| (&*f.name, f.ty))
                .collect::<Vec<_>>(),
            vec![
                ("seq", FieldType::Primitive(Primitive::UInt32)),
                ("stamp", FieldType::Primitive(Primitive::Time)),
                ("frame_id", FieldType::Primitive(Primitive::String)),
            ]
        );
    }

    #[test]
    fn parse_should_keep_constants_apart_from_fields() {
        let defs = Definitions::parse("rcl_interfaces/msg/Log", LOG_ROS2, false).unwrap();

        assert_eq!(
            names(&defs, 0),
            ["stamp", "level", "name", "msg", "file", "function", "line"]
        );
        assert_eq!(
            defs.types[0]
                .constants
                .iter()
                .map(|c| (&*c.name, &*c.value))
                .collect::<Vec<_>>(),
            vec![
                ("DEBUG", "10"),
                ("INFO", "20"),
                ("WARN", "30"),
                ("ERROR", "40"),
                ("FATAL", "50")
            ]
        );
    }

    #[test]
    fn parse_should_read_every_kind_of_array_and_bounded_string() {
        let text = "float64[9] covariance\nstring[] names\nint32[<=5] few\nstring<=10 short\nstring<=10[<=3] shorts\n";

        let defs = Definitions::parse("pkg/Arrays", text, false).unwrap();

        assert_eq!(
            defs.types[0]
                .fields
                .iter()
                .map(|f| (f.ty, f.repeat))
                .collect::<Vec<_>>(),
            vec![
                (FieldType::Primitive(Primitive::Float64), Repeat::Fixed(9)),
                (FieldType::Primitive(Primitive::String), Repeat::Sequence),
                (FieldType::Primitive(Primitive::Int32), Repeat::Sequence),
                (FieldType::Primitive(Primitive::String), Repeat::Once),
                (FieldType::Primitive(Primitive::String), Repeat::Sequence),
            ]
        );
    }

    #[test]
    fn parse_should_keep_a_hash_inside_a_string_constant() {
        let defs =
            Definitions::parse("pkg/C", "string TAG=a # b\nint32 N=3 # three\n", true).unwrap();
        let values: Vec<_> = defs.types[0].constants.iter().map(|c| &*c.value).collect();
        assert_eq!(values, ["a # b", "3"]);
    }

    #[test]
    fn parse_should_say_which_dependency_is_missing() {
        let error = Definitions::parse("pkg/A", "pkg/B b\n", false).unwrap_err();
        assert!(
            matches!(&error, DecodeError::Definition { line: 1, reason } if reason.contains("pkg/B")),
            "{error:?}"
        );
    }

    #[test]
    fn parse_should_take_byte_as_signed_in_ros1_and_unsigned_in_ros2() {
        let ros1 = Definitions::parse("pkg/B", "byte b\n", true).unwrap();
        let ros2 = Definitions::parse("pkg/B", "byte b\n", false).unwrap();
        assert_eq!(
            ros1.types[0].fields[0].ty,
            FieldType::Primitive(Primitive::Int8)
        );
        assert_eq!(
            ros2.types[0].fields[0].ty,
            FieldType::Primitive(Primitive::UInt8)
        );
    }
}
