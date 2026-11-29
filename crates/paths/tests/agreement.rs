//! Compiled readers against evaluation, on many made-up messages of a type with every kind
//! of field a definition can have: each primitive, ROS 1 times, byte arrays, fixed arrays
//! and sequences of primitives, strings and messages, messages of fixed size whose padding
//! depends on where they start, messages whose size varies, and empty messages. Each is
//! written in ROS 1 and in every CDR layout, and every path must read the same from the
//! bytes as from the value. Corrupt and cut-off messages must give an error, never a
//! panic.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::sync::Arc;

use disrupt_decode::{Definitions, FieldType, Primitive, Repeat, Value};
use disrupt_paths::{Path, Variables};
use support::{FORMATS, Schema, decode, encode, json};

const RICH: Schema = Schema {
    name: "test/Rich",
    text: "\
bool flag
int8 i8
uint8 u8
int16 i16
uint16 u16
int32 i32
uint32 u32
int64 i64
uint64 u64
float32 f32
float64 f64
string text
time t
duration d
uint8[] blob
uint8[3] trio
int16[] shorts
float64[2] pair
string[] words
string[2] two_words
Point[] points
Point[2] corners
Item[] items
Item[2] fixed_items
Empty nothing
Empty[] nothings
Item last
===
MSG: test/Point
uint8 tag
float64 x
float32 y
===
MSG: test/Item
uint8 OFF=0
uint8 ON=1
string name
uint8 state
Point[] path
int64 id
bool[] bits
===
MSG: test/Empty
",
};

const PATHS: &[&str] = &[
    "/r",
    "/r.flag",
    "/r.i8",
    "/r.u8",
    "/r.i16",
    "/r.u16",
    "/r.i32",
    "/r.u32",
    "/r.i64",
    "/r.u64",
    "/r.f32",
    "/r.f64",
    "/r.text",
    "/r.t",
    "/r.t.sec",
    "/r.t.nsec",
    "/r.d.sec",
    "/r.d.nsec",
    "/r.blob",
    "/r.blob[0]",
    "/r.blob[-1]",
    "/r.blob[:]",
    "/r.blob[1:2]",
    "/r.blob.@length",
    "/r.trio[2]",
    "/r.trio.@norm",
    "/r.shorts[:]",
    "/r.shorts[-2:]",
    "/r.pair[1]",
    "/r.pair.@norm",
    "/r.words[1]",
    "/r.words[:]",
    "/r.two_words[-1]",
    "/r.points",
    "/r.points[1].x",
    "/r.points[:].y",
    "/r.points[-1].tag",
    "/r.points[:]{tag>100}.x",
    "/r.corners",
    "/r.corners[1].y",
    "/r.corners[:].x.@abs",
    "/r.items",
    "/r.items[:].name",
    "/r.items[1].path[:].x",
    "/r.items[:].path[-1].y",
    "/r.items[:]{state==ON}.id",
    "/r.items[:]{name==\"b\"}{state<128}.bits",
    "/r.items[0].bits[:]",
    "/r.items.@length",
    "/r.fixed_items[1].path",
    "/r.fixed_items[:].id",
    "/r.fixed_items[:].path[:]{tag<=50}",
    "/r.nothing",
    "/r.nothings",
    "/r.nothings.@length",
    "/r.last",
    "/r.last.path[:].tag",
    "/r.last.id",
    "/r{flag==true}.last.name",
    "/r{u8>=128}.text",
    "/r{text==\"b\"}.f64",
    "/r{i64<0}{u16!=0}.u16",
    "/r{t.sec>2000000000}.t",
    "/r{d.sec<0}.d",
    "/r{f32<0.5}.f32",
    "/r{last.state==OFF}.last.path",
    "/r.items[$i].name",
    "/r.points[$a:$b].x",
    "/r{i32>$k}.i32",
    "/r.f64.@mul($k).@add(1)",
];

fn variables() -> Variables {
    [("i", 1), ("a", -2), ("b", 5), ("k", 0)]
        .into_iter()
        .map(|(n, v)| (n.to_string(), Value::Int(v)))
        .collect()
}

/// A small, fixed, repeatable source of made-up values (xorshift64*).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn time(sec: i64, nsec: u32) -> Value {
    Value::Message(vec![
        (Arc::from("sec"), Value::Int(sec)),
        (Arc::from("nsec"), Value::UInt(u64::from(nsec))),
    ])
}

/// A value of each field as the decoder would give it.
fn made_up(definitions: &Definitions, m: usize, rng: &mut Rng) -> Value {
    Value::Message(
        definitions.types[m]
            .fields
            .iter()
            .map(|field| {
                let value = match field.repeat {
                    Repeat::Once => one(definitions, field.ty, rng),
                    Repeat::Fixed(n) => many(definitions, field.ty, n, rng),
                    Repeat::Sequence => {
                        let n = rng.below(4);
                        many(definitions, field.ty, n, rng)
                    }
                };
                (Arc::clone(&field.name), value)
            })
            .collect(),
    )
}

fn many(definitions: &Definitions, ty: FieldType, n: usize, rng: &mut Rng) -> Value {
    if ty == FieldType::Primitive(Primitive::UInt8) {
        return Value::Bytes((0..n).map(|_| rng.next() as u8).collect());
    }
    Value::Array((0..n).map(|_| one(definitions, ty, rng)).collect())
}

const WORDS: [&str; 5] = ["", "a", "b", "map", "a longer word, with ünïcödé"];

fn one(definitions: &Definitions, ty: FieldType, rng: &mut Rng) -> Value {
    let p = match ty {
        FieldType::Message(m) => return made_up(definitions, m, rng),
        FieldType::Primitive(p) => p,
    };
    let bits = rng.next();
    match p {
        Primitive::Bool => Value::Bool(bits & 1 == 1),
        Primitive::Int8 => Value::Int(i64::from(bits as i8)),
        // Small values half the time, so that filters on enum names match often.
        Primitive::UInt8 if bits & 0x100 == 0 => Value::UInt(bits % 3),
        Primitive::UInt8 => Value::UInt(u64::from(bits as u8)),
        Primitive::Int16 => Value::Int(i64::from(bits as i16)),
        Primitive::UInt16 => Value::UInt(u64::from(bits as u16)),
        Primitive::Int32 => Value::Int(i64::from(bits as i32)),
        Primitive::UInt32 => Value::UInt(u64::from(bits as u32)),
        Primitive::Int64 => Value::Int(bits as i64),
        Primitive::UInt64 => Value::UInt(bits),
        Primitive::Float32 => Value::Float(f64::from((bits % 2000) as f32 / 1000.0 - 1.0)),
        Primitive::Float64 => Value::Float((bits % 100_000) as f64 / 7.0 - 5000.0),
        Primitive::String | Primitive::WString => {
            Value::String(WORDS[rng.below(WORDS.len())].to_string())
        }
        // Seconds both ROS versions read alike: ROS 2 reads a `time`'s seconds signed and
        // ROS 1 unsigned, as Foxglove does; unit tests in `reader.rs` cover the difference.
        Primitive::Time => time(
            i64::from(bits as u32 & 0x7fff_ffff),
            (bits >> 32) as u32 % 1_000_000_000,
        ),
        Primitive::Duration => time(i64::from(bits as i32), (bits >> 32) as u32 % 1_000_000_000),
    }
}

fn messages(count: usize) -> Vec<Value> {
    let definitions = RICH.definitions(support::Format::Ros1);
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    (0..count)
        .map(|_| made_up(&definitions, 0, &mut rng))
        .collect()
}

#[test]
fn compiled_readers_should_agree_with_evaluation_on_every_layout() {
    let messages = messages(300);
    let vars = variables();
    let mut found = vec![0usize; PATHS.len()];
    let mut missed = vec![0usize; PATHS.len()];
    for format in FORMATS {
        let decoder = RICH.decoder(format);
        let definitions = decoder.definitions();
        let compiled: Vec<_> = PATHS
            .iter()
            .map(|path| {
                let checked = Path::parse(path)
                    .unwrap()
                    .check(definitions)
                    .unwrap_or_else(|e| panic!("{path}: {e}"));
                let reader = checked.compile(format.encoding());
                (checked, reader)
            })
            .collect();
        for (n, message) in messages.iter().enumerate() {
            let bytes = encode(definitions, message, format);
            assert_eq!(
                &decode(&decoder, &bytes, format),
                message,
                "message {n} in {format:?}"
            );
            for (i, (path, (checked, reader))) in PATHS.iter().zip(&compiled).enumerate() {
                let want = json(&checked.evaluate(message, &vars));
                let read = reader
                    .read(&bytes, &vars)
                    .unwrap_or_else(|e| panic!("{path}, message {n} in {format:?}: {e}"));
                assert_eq!(json(&read), want, "{path}, message {n} in {format:?}");
                let first = reader.read_first(&bytes, &vars).unwrap();
                // read_number takes a shorter way where it can, and must give the same.
                let number = reader.read_number(&bytes, &vars).unwrap();
                let first_number = first.as_ref().and_then(Value::as_f64);
                assert!(
                    number == first_number
                        || number
                            .zip(first_number)
                            .is_some_and(|(a, b)| a.is_nan() && b.is_nan()),
                    "{path}, message {n} in {format:?}: {number:?} != {first_number:?}"
                );
                let first = first.map(|v| v.to_json());
                assert_eq!(
                    first.as_ref(),
                    want.first(),
                    "{path}, message {n} in {format:?}"
                );
                if want.is_empty() {
                    missed[i] += 1;
                } else {
                    found[i] += 1;
                }
            }
        }
    }
    // Each path gave something somewhere, and each filter also turned something away.
    for (i, path) in PATHS.iter().enumerate() {
        assert!(found[i] > 0, "{path} never gave a value");
        if path.contains('{') {
            assert!(missed[i] > 0, "{path} never turned a message away");
        }
    }
}

#[test]
fn a_cut_off_message_should_give_an_error_or_what_it_holds_never_a_panic() {
    let messages = messages(40);
    let vars = variables();
    for format in FORMATS {
        let decoder = RICH.decoder(format);
        let definitions = decoder.definitions();
        let readers: Vec<_> = PATHS
            .iter()
            .map(|path| {
                Path::parse(path)
                    .unwrap()
                    .check(definitions)
                    .unwrap()
                    .compile(format.encoding())
            })
            .collect();
        for message in &messages {
            let bytes = encode(definitions, message, format);
            for end in 0..bytes.len() {
                for reader in &readers {
                    let _ = reader.read(&bytes[..end], &vars);
                }
            }
        }
    }
}

#[test]
fn corrupt_bytes_should_give_an_error_or_values_never_a_panic() {
    let vars = variables();
    let mut rng = Rng(42);
    for format in FORMATS {
        let definitions: Definitions = RICH.definitions(format);
        let readers: Vec<_> = PATHS
            .iter()
            .map(|path| {
                Path::parse(path)
                    .unwrap()
                    .check(&definitions)
                    .unwrap()
                    .compile(format.encoding())
            })
            .collect();
        for message in messages(20) {
            let clean = encode(&definitions, &message, format);
            for _ in 0..50 {
                let mut bytes = clean.clone();
                for _ in 0..1 + rng.below(4) {
                    let at = rng.below(bytes.len());
                    // Keep CDR's header readable, so the walk itself is exercised.
                    if matches!(format, support::Format::Cdr { .. }) && at < 4 {
                        continue;
                    }
                    bytes[at] = rng.next() as u8;
                }
                for reader in &readers {
                    let _ = reader.read(&bytes, &vars);
                }
            }
        }
    }
}
