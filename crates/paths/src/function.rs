//! FoxQL's functions, as `.@abs` or `.@rpy`, applied to one value.
//!
//! Scalar functions follow JavaScript's `Math`, as Foxglove's do: `@round` rounds a half
//! up (towards positive infinity), `@sign` gives 0 for 0. Booleans count as 0 and 1, as
//! Plot draws them. Every number a function gives is a 64-bit float, except `@length`'s
//! count. A value a function cannot take (text given to `@abs`, a message without `x` and
//! `y` given to `@norm`) gives no value, as Foxglove gives `undefined`.
//!
//! The Euler conversions follow the orders Foxglove's documentation gives: `@rpy` is
//! intrinsic X then Y then Z (`R = Rx(roll)·Ry(pitch)·Rz(yaw)`), `@ypr` intrinsic Z, Y, X
//! (ROS's usual roll, pitch and yaw) and `@yrp` intrinsic Z, X, Y. Each recovers the middle
//! angle within ±π/2 and the others within ±π, and at the middle angle's singularity puts
//! the whole turn on the first axis and 0 on the last. The arithmetic is three.js's
//! (`Euler.setFromRotationMatrix`, `Quaternion.setFromEuler`), the library Foxglove's
//! app draws with; a quaternion is taken as it is, not normalised first.

use std::f64::consts::PI;
use std::sync::Arc;

use disrupt_decode::Value;

use crate::Variables;

/// A function of one number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scalar {
    Abs,
    Acos,
    Asin,
    Atan,
    Ceil,
    Cos,
    Degrees,
    Log,
    Log1p,
    Log2,
    Log10,
    Negative,
    Radians,
    Round,
    Sign,
    Sin,
    Sqrt,
    Tan,
    Trunc,
}

const SCALARS: [(&str, Scalar); 19] = [
    ("abs", Scalar::Abs),
    ("acos", Scalar::Acos),
    ("asin", Scalar::Asin),
    ("atan", Scalar::Atan),
    ("ceil", Scalar::Ceil),
    ("cos", Scalar::Cos),
    ("degrees", Scalar::Degrees),
    ("log", Scalar::Log),
    ("log1p", Scalar::Log1p),
    ("log2", Scalar::Log2),
    ("log10", Scalar::Log10),
    ("negative", Scalar::Negative),
    ("radians", Scalar::Radians),
    ("round", Scalar::Round),
    ("sign", Scalar::Sign),
    ("sin", Scalar::Sin),
    ("sqrt", Scalar::Sqrt),
    ("tan", Scalar::Tan),
    ("trunc", Scalar::Trunc),
];

impl Scalar {
    pub(crate) fn name(self) -> &'static str {
        SCALARS
            .iter()
            .find(|(_, s)| *s == self)
            .map_or("", |(name, _)| name)
    }

    pub(crate) fn apply(self, x: f64) -> f64 {
        match self {
            Scalar::Abs => x.abs(),
            Scalar::Acos => x.acos(),
            Scalar::Asin => x.asin(),
            Scalar::Atan => x.atan(),
            Scalar::Ceil => x.ceil(),
            Scalar::Cos => x.cos(),
            Scalar::Degrees => x * 180.0 / PI,
            Scalar::Log => x.ln(),
            Scalar::Log1p => x.ln_1p(),
            Scalar::Log2 => x.log2(),
            Scalar::Log10 => x.log10(),
            Scalar::Negative => -x,
            Scalar::Radians => x * PI / 180.0,
            Scalar::Round => {
                // JavaScript's Math.round: a half goes up, so -2.5 becomes -2. Adding 0.5
                // and flooring would turn 0.49999999999999994 into 1.
                let floor = x.floor();
                if x - floor >= 0.5 { floor + 1.0 } else { floor }
            }
            // Rust's signum gives 1 for 0; JavaScript's Math.sign gives 0 (and NaN for NaN).
            Scalar::Sign => {
                if x > 0.0 {
                    1.0
                } else if x < 0.0 {
                    -1.0
                } else {
                    x
                }
            }
            Scalar::Sin => x.sin(),
            Scalar::Sqrt => x.sqrt(),
            Scalar::Tan => x.tan(),
            Scalar::Trunc => x.trunc(),
        }
    }
}

/// Arithmetic with one number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Arith {
    Add,
    Sub,
    Mul,
    Div,
}

impl Arith {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Arith::Add => "add",
            Arith::Sub => "sub",
            Arith::Mul => "mul",
            Arith::Div => "div",
        }
    }

    pub(crate) fn apply(self, x: f64, operand: f64) -> f64 {
        match self {
            Arith::Add => x + operand,
            Arith::Sub => x - operand,
            Arith::Mul => x * operand,
            Arith::Div => x / operand,
        }
    }
}

/// The number an arithmetic function takes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Operand {
    Number(f64),
    Var(Arc<str>),
}

impl Operand {
    /// Its value, if a variable it names is set to a number.
    pub(crate) fn value(&self, variables: &Variables) -> Option<f64> {
        match self {
            Operand::Number(n) => Some(*n),
            Operand::Var(name) => variables.get(&**name).and_then(Value::as_f64),
        }
    }
}

/// The order an Euler conversion composes its rotations in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Order {
    /// Intrinsic X, Y, Z.
    Rpy,
    /// Intrinsic Z, Y, X.
    Ypr,
    /// Intrinsic Z, X, Y.
    Yrp,
}

impl Order {
    /// The names of the angles, in the order the function gives them.
    pub(crate) fn names(self) -> [&'static str; 3] {
        match self {
            Order::Rpy => ["roll", "pitch", "yaw"],
            Order::Ypr => ["yaw", "pitch", "roll"],
            Order::Yrp => ["yaw", "roll", "pitch"],
        }
    }
}

/// A function over a series of samples, which needs the samples before each one: Plot's
/// `@delta`, `@derivative`, `@integral` and `@timedelta`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeriesKind {
    /// The change from the sample before: `y[n] - y[n-1]`.
    Delta,
    /// The rate of change from the sample before, per second.
    Derivative,
    /// The running total of the trapezoids between samples, in value-seconds.
    Integral,
    /// The seconds since the sample before.
    TimeDelta,
}

impl SeriesKind {
    /// Its name in a path, without the `@`.
    pub fn name(self) -> &'static str {
        match self {
            SeriesKind::Delta => "delta",
            SeriesKind::Derivative => "derivative",
            SeriesKind::Integral => "integral",
            SeriesKind::TimeDelta => "timedelta",
        }
    }
}

/// One function.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Function {
    Scalar(Scalar),
    Arith(Arith, Operand),
    Length,
    Norm,
    Euler(Order),
    /// Roll, pitch and yaw to a quaternion, the inverse of `@rpy`.
    Quat,
    QuatXyzw,
    QuatWxyz,
    Series(SeriesKind),
}

/// Every function's name, in the order Foxglove's documentation lists them.
pub(crate) const NAMES: [&str; 35] = [
    "abs",
    "acos",
    "asin",
    "atan",
    "ceil",
    "cos",
    "degrees",
    "log",
    "log1p",
    "log2",
    "log10",
    "negative",
    "radians",
    "round",
    "sign",
    "sin",
    "sqrt",
    "tan",
    "trunc",
    "add",
    "sub",
    "mul",
    "div",
    "length",
    "norm",
    "rpy",
    "ypr",
    "yrp",
    "quat",
    "quat_xyzw",
    "quat_wxyz",
    "delta",
    "derivative",
    "integral",
    "timedelta",
];

/// What a function does, in a few words, for autocompletion.
pub(crate) fn describe(name: &str) -> &'static str {
    match name {
        "abs" => "absolute value",
        "acos" => "arc cosine, in radians",
        "asin" => "arc sine, in radians",
        "atan" => "arc tangent, in radians",
        "ceil" => "round up",
        "cos" => "cosine of radians",
        "degrees" => "radians to degrees",
        "log" => "natural logarithm",
        "log1p" => "natural logarithm of 1 + value",
        "log2" => "base-2 logarithm",
        "log10" => "base-10 logarithm",
        "negative" => "negate",
        "radians" => "degrees to radians",
        "round" => "round to the nearest whole number",
        "sign" => "-1, 0 or 1",
        "sin" => "sine of radians",
        "sqrt" => "square root",
        "tan" => "tangent of radians",
        "trunc" => "drop the fraction",
        "add" => "add a number: @add(2)",
        "sub" => "subtract a number: @sub(2)",
        "mul" => "multiply by a number: @mul(2)",
        "div" => "divide by a number: @div(2)",
        "length" => "number of elements",
        "norm" => "magnitude of a vector or array",
        "rpy" => "quaternion to roll, pitch, yaw (XYZ)",
        "ypr" => "quaternion to yaw, pitch, roll (ZYX)",
        "yrp" => "quaternion to yaw, roll, pitch (ZXY)",
        "quat" => "roll, pitch, yaw to quaternion",
        "quat_xyzw" => "[x, y, z, w] array to quaternion",
        "quat_wxyz" => "[w, x, y, z] array to quaternion",
        "delta" => "change from the sample before",
        "derivative" => "rate of change per second",
        "integral" => "running integral over time",
        "timedelta" => "seconds since the sample before",
        _ => "",
    }
}

/// A function as its name gives it: complete, or waiting for its number.
pub(crate) enum Named {
    Ready(Function),
    Arith(Arith),
}

pub(crate) fn named(name: &str) -> Option<Named> {
    if let Some((_, scalar)) = SCALARS.iter().find(|(n, _)| *n == name) {
        return Some(Named::Ready(Function::Scalar(*scalar)));
    }
    let function = match name {
        "add" => return Some(Named::Arith(Arith::Add)),
        "sub" => return Some(Named::Arith(Arith::Sub)),
        "mul" => return Some(Named::Arith(Arith::Mul)),
        "div" => return Some(Named::Arith(Arith::Div)),
        "length" => Function::Length,
        "norm" => Function::Norm,
        "rpy" => Function::Euler(Order::Rpy),
        "ypr" => Function::Euler(Order::Ypr),
        "yrp" => Function::Euler(Order::Yrp),
        "quat" => Function::Quat,
        "quat_xyzw" => Function::QuatXyzw,
        "quat_wxyz" => Function::QuatWxyz,
        "delta" => Function::Series(SeriesKind::Delta),
        "derivative" => Function::Series(SeriesKind::Derivative),
        "integral" => Function::Series(SeriesKind::Integral),
        "timedelta" => Function::Series(SeriesKind::TimeDelta),
        _ => return None,
    };
    Some(Named::Ready(function))
}

impl Function {
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Function::Scalar(scalar) => scalar.name(),
            Function::Arith(arith, _) => arith.name(),
            Function::Length => "length",
            Function::Norm => "norm",
            Function::Euler(Order::Rpy) => "rpy",
            Function::Euler(Order::Ypr) => "ypr",
            Function::Euler(Order::Yrp) => "yrp",
            Function::Quat => "quat",
            Function::QuatXyzw => "quat_xyzw",
            Function::QuatWxyz => "quat_wxyz",
            Function::Series(kind) => kind.name(),
        }
    }

    /// The function applied to one value. A series function needs the values before, so
    /// it gives nothing here; see [`crate::Series`].
    pub(crate) fn apply(&self, value: &Value, variables: &Variables) -> Option<Value> {
        match self {
            Function::Scalar(scalar) => Some(Value::Float(scalar.apply(value.as_f64()?))),
            Function::Arith(arith, operand) => Some(Value::Float(
                arith.apply(value.as_f64()?, operand.value(variables)?),
            )),
            Function::Length => match value {
                Value::Array(items) => Some(Value::UInt(items.len() as u64)),
                Value::Bytes(bytes) => Some(Value::UInt(bytes.len() as u64)),
                _ => None,
            },
            Function::Norm => norm(value).map(Value::Float),
            Function::Euler(order) => {
                let angles = euler(*order, quaternion_fields(value)?);
                let names = order.names();
                let by_name = |name: &str| match name {
                    "roll" => angles[0],
                    "pitch" => angles[1],
                    _ => angles[2],
                };
                Some(message(names.map(|n| (n, by_name(n)))))
            }
            Function::Quat => {
                let angle = |name: &str| value.get(name).and_then(Value::as_f64);
                let q = quaternion_from_rpy(angle("roll")?, angle("pitch")?, angle("yaw")?);
                Some(quaternion(q))
            }
            Function::QuatXyzw => {
                let [x, y, z, w] = four(value)?;
                Some(quaternion([x, y, z, w]))
            }
            Function::QuatWxyz => {
                let [w, x, y, z] = four(value)?;
                Some(quaternion([x, y, z, w]))
            }
            Function::Series(_) => None,
        }
    }
}

fn message<const N: usize>(fields: [(&str, f64); N]) -> Value {
    Value::Message(
        fields
            .into_iter()
            .map(|(name, value)| (Arc::from(name), Value::Float(value)))
            .collect(),
    )
}

fn quaternion([x, y, z, w]: [f64; 4]) -> Value {
    message([("x", x), ("y", y), ("z", z), ("w", w)])
}

fn number_field(value: &Value, name: &str) -> Option<f64> {
    value.get(name).and_then(Value::as_f64)
}

fn quaternion_fields(value: &Value) -> Option<[f64; 4]> {
    Some([
        number_field(value, "x")?,
        number_field(value, "y")?,
        number_field(value, "z")?,
        number_field(value, "w")?,
    ])
}

/// The numbers of an array, each as a float; `None` if any is not a number.
fn numbers(value: &Value) -> Option<Vec<f64>> {
    match value {
        Value::Array(items) => items.iter().map(Value::as_f64).collect(),
        Value::Bytes(bytes) => Some(bytes.iter().map(|b| f64::from(*b)).collect()),
        _ => None,
    }
}

fn four(value: &Value) -> Option<[f64; 4]> {
    match numbers(value)?[..] {
        [a, b, c, d] if [a, b, c, d].iter().all(|n| n.is_finite()) => Some([a, b, c, d]),
        _ => None,
    }
}

fn norm(value: &Value) -> Option<f64> {
    if let Some(all) = numbers(value) {
        return Some(all.iter().map(|n| n * n).sum::<f64>().sqrt());
    }
    let x = number_field(value, "x")?;
    let y = number_field(value, "y")?;
    let z = match value.get("z") {
        Some(z) => z.as_f64()?,
        None => 0.0,
    };
    Some((x * x + y * y + z * z).sqrt())
}

/// Beyond this, the middle angle is taken to be at its singularity; three.js's threshold.
const GIMBAL_LOCK: f64 = 0.999_999_9;

/// The rotation matrix of a quaternion, `[row][column]`.
fn matrix([x, y, z, w]: [f64; 4]) -> [[f64; 3]; 3] {
    let (x2, y2, z2) = (x + x, y + y, z + z);
    let (xx, xy, xz) = (x * x2, x * y2, x * z2);
    let (yy, yz, zz) = (y * y2, y * z2, z * z2);
    let (wx, wy, wz) = (w * x2, w * y2, w * z2);
    [
        [1.0 - (yy + zz), xy - wz, xz + wy],
        [xy + wz, 1.0 - (xx + zz), yz - wx],
        [xz - wy, yz + wx, 1.0 - (xx + yy)],
    ]
}

/// Roll, pitch and yaw, in that order whatever the order of composition.
pub(crate) fn euler(order: Order, q: [f64; 4]) -> [f64; 3] {
    let m = matrix(q);
    match order {
        Order::Rpy => {
            let pitch = m[0][2].clamp(-1.0, 1.0).asin();
            if m[0][2].abs() < GIMBAL_LOCK {
                [(-m[1][2]).atan2(m[2][2]), pitch, (-m[0][1]).atan2(m[0][0])]
            } else {
                [m[2][1].atan2(m[1][1]), pitch, 0.0]
            }
        }
        Order::Ypr => {
            let pitch = (-m[2][0].clamp(-1.0, 1.0)).asin();
            if m[2][0].abs() < GIMBAL_LOCK {
                [m[2][1].atan2(m[2][2]), pitch, m[1][0].atan2(m[0][0])]
            } else {
                [0.0, pitch, (-m[0][1]).atan2(m[1][1])]
            }
        }
        Order::Yrp => {
            let roll = m[2][1].clamp(-1.0, 1.0).asin();
            if m[2][1].abs() < GIMBAL_LOCK {
                [roll, (-m[2][0]).atan2(m[2][2]), (-m[0][1]).atan2(m[1][1])]
            } else {
                [roll, 0.0, m[1][0].atan2(m[0][0])]
            }
        }
    }
}

/// The quaternion `[x, y, z, w]` of intrinsic X, Y, Z rotations.
pub(crate) fn quaternion_from_rpy(roll: f64, pitch: f64, yaw: f64) -> [f64; 4] {
    let (s1, c1) = (roll / 2.0).sin_cos();
    let (s2, c2) = (pitch / 2.0).sin_cos();
    let (s3, c3) = (yaw / 2.0).sin_cos();
    [
        s1 * c2 * c3 + c1 * s2 * s3,
        c1 * s2 * c3 - s1 * c2 * s3,
        c1 * c2 * s3 + s1 * s2 * c3,
        c1 * c2 * c3 - s1 * s2 * s3,
    ]
}

#[cfg(test)]
mod tests {
    use std::f64::consts::FRAC_PI_2;

    use super::*;

    fn none() -> Variables {
        Variables::new()
    }

    fn apply(function: Function, value: Value) -> Option<Value> {
        function.apply(&value, &none())
    }

    fn scalar(s: Scalar, x: f64) -> f64 {
        s.apply(x)
    }

    fn fields(pairs: &[(&str, Value)]) -> Value {
        Value::Message(
            pairs
                .iter()
                .map(|(n, v)| (Arc::from(*n), v.clone()))
                .collect(),
        )
    }

    fn floats(value: &Value, names: &[&str]) -> Vec<f64> {
        names
            .iter()
            .map(|n| value.get(n).and_then(Value::as_f64).unwrap())
            .collect()
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn scalar_functions_should_follow_javascript_math() {
        use Scalar::*;
        let cases = [
            (Abs, -2.5, 2.5),
            (Acos, 1.0, 0.0),
            (Asin, 1.0, FRAC_PI_2),
            (Atan, 1.0, PI / 4.0),
            (Ceil, 1.2, 2.0),
            (Cos, 0.0, 1.0),
            (Degrees, PI, 180.0),
            (Log, std::f64::consts::E, 1.0),
            (Log1p, 0.0, 0.0),
            (Log2, 8.0, 3.0),
            (Log10, 1000.0, 3.0),
            (Negative, 3.0, -3.0),
            (Radians, 180.0, PI),
            (Round, 2.5, 3.0),
            (Sign, -7.0, -1.0),
            (Sin, FRAC_PI_2, 1.0),
            (Sqrt, 9.0, 3.0),
            (Tan, 0.0, 0.0),
            (Trunc, -1.7, -1.0),
        ];
        for (s, x, want) in cases {
            assert!(
                close(scalar(s, x), want),
                "{}({x}) = {}",
                s.name(),
                scalar(s, x)
            );
        }
    }

    #[test]
    fn round_should_take_a_half_up_as_javascript_does() {
        assert_eq!(scalar(Scalar::Round, -2.5), -2.0);
        assert_eq!(scalar(Scalar::Round, 0.499_999_999_999_999_94), 0.0);
        assert_eq!(scalar(Scalar::Round, -2.6), -3.0);
    }

    #[test]
    fn sign_should_give_zero_for_zero_and_nan_for_nan() {
        assert_eq!(scalar(Scalar::Sign, 0.0), 0.0);
        assert_eq!(scalar(Scalar::Sign, 4.0), 1.0);
        assert!(scalar(Scalar::Sign, f64::NAN).is_nan());
    }

    #[test]
    fn scalar_functions_should_take_integers_and_booleans() {
        let abs = Function::Scalar(Scalar::Abs);
        assert_eq!(apply(abs.clone(), Value::Int(-3)), Some(Value::Float(3.0)));
        assert_eq!(apply(abs.clone(), Value::UInt(3)), Some(Value::Float(3.0)));
        assert_eq!(apply(abs, Value::Bool(true)), Some(Value::Float(1.0)));
    }

    #[test]
    fn scalar_functions_should_give_nothing_for_text() {
        assert_eq!(
            apply(Function::Scalar(Scalar::Abs), Value::String("x".into())),
            None
        );
    }

    #[test]
    fn arithmetic_should_use_its_number_or_variable() {
        let mut vars = Variables::new();
        vars.insert("k".into(), Value::Int(4));
        let value = Value::Float(3.0);
        let with = |arith, operand| Function::Arith(arith, operand).apply(&value, &vars);
        assert_eq!(
            with(Arith::Add, Operand::Number(1.0)),
            Some(Value::Float(4.0))
        );
        assert_eq!(
            with(Arith::Sub, Operand::Number(1.0)),
            Some(Value::Float(2.0))
        );
        assert_eq!(
            with(Arith::Mul, Operand::Var(Arc::from("k"))),
            Some(Value::Float(12.0))
        );
        assert_eq!(
            with(Arith::Div, Operand::Number(2.0)),
            Some(Value::Float(1.5))
        );
    }

    #[test]
    fn arithmetic_should_give_nothing_when_its_variable_is_not_set() {
        let f = Function::Arith(Arith::Mul, Operand::Var(Arc::from("missing")));
        assert_eq!(apply(f, Value::Float(3.0)), None);
    }

    #[test]
    fn length_should_count_arrays_and_bytes_only() {
        assert_eq!(
            apply(Function::Length, Value::Array(vec![Value::Int(1); 3])),
            Some(Value::UInt(3))
        );
        assert_eq!(
            apply(Function::Length, Value::Bytes(vec![])),
            Some(Value::UInt(0))
        );
        assert_eq!(apply(Function::Length, Value::String("abc".into())), None);
    }

    #[test]
    fn norm_should_take_a_vector_message() {
        let v = fields(&[
            ("x", Value::Float(1.0)),
            ("y", Value::Float(2.0)),
            ("z", Value::Float(2.0)),
        ]);
        assert_eq!(apply(Function::Norm, v), Some(Value::Float(3.0)));
    }

    #[test]
    fn norm_should_take_a_vector_without_z() {
        let v = fields(&[("x", Value::Float(3.0)), ("y", Value::Int(4))]);
        assert_eq!(apply(Function::Norm, v), Some(Value::Float(5.0)));
    }

    #[test]
    fn norm_should_take_arrays_of_numbers_and_bytes() {
        let array = Value::Array(vec![Value::Float(3.0), Value::Int(4)]);
        assert_eq!(apply(Function::Norm, array), Some(Value::Float(5.0)));
        assert_eq!(
            apply(Function::Norm, Value::Bytes(vec![3, 4])),
            Some(Value::Float(5.0))
        );
    }

    #[test]
    fn norm_should_give_nothing_without_x_and_y() {
        let v = fields(&[("x", Value::Float(3.0))]);
        assert_eq!(apply(Function::Norm, v), None);
        let text_z = fields(&[
            ("x", Value::Float(3.0)),
            ("y", Value::Float(3.0)),
            ("z", Value::String("z".into())),
        ]);
        assert_eq!(apply(Function::Norm, text_z), None);
    }

    type Matrix = [[f64; 3]; 3];

    fn multiply(a: Matrix, b: Matrix) -> Matrix {
        let mut out = [[0.0; 3]; 3];
        for (i, row) in out.iter_mut().enumerate() {
            for (j, cell) in row.iter_mut().enumerate() {
                *cell = (0..3).map(|k| a[i][k] * b[k][j]).sum();
            }
        }
        out
    }

    fn rx(a: f64) -> Matrix {
        let (s, c) = a.sin_cos();
        [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]]
    }

    fn ry(a: f64) -> Matrix {
        let (s, c) = a.sin_cos();
        [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]]
    }

    fn rz(a: f64) -> Matrix {
        let (s, c) = a.sin_cos();
        [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]]
    }

    /// The quaternion of a rotation matrix, by the usual method, independent of the code
    /// under test.
    fn from_matrix(m: Matrix) -> [f64; 4] {
        let trace = m[0][0] + m[1][1] + m[2][2];
        if trace > 0.0 {
            let s = 0.5 / (trace + 1.0).sqrt();
            [
                (m[2][1] - m[1][2]) * s,
                (m[0][2] - m[2][0]) * s,
                (m[1][0] - m[0][1]) * s,
                0.25 / s,
            ]
        } else if m[0][0] > m[1][1] && m[0][0] > m[2][2] {
            let s = 2.0 * (1.0 + m[0][0] - m[1][1] - m[2][2]).sqrt();
            [
                0.25 * s,
                (m[0][1] + m[1][0]) / s,
                (m[0][2] + m[2][0]) / s,
                (m[2][1] - m[1][2]) / s,
            ]
        } else if m[1][1] > m[2][2] {
            let s = 2.0 * (1.0 + m[1][1] - m[0][0] - m[2][2]).sqrt();
            [
                (m[0][1] + m[1][0]) / s,
                0.25 * s,
                (m[1][2] + m[2][1]) / s,
                (m[0][2] - m[2][0]) / s,
            ]
        } else {
            let s = 2.0 * (1.0 + m[2][2] - m[0][0] - m[1][1]).sqrt();
            [
                (m[0][2] + m[2][0]) / s,
                (m[1][2] + m[2][1]) / s,
                0.25 * s,
                (m[1][0] - m[0][1]) / s,
            ]
        }
    }

    const ROLL: f64 = 0.3;
    const PITCH: f64 = -0.7;
    const YAW: f64 = 2.1;

    fn assert_angles(got: [f64; 3], want: [f64; 3]) {
        assert_near(got, want, 1e-9);
    }

    fn assert_near(got: [f64; 3], want: [f64; 3], tolerance: f64) {
        assert!(
            got.iter().zip(want).all(|(g, w)| (g - w).abs() < tolerance),
            "{got:?} != {want:?}"
        );
    }

    #[test]
    fn rpy_should_undo_intrinsic_x_then_y_then_z() {
        let m = multiply(multiply(rx(ROLL), ry(PITCH)), rz(YAW));
        assert_angles(euler(Order::Rpy, from_matrix(m)), [ROLL, PITCH, YAW]);
    }

    #[test]
    fn ypr_should_undo_intrinsic_z_then_y_then_x() {
        let m = multiply(multiply(rz(YAW), ry(PITCH)), rx(ROLL));
        assert_angles(euler(Order::Ypr, from_matrix(m)), [ROLL, PITCH, YAW]);
    }

    #[test]
    fn yrp_should_undo_intrinsic_z_then_x_then_y() {
        let m = multiply(multiply(rz(YAW), rx(ROLL)), ry(PITCH));
        assert_angles(euler(Order::Yrp, from_matrix(m)), [ROLL, PITCH, YAW]);
    }

    #[test]
    fn euler_orders_should_differ_for_the_same_quaternion() {
        let q = from_matrix(multiply(multiply(rx(ROLL), ry(PITCH)), rz(YAW)));
        assert!(!close(euler(Order::Rpy, q)[2], euler(Order::Ypr, q)[2]));
    }

    #[test]
    fn euler_should_put_the_whole_turn_on_the_first_axis_at_gimbal_lock() {
        // At a middle angle of ±90° the first and last axes turn about the same line.
        // asin loses precision near ±1, so the middle angle is good to about 1e-8.
        let m = multiply(multiply(rx(0.4), ry(FRAC_PI_2)), rz(0.0));
        assert_near(
            euler(Order::Rpy, from_matrix(m)),
            [0.4, FRAC_PI_2, 0.0],
            1e-6,
        );
        let m = multiply(multiply(rz(0.4), ry(-FRAC_PI_2)), rx(0.0));
        assert_near(
            euler(Order::Ypr, from_matrix(m)),
            [0.0, -FRAC_PI_2, 0.4],
            1e-6,
        );
        let m = multiply(multiply(rz(0.4), rx(FRAC_PI_2)), ry(0.0));
        assert_near(
            euler(Order::Yrp, from_matrix(m)),
            [FRAC_PI_2, 0.0, 0.4],
            1e-6,
        );
    }

    #[test]
    fn euler_should_fold_a_yaw_past_pi_back_into_range() {
        let three_quarters = 1.5 * PI;
        let q = from_matrix(rz(three_quarters));
        assert_angles(euler(Order::Ypr, q), [0.0, 0.0, -FRAC_PI_2]);
    }

    #[test]
    fn euler_should_take_an_all_zero_quaternion_as_no_rotation() {
        assert_angles(euler(Order::Rpy, [0.0; 4]), [0.0, 0.0, 0.0]);
    }

    #[test]
    fn rpy_function_should_give_named_angles() {
        let half = (PI / 4.0).sin();
        let q = fields(&[
            ("x", Value::Float(0.0)),
            ("y", Value::Float(0.0)),
            ("z", Value::Float(half)),
            ("w", Value::Float(half)),
        ]);
        let rpy = apply(Function::Euler(Order::Rpy), q).unwrap();
        assert_angles(
            floats(&rpy, &["roll", "pitch", "yaw"]).try_into().unwrap(),
            [0.0, 0.0, FRAC_PI_2],
        );
    }

    #[test]
    fn euler_functions_should_name_their_angles_in_their_own_order() {
        let q = fields(&[
            ("x", Value::Float(0.0)),
            ("y", Value::Float(0.0)),
            ("z", Value::Float(0.0)),
            ("w", Value::Float(1.0)),
        ]);
        let names = |order| match apply(Function::Euler(order), q.clone()) {
            Some(Value::Message(fields)) => fields
                .iter()
                .map(|(n, _)| n.to_string())
                .collect::<Vec<_>>(),
            other => panic!("{other:?}"),
        };
        assert_eq!(names(Order::Ypr), ["yaw", "pitch", "roll"]);
        assert_eq!(names(Order::Yrp), ["yaw", "roll", "pitch"]);
    }

    #[test]
    fn euler_functions_should_give_nothing_without_a_quaternion() {
        let point = fields(&[
            ("x", Value::Float(0.0)),
            ("y", Value::Float(0.0)),
            ("z", Value::Float(0.0)),
        ]);
        assert_eq!(apply(Function::Euler(Order::Rpy), point), None);
    }

    #[test]
    fn quat_should_compose_intrinsic_x_then_y_then_z() {
        let want = from_matrix(multiply(multiply(rx(ROLL), ry(PITCH)), rz(YAW)));
        let got = quaternion_from_rpy(ROLL, PITCH, YAW);
        // q and -q are the same rotation.
        let sign = if (got[3] > 0.0) == (want[3] > 0.0) {
            1.0
        } else {
            -1.0
        };
        assert!(
            got.iter().zip(want).all(|(g, w)| close(*g, sign * w)),
            "{got:?} != {want:?}"
        );
    }

    #[test]
    fn quat_should_be_the_inverse_of_rpy() {
        let euler_in = fields(&[
            ("roll", Value::Float(ROLL)),
            ("pitch", Value::Float(PITCH)),
            ("yaw", Value::Float(YAW)),
        ]);
        let q = apply(Function::Quat, euler_in).unwrap();
        let back = apply(Function::Euler(Order::Rpy), q).unwrap();
        assert_angles(
            floats(&back, &["roll", "pitch", "yaw"]).try_into().unwrap(),
            [ROLL, PITCH, YAW],
        );
    }

    #[test]
    fn quat_should_give_nothing_without_roll_pitch_and_yaw() {
        let partial = fields(&[("roll", Value::Float(1.0))]);
        assert_eq!(apply(Function::Quat, partial), None);
    }

    #[test]
    fn quat_xyzw_and_wxyz_should_name_the_same_components() {
        let xyzw = Value::Array([1.0, 2.0, 3.0, 4.0].map(Value::Float).to_vec());
        let wxyz = Value::Array([4.0, 1.0, 2.0, 3.0].map(Value::Float).to_vec());
        let a = apply(Function::QuatXyzw, xyzw).unwrap();
        let b = apply(Function::QuatWxyz, wxyz).unwrap();
        assert_eq!(a, b);
        assert_eq!(floats(&a, &["x", "y", "z", "w"]), [1.0, 2.0, 3.0, 4.0]);
    }

    #[test]
    fn quat_arrays_should_take_exactly_four_finite_numbers() {
        let three = Value::Array(vec![Value::Float(1.0); 3]);
        assert_eq!(apply(Function::QuatXyzw, three), None);
        let infinite = Value::Array(vec![
            Value::Float(1.0),
            Value::Float(1.0),
            Value::Float(1.0),
            Value::Float(f64::INFINITY),
        ]);
        assert_eq!(apply(Function::QuatXyzw, infinite), None);
        assert!(apply(Function::QuatWxyz, Value::Bytes(vec![1, 0, 0, 0])).is_some());
    }

    #[test]
    fn series_functions_should_give_nothing_for_one_value() {
        assert_eq!(
            apply(Function::Series(SeriesKind::Delta), Value::Float(1.0)),
            None
        );
    }

    #[test]
    fn describe_should_say_what_every_function_does() {
        for name in NAMES {
            assert!(!describe(name).is_empty(), "{name}");
        }
        assert_eq!(describe("nope"), "");
    }

    #[test]
    fn named_should_know_every_name_listed() {
        for name in NAMES {
            assert!(named(name).is_some(), "{name}");
        }
        assert!(named("nope").is_none());
    }
}
