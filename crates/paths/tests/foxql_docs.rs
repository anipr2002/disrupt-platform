//! Every example in Foxglove's FoxQL documentation
//! (<https://docs.foxglove.dev/docs/visualization/foxql>, and the Plot panel's page for
//! its series functions), on its own sample messages written as ROS definitions. Each
//! answer is taken every way a path can be: evaluated on the message, and read by a
//! compiled reader from the message written in ROS 1 and in CDR (XCDR1 and XCDR2, both
//! byte orders), all of which must agree.
//!
//! Foxglove writes an answer as a value, an array, or "no value". Here a path gives a
//! list: `=> 4` is `[4]`, `=> [15, 20, 25]` (a slice) is `[15, 20, 25]`, and "no value"
//! is `[]`. The documentation unwraps a lone match in places (`=> "Ashley"` after a slice
//! and filters); here it is `["Ashley"]`, as Foxglove's evaluator returns it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};

use disrupt_decode::Value;
use disrupt_paths::{Path, SeriesKind, Variables};
use serde_json::{Value as Json, json};
use support::{Format, Schema, answer, everywhere};

fn numbers(answer: &[Json]) -> Vec<f64> {
    answer.iter().map(|j| j.as_f64().unwrap()).collect()
}

fn assert_close(got: &[Json], want: &[f64]) {
    let got = numbers(got);
    assert_eq!(got.len(), want.len(), "{got:?} != {want:?}");
    for (g, w) in got.iter().zip(want) {
        assert!((g - w).abs() < 1e-9, "{got:?} != {want:?}");
    }
}

fn variables(pairs: &[(&str, Value)]) -> Variables {
    pairs
        .iter()
        .map(|(n, v)| (n.to_string(), v.clone()))
        .collect()
}

// Topics and fields, and indexing into an array.

const MODELS: Schema = Schema {
    name: "docs/Models",
    text: "int32 total\nObject[] objects\n===\nMSG: docs/Object\nint32 width\nint32 height\n",
};

fn models() -> Value {
    MODELS.value(&json!({
        "total": 4,
        "objects": [
            { "width": 10, "height": 20 },
            { "width": 15, "height": 30 },
            { "width": 20, "height": 40 },
            { "width": 25, "height": 50 }
        ]
    }))
}

#[test]
fn a_topic_alone_should_give_the_whole_message() {
    assert_eq!(
        answer(&MODELS, "/my_models", &models()),
        [json!({
            "total": 4,
            "objects": [
                { "width": 10, "height": 20 },
                { "width": 15, "height": 30 },
                { "width": 20, "height": 40 },
                { "width": 25, "height": 50 }
            ]
        })]
    );
}

#[test]
fn a_dot_should_give_a_nested_field() {
    assert_eq!(answer(&MODELS, "/my_models.total", &models()), [json!(4)]);
}

#[test]
fn an_index_should_give_one_element() {
    assert_eq!(
        answer(&MODELS, "/my_models.objects[1].width", &models()),
        [json!(15)]
    );
}

#[test]
fn a_negative_index_should_count_from_the_end() {
    assert_eq!(
        answer(&MODELS, "/my_models.objects[-1].width", &models()),
        [json!(25)]
    );
}

// Slices.

const OPTIONS: Schema = Schema {
    name: "docs/Options",
    text: "Color[] colors\nint32[] numbers\n===\nMSG: docs/Color\nuint8 r\nuint8 g\nuint8 b\n",
};

fn options() -> Value {
    OPTIONS.value(&json!({
        "colors": [
            { "r": 10, "g": 20, "b": 100 },
            { "r": 15, "g": 30, "b": 50 },
            { "r": 20, "g": 40, "b": 20 },
            { "r": 25, "g": 50, "b": 70 },
            { "r": 30, "g": 60, "b": 90 }
        ],
        "numbers": [3, 5, 7, 9, 10]
    }))
}

#[test]
fn a_slice_should_give_both_ends_and_what_is_between() {
    assert_eq!(
        answer(&OPTIONS, "/my_options.colors[1:2]", &options()),
        [
            json!({ "r": 15, "g": 30, "b": 50 }),
            json!({ "r": 20, "g": 40, "b": 20 })
        ]
    );
}

#[test]
fn a_slice_with_negative_ends_should_count_from_the_end() {
    assert_eq!(
        answer(&OPTIONS, "/my_options.numbers[-2:-1]", &options()),
        [json!(9), json!(10)]
    );
}

#[test]
fn a_field_after_a_slice_should_be_taken_from_each_element() {
    assert_eq!(
        answer(&OPTIONS, "/my_options.colors[1:3].r", &options()),
        [json!(15), json!(20), json!(25)]
    );
}

#[test]
fn an_open_slice_should_take_every_element() {
    assert_eq!(
        answer(&OPTIONS, "/my_options.colors[:].g", &options()),
        [20, 30, 40, 50, 60].map(|n| json!(n))
    );
}

fn slice_variables() -> Variables {
    variables(&[
        ("my_start_idx", Value::Int(3)),
        ("my_end_idx", Value::Int(4)),
    ])
}

#[test]
fn a_slice_should_take_its_ends_from_variables() {
    let vars = slice_variables();
    assert_eq!(
        everywhere(
            &OPTIONS,
            "/my_options.colors[$my_start_idx:$my_end_idx]",
            &options(),
            &vars
        ),
        [
            json!({ "r": 25, "g": 50, "b": 70 }),
            json!({ "r": 30, "g": 60, "b": 90 })
        ]
    );
    assert_eq!(
        everywhere(
            &OPTIONS,
            "/my_options.colors[$my_start_idx:$my_end_idx].b",
            &options(),
            &vars
        ),
        [json!(70), json!(90)]
    );
    assert_eq!(
        everywhere(
            &OPTIONS,
            "/my_options.numbers[$my_start_idx:$my_end_idx]",
            &options(),
            &vars
        ),
        [json!(9), json!(10)]
    );
}

// Filters.

const BOOKS: Schema = Schema {
    name: "docs/Books",
    text: "\
Stats stats
Reader[] readers
===
MSG: docs/Stats
uint32 pages
string author
===
MSG: docs/Reader
int64 id
string name
bool isCurrentlyReading
",
};

fn books() -> [Value; 2] {
    [
        BOOKS.value(&json!({
            "stats": { "pages": 100, "author": "Beatrice Potter" },
            "readers": [
                { "id": 1, "name": "Ashley", "isCurrentlyReading": true },
                { "id": 2, "name": "Baron", "isCurrentlyReading": false },
                { "id": 3, "name": "Charlie", "isCurrentlyReading": true }
            ]
        })),
        BOOKS.value(&json!({
            "stats": { "pages": 210, "author": "Tommy \"Two Gun\" Simon" },
            "readers": [
                { "id": 4, "name": "Dana", "isCurrentlyReading": true },
                { "id": 5, "name": "Ethan", "isCurrentlyReading": false },
                { "id": 6, "name": "Frank", "isCurrentlyReading": false }
            ]
        })),
    ]
}

/// The answer for each of the two messages.
fn both(path: &str, vars: &Variables) -> [Vec<Json>; 2] {
    books().map(|book| everywhere(&BOOKS, path, &book, vars))
}

/// "No value".
const NOTHING: Vec<Json> = Vec::new();

fn both_plain(path: &str) -> [Vec<Json>; 2] {
    both(path, &Variables::new())
}

#[test]
fn a_filter_should_skip_messages_that_do_not_match() {
    let [first, second] = both_plain("/my_books{stats.pages>200}");
    assert!(first.is_empty());
    // The documentation shows only `stats` of the message; the whole message is given.
    assert_eq!(second, [books()[1].to_json()]);
}

#[test]
fn a_filter_then_a_field_should_give_that_field_of_matching_messages() {
    // The documentation writes `/my_books{stats.pages==100}.author => "Beatrice Potter"`,
    // but its sample message keeps `author` inside `stats`, so that path names no field.
    // What it gives is "no value", and checking says where the field is.
    let path = Path::parse("/my_books{stats.pages==100}.author").unwrap();
    assert!(path.evaluate(&books()[0], &Variables::new()).is_empty());
    let error = path.check(&BOOKS.definitions(Format::Ros1)).unwrap_err();
    assert!(
        error
            .message
            .ends_with("did you mean `/my_books{stats.pages==100}.stats.author`?"),
        "{error}"
    );
    assert_eq!(
        both_plain("/my_books{stats.pages==100}.stats.author"),
        [vec![json!("Beatrice Potter")], vec![]]
    );
}

#[test]
fn a_filter_that_matches_nothing_should_give_no_value() {
    assert_eq!(
        both_plain("/my_books{stats.pages==500}"),
        [NOTHING, NOTHING]
    );
}

#[test]
fn a_filter_after_a_slice_should_keep_the_matching_elements() {
    assert_eq!(
        both_plain("/my_books.readers[:]{isCurrentlyReading==true}.name"),
        [vec![json!("Ashley"), json!("Charlie")], vec![json!("Dana")]]
    );
}

#[test]
fn a_filter_should_compare_with_a_variable() {
    let vars = variables(&[("my_id", Value::Int(1))]);
    assert_eq!(
        both("/my_books.readers[:]{id==$my_id}", &vars),
        [
            vec![json!({ "id": 1, "name": "Ashley", "isCurrentlyReading": true })],
            vec![]
        ]
    );
}

#[test]
fn several_filters_should_all_have_to_match() {
    assert_eq!(
        both_plain("/my_books.readers[:]{id==1}{isCurrentlyReading==true}.name"),
        [vec![json!("Ashley")], vec![]]
    );
    assert_eq!(
        both_plain("/my_books.readers[:]{id==1}{isCurrentlyReading==false}.name"),
        [NOTHING, NOTHING]
    );
    assert_eq!(
        both_plain("/my_books.readers[:]{id==5}{isCurrentlyReading==false}.name"),
        [vec![], vec![json!("Ethan")]]
    );
}

#[test]
fn single_quotes_should_hold_text_with_double_quotes() {
    assert_eq!(
        both_plain("/my_books{stats.author=='Tommy \"Two Gun\" Simon'}.readers[:].name"),
        [vec![], vec![json!("Dana"), json!("Ethan"), json!("Frank")]]
    );
}

// Enum names in filters.

const TOPIC: Schema = Schema {
    name: "docs/Topic",
    text: "\
uint8 IDLE=0
uint8 OK=1
uint8 MOVING=2
uint8 status
string name
Item[] readers
===
MSG: docs/Item
string name
bool isActive
",
};

fn topics() -> [Value; 2] {
    [
        TOPIC.value(&json!({
            "status": 2,
            "name": "OK",
            "readers": [{ "name": "a", "isActive": true }, { "name": "b", "isActive": false }]
        })),
        TOPIC.value(&json!({ "status": 1, "name": "x" })),
    ]
}

fn on_topics(path: &str) -> [Vec<Json>; 2] {
    topics().map(|t| answer(&TOPIC, path, &t))
}

#[test]
fn an_enum_name_should_filter_as_its_number_does() {
    let by_name = on_topics("/my_topic{status==MOVING}");
    assert_eq!(by_name, [vec![topics()[0].to_json()], vec![]]);
    assert_eq!(by_name, on_topics("/my_topic{status==2}"));
    assert_eq!(
        on_topics("/my_topic{status==OK}"),
        [vec![], vec![topics()[1].to_json()]]
    );
}

#[test]
fn quoted_text_should_compare_as_text_not_as_an_enum_name() {
    assert_eq!(
        on_topics("/my_topic{name==\"OK\"}"),
        [vec![topics()[0].to_json()], vec![]]
    );
    let error = Path::parse("/my_topic{status==\"MOVING\"}")
        .unwrap()
        .check(&TOPIC.definitions(Format::Ros1))
        .unwrap_err();
    assert!(
        error.message.contains("cannot be compared with text"),
        "{error}"
    );
}

#[test]
fn true_and_false_should_be_booleans() {
    assert_eq!(
        on_topics("/my_topic.readers[:]{isActive==true}.name"),
        [vec![json!("a")], vec![]]
    );
}

#[test]
fn an_enum_name_that_matches_no_constant_should_match_nothing() {
    let path = Path::parse("/my_topic{status==STOPPED}").unwrap();
    assert!(path.evaluate(&topics()[0], &Variables::new()).is_empty());
    let error = path
        .check(&TOPIC.definitions(Format::Cdr {
            cap: 8,
            little: true,
        }))
        .unwrap_err();
    assert!(
        error.message.contains("has no constant `STOPPED`"),
        "{error}"
    );
}

#[test]
fn an_enum_name_should_be_case_sensitive() {
    let error = Path::parse("/my_topic{status==moving}")
        .unwrap()
        .check(&TOPIC.definitions(Format::Ros1))
        .unwrap_err();
    assert!(error.message.contains("did you mean `MOVING`?"), "{error}");
}

#[test]
fn a_variable_should_not_be_allowed_outside_slices_filters_and_operands() {
    assert!(Path::parse("/my_topic.$field").is_err());
}

// Functions.

// These examples' headers use a stamp type of their own rather than
// `builtin_interfaces/Time`, which a ROS 2 reading renames to `{sec, nsec}`, as Foxglove
// does, and a ROS 1 reading does not: each example is written and read in both, and is
// about the fields after the header, not the stamp.
const IMU: Schema = Schema {
    name: "sensor_msgs/msg/Imu",
    text: "\
std_msgs/Header header
geometry_msgs/Quaternion orientation
float64[9] orientation_covariance
geometry_msgs/Vector3 angular_velocity
float64[9] angular_velocity_covariance
geometry_msgs/Vector3 linear_acceleration
float64[9] linear_acceleration_covariance
float64[4] orientation_array
float32[] orientation_scalar_first
uint8 sensor_id
================================================================================
MSG: std_msgs/Header
docs/Stamp stamp
string frame_id
================================================================================
MSG: docs/Stamp
int32 sec
uint32 nanosec
================================================================================
MSG: geometry_msgs/Quaternion
float64 x
float64 y
float64 z
float64 w
================================================================================
MSG: geometry_msgs/Vector3
float64 x
float64 y
float64 z
",
};

fn imu(sensor_id: u8) -> Value {
    let half = FRAC_PI_4.sin();
    IMU.value(&json!({
        "header": { "stamp": { "sec": 7, "nanosec": 5 }, "frame_id": "imu_link" },
        "orientation": { "x": 0.0, "y": 0.0, "z": 0.0, "w": 1.0 },
        "linear_acceleration": { "x": -3.0, "y": 4.0, "z": 12.0 },
        // A quarter turn about z, as [x, y, z, w].
        "orientation_array": [0.0, 0.0, half, half],
        // A half turn about z, as [w, x, y, z].
        "orientation_scalar_first": [0.0, 0.0, 0.0, 1.0],
        "sensor_id": sensor_id
    }))
}

#[test]
fn a_scalar_function_should_apply_to_the_value() {
    assert_eq!(
        answer(&IMU, "/imu.linear_acceleration.x.@abs", &imu(3)),
        [json!(3.0)]
    );
}

#[test]
fn an_operand_function_should_take_its_number() {
    const WHEEL: Schema = Schema {
        name: "docs/Wheel",
        text: "float64 speed\n",
    };
    let wheel = WHEEL.value(&json!({ "speed": 10.0 }));
    assert_close(&answer(&WHEEL, "/wheel.speed.@mul(3.6)", &wheel), &[36.0]);
    // From the Plot panel's page: nanoseconds to seconds.
    assert_close(&answer(&WHEEL, "/wheel.speed.@mul(1e-9)", &wheel), &[1e-8]);
    let vars = variables(&[("k", Value::Float(0.5))]);
    assert_close(
        &everywhere(&WHEEL, "/wheel.speed.@add($k)", &wheel, &vars),
        &[10.5],
    );
}

const JOINT_STATES: Schema = Schema {
    name: "sensor_msgs/msg/JointState",
    text: "\
std_msgs/Header header
string[] name
float64[] position
float64[] velocity
float64[] effort
================================================================================
MSG: std_msgs/Header
docs/Stamp stamp
string frame_id
================================================================================
MSG: docs/Stamp
int32 sec
uint32 nanosec
",
};

#[test]
fn length_should_count_an_arrays_elements() {
    let joints = JOINT_STATES.value(&json!({
        "name": ["shoulder", "elbow", "wrist"],
        "position": [0.1, 0.2, 0.3],
        "velocity": [3.0, 4.0]
    }));
    assert_eq!(
        answer(&JOINT_STATES, "/joint_states.position.@length", &joints),
        [json!(3)]
    );
    assert_eq!(
        answer(&JOINT_STATES, "/joint_states.effort.@length", &joints),
        [json!(0)]
    );
}

#[test]
fn length_should_count_an_array_of_messages() {
    const MARKERS: Schema = Schema {
        name: "visualization_msgs/msg/MarkerArray",
        text: "\
Marker[] markers
===
MSG: visualization_msgs/Marker
string ns
int32 id
",
    };
    let markers =
        MARKERS.value(&json!({ "markers": [{ "ns": "arm", "id": 1 }, { "ns": "base", "id": 2 }] }));
    assert_eq!(
        answer(&MARKERS, "/markers.markers.@length", &markers),
        [json!(2)]
    );
}

#[test]
fn a_field_named_length_should_not_mean_an_arrays_length() {
    let error = Path::parse("/joint_states.position.length")
        .unwrap()
        .check(&JOINT_STATES.definitions(Format::Ros1))
        .unwrap_err();
    assert!(error.message.contains("is an array"), "{error}");
}

#[test]
fn norm_should_give_the_magnitude_of_a_vector_or_an_array() {
    assert_eq!(
        answer(&IMU, "/imu.linear_acceleration.@norm", &imu(3)),
        [json!(13.0)]
    );
    const GPS: Schema = Schema {
        name: "docs/Gps",
        text: "geometry_msgs/Vector3 velocity\n===\nMSG: geometry_msgs/Vector3\nfloat64 x\nfloat64 y\nfloat64 z\n",
    };
    let gps = GPS.value(&json!({ "velocity": { "x": 2.0, "y": 3.0, "z": 6.0 } }));
    assert_eq!(answer(&GPS, "/gps.velocity.@norm", &gps), [json!(7.0)]);
    let joints = JOINT_STATES.value(&json!({ "velocity": [3.0, 4.0] }));
    assert_eq!(
        answer(&JOINT_STATES, "/joint_states.velocity.@norm", &joints),
        [json!(5.0)]
    );
}

const ODOM: Schema = Schema {
    name: "docs/Odom",
    text: "geometry_msgs/Quaternion orientation\n===\nMSG: geometry_msgs/Quaternion\nfloat64 x\nfloat64 y\nfloat64 z\nfloat64 w\n",
};

const ODOMETRY: Schema = Schema {
    name: "docs/Odometry",
    text: "Euler euler\n===\nMSG: docs/Euler\nfloat64 roll\nfloat64 pitch\nfloat64 yaw\n",
};

fn quarter_turn() -> Value {
    let half = FRAC_PI_4.sin();
    ODOM.value(&json!({ "orientation": { "x": 0.0, "y": 0.0, "z": half, "w": half } }))
}

fn angles(answer: &[Json], names: [&str; 3]) -> Vec<f64> {
    assert_eq!(answer.len(), 1, "{answer:?}");
    names
        .iter()
        .map(|n| answer[0][n].as_f64().unwrap())
        .collect()
}

#[test]
fn euler_functions_should_turn_a_quaternion_into_angles() {
    let names = ["roll", "pitch", "yaw"];
    for path in [
        "/odom.orientation.@rpy",
        "/odom.orientation.@ypr",
        "/odom.orientation.@yrp",
    ] {
        let got = angles(&answer(&ODOM, path, &quarter_turn()), names);
        assert!(
            got.iter()
                .zip([0.0, 0.0, FRAC_PI_2])
                .all(|(g, w)| (g - w).abs() < 1e-9),
            "{path}: {got:?}"
        );
    }
}

#[test]
fn a_field_after_an_euler_function_should_give_one_angle() {
    for path in [
        "/odom.orientation.@rpy.yaw",
        "/odom.orientation.@ypr.yaw",
        "/odom.orientation.@yrp.yaw",
    ] {
        assert_close(&answer(&ODOM, path, &quarter_turn()), &[FRAC_PI_2]);
    }
}

#[test]
fn functions_should_chain_left_to_right() {
    assert_close(
        &answer(
            &ODOM,
            "/odom.orientation.@rpy.yaw.@degrees",
            &quarter_turn(),
        ),
        &[90.0],
    );
    assert_close(
        &answer(&ODOM, "/odom.orientation.@rpy.roll.@abs", &quarter_turn()),
        &[0.0],
    );
}

#[test]
fn quat_should_turn_angles_into_a_quaternion() {
    let euler =
        ODOMETRY.value(&json!({ "euler": { "roll": 0.0, "pitch": 0.0, "yaw": FRAC_PI_2 } }));
    let q = answer(&ODOMETRY, "/odometry.euler.@quat", &euler);
    let got: Vec<f64> = ["x", "y", "z", "w"]
        .iter()
        .map(|n| q[0][n].as_f64().unwrap())
        .collect();
    let half = FRAC_PI_4.sin();
    assert!(
        got.iter()
            .zip([0.0, 0.0, half, half])
            .all(|(g, w)| (g - w).abs() < 1e-12),
        "{got:?}"
    );
    assert_close(
        &answer(&ODOMETRY, "/odometry.euler.@quat.w", &euler),
        &[half],
    );
}

#[test]
fn quat_and_rpy_should_undo_each_other_through_messages() {
    let (roll, pitch, yaw) = (0.3, -0.7, 2.1);
    let euler = ODOMETRY.value(&json!({ "euler": { "roll": roll, "pitch": pitch, "yaw": yaw } }));
    let q = answer(&ODOMETRY, "/odometry.euler.@quat", &euler).remove(0);
    let odom = ODOM.value(&json!({ "orientation": q }));
    let got = angles(
        &answer(&ODOM, "/odom.orientation.@rpy", &odom),
        ["roll", "pitch", "yaw"],
    );
    assert!(
        got.iter()
            .zip([roll, pitch, yaw])
            .all(|(g, w)| (g - w).abs() < 1e-9),
        "{got:?}"
    );
}

#[test]
fn quaternion_arrays_should_be_read_in_their_order() {
    let q = answer(&IMU, "/imu.orientation_array.@quat_xyzw", &imu(3));
    let half = FRAC_PI_4.sin();
    assert_eq!(q, [json!({ "x": 0.0, "y": 0.0, "z": half, "w": half })]);
    assert_eq!(
        answer(&IMU, "/imu.orientation_array.@quat_xyzw.w", &imu(3)),
        [json!(half)]
    );
    assert_close(
        &answer(&IMU, "/imu.orientation_array.@quat_xyzw.@ypr.yaw", &imu(3)),
        &[FRAC_PI_2],
    );
    assert_close(
        &answer(
            &IMU,
            "/imu.orientation_scalar_first.@quat_wxyz.@ypr.yaw.@degrees",
            &imu(3),
        ),
        &[180.0],
    );
}

// Series functions, from the Plot panel's page.

const FOO: Schema = Schema {
    name: "docs/Foo",
    text: "float64 value\n",
};

const SECOND: i64 = 1_000_000_000;

/// Reads each message up to the series function, compiled, and runs the series.
fn plot(schema: &Schema, path: &str, samples: &[(i64, Value)]) -> Vec<(i64, f64)> {
    let path = Path::parse(path).unwrap();
    let vars = Variables::new();
    let format = Format::Cdr {
        cap: 8,
        little: true,
    };
    let definitions = schema.definitions(format);
    let reader = path.check(&definitions).unwrap().compile(format.encoding());
    let mut series = path.series(&vars).unwrap();
    let mut points = Vec::new();
    for (t, message) in samples {
        let bytes = support::encode(&definitions, message, format);
        if let Some(value) = reader.read_first(&bytes, &vars).unwrap() {
            let y = value.as_f64().unwrap_or(f64::NAN);
            if let Some(point) = series.push(*t, y) {
                points.push((*t, point));
            }
        }
    }
    points
}

fn foo(value: f64) -> Value {
    FOO.value(&json!({ "value": value }))
}

#[test]
fn derivative_then_abs_should_give_the_rate_of_change_unsigned() {
    let samples = [(0, foo(4.0)), (SECOND / 2, foo(1.0))];
    assert_eq!(
        plot(&FOO, "/foo.value.@derivative.@abs", &samples),
        [(SECOND / 2, 6.0)]
    );
}

#[test]
fn delta_then_negative_should_give_the_change_negated() {
    let samples = [(0, foo(1.0)), (SECOND, foo(4.0))];
    assert_eq!(
        plot(&FOO, "/foo.value.@delta.@negative", &samples),
        [(SECOND, -3.0)]
    );
}

#[test]
fn integral_should_give_the_running_trapezoid_area() {
    let samples = [(0, foo(0.0)), (SECOND, foo(2.0)), (2 * SECOND, foo(2.0))];
    assert_eq!(
        plot(&FOO, "/foo.value.@integral", &samples),
        [(SECOND, 1.0), (2 * SECOND, 3.0)]
    );
}

#[test]
fn timedelta_should_use_only_the_messages_a_filter_keeps() {
    let samples = [(0, imu(3)), (SECOND / 2, imu(1)), (SECOND, imu(3))];
    assert_eq!(
        plot(&IMU, "/imu{sensor_id==3}.@timedelta", &samples),
        [(SECOND, 1.0)]
    );
}

#[test]
fn a_chain_should_hold_at_most_one_series_function_and_only_scalars_after_it() {
    let path = Path::parse("/foo.value.@derivative.@abs").unwrap();
    assert_eq!(path.series_kind(), Some(SeriesKind::Derivative));
    assert!(Path::parse("/foo.value.@delta.@negative").is_ok());
    assert!(Path::parse("/foo.value.@derivative.@derivative").is_err());
    assert!(Path::parse("/foo.value.@derivative.@norm").is_err());
}

#[test]
fn a_series_function_should_not_be_applied_to_one_message() {
    assert_eq!(answer(&FOO, "/foo.value.@delta", &foo(PI)), [json!(PI)]);
}
