//! 2D Plot: what Foxglove's 2D Plot panel draws, from the latest message at one message
//! path. The message has Foxglove's shape for it: `lines`, `points` and `polygons`, each a
//! list of series with a `label`, an `order`, Chart.js's colours and widths and `data`
//! of `{x, y}` points; and a `title`, `xAxisLabel`, `yAxisLabel` and `gridColor`. Any
//! of them may be left out. Each wanted topic's latest message is kept as it arrived
//! ([`Values`]) and read only when the panel asks.
//!
//! Asked `{"path":"/plot.data","after":"41"}`, it answers
//! `{"seq","found","problem","log_time_ns","plot"}`. `plot` is
//! `{"title","xAxisLabel","yAxisLabel","gridColor","series":[…],"points","cut"}`, each
//! series `{"kind":"line"|"points"|"polygon","label","order",…its styles…,"xy":[x0,y0,x1,y1,…]}`
//! in the order they are drawn: lines, then points, then polygons, each kind in the
//! order given, then by `order` with the lowest last, on top, as Chart.js draws them.
//! A point with a coordinate that is not a finite number is left out. Past
//! [`MOST_POINTS`] points in all, the rest are left out, `cut` is true and `points` says
//! how many there were. A path that selects a list reads its first item, as Foxglove's
//! panel does. Given `after`, the `seq` the panel shows, it waits up to a second for a
//! newer message and otherwise answers `{"seq","unchanged":true}`.

use std::sync::Arc;

use disrupt_decode::Value;
use disrupt_paths::Variables;
use serde::Deserialize;
use serde_json::{Map, Value as Json, json};

use super::values::{Selected, Values, topic_of};
use super::{Answer, Asked, Context, Message, Processor, Restart};

/// The most points sent in one answer, across every series.
pub const MOST_POINTS: usize = 200_000;

/// The kinds of series, in the order they are drawn and Foxglove's names for them.
const KINDS: [(&str, &str); 3] = [
    ("lines", "line"),
    ("points", "points"),
    ("polygons", "polygon"),
];

/// A series' styles, by Foxglove's names, sent on as they are when they have the type.
const TEXT_STYLES: [&str; 5] = [
    "backgroundColor",
    "borderColor",
    "pointBackgroundColor",
    "pointBorderColor",
    "pointStyle",
];
const NUMBER_STYLES: [&str; 4] = [
    "borderWidth",
    "pointBorderWidth",
    "pointRadius",
    "lineTension",
];

/// The processor for 2D Plot.
pub(crate) struct TwoDPlot {
    latest: Values,
}

pub(crate) fn make(context: &Context) -> Arc<dyn Processor> {
    Arc::new(TwoDPlot {
        latest: Values::new(context),
    })
}

#[derive(Deserialize)]
struct Question {
    path: String,
    #[serde(default)]
    after: Option<String>,
}

fn number(value: &Value) -> Option<f64> {
    value.as_f64().filter(|n| n.is_finite())
}

fn text(value: Option<&Value>) -> Json {
    match value {
        Some(Value::String(text)) => Json::String(text.clone()),
        _ => Json::Null,
    }
}

fn items(value: Option<&Value>) -> &[Value] {
    match value {
        Some(Value::Array(items)) => items,
        _ => &[],
    }
}

/// One series of `kind`, its points added to `xy` until `room` runs out; counts every
/// point it had in `total`.
fn series(kind: &str, line: &Value, room: &mut usize, total: &mut usize) -> Json {
    let mut out = Map::new();
    out.insert("kind".into(), Json::from(kind));
    out.insert("label".into(), text(line.get("label")));
    out.insert(
        "order".into(),
        line.get("order")
            .and_then(number)
            .map_or(Json::Null, Json::from),
    );
    for style in TEXT_STYLES {
        out.insert(style.into(), text(line.get(style)));
    }
    for style in NUMBER_STYLES {
        let value = line.get(style).and_then(number);
        out.insert(style.into(), value.map_or(Json::Null, Json::from));
    }
    let dash: Vec<f64> = items(line.get("borderDash"))
        .iter()
        .filter_map(number)
        .collect();
    out.insert("borderDash".into(), Json::from(dash));
    let mut xy = Vec::new();
    for point in items(line.get("data")) {
        let (Some(x), Some(y)) = (
            point.get("x").and_then(number),
            point.get("y").and_then(number),
        ) else {
            continue;
        };
        *total += 1;
        if *room == 0 {
            continue;
        }
        *room -= 1;
        xy.push(x);
        xy.push(y);
    }
    out.insert("xy".into(), Json::from(xy));
    Json::Object(out)
}

/// What the panel draws from `message`, Foxglove's 2D Plot message.
pub(crate) fn plot_of(message: &Value) -> Json {
    let mut room = MOST_POINTS;
    let mut total = 0;
    let mut drawn: Vec<(usize, Option<f64>, Json)> = Vec::new();
    for (field, kind) in KINDS {
        for line in items(message.get(field)) {
            let order = line.get("order").and_then(number);
            let shown = series(kind, line, &mut room, &mut total);
            drawn.push((drawn.len(), order, shown));
        }
    }
    // Chart.js draws the highest `order` first, so the lowest is on top; a series
    // without one counts as 0. Equal orders keep the order given.
    drawn.sort_by(|a, b| {
        let (a_order, b_order) = (a.1.unwrap_or(0.0), b.1.unwrap_or(0.0));
        b_order.total_cmp(&a_order).then(a.0.cmp(&b.0))
    });
    json!({
        "title": text(message.get("title")),
        "xAxisLabel": text(message.get("xAxisLabel")),
        "yAxisLabel": text(message.get("yAxisLabel")),
        "gridColor": text(message.get("gridColor")),
        "series": drawn.into_iter().map(|(_, _, shown)| shown).collect::<Vec<_>>(),
        "points": total,
        "cut": total > MOST_POINTS,
    })
}

impl Processor for TwoDPlot {
    fn take(&self, messages: &[Message]) {
        self.latest.take(messages);
    }

    fn restart(&self, restart: &Restart) {
        self.latest.restart(restart);
    }

    fn ask(&self, asked: &Asked<'_>) -> Result<Answer, String> {
        let question: Question = serde_json::from_value(asked.body.clone())
            .map_err(|error| format!("malformed question: {error}"))?;
        let path = question.path.trim();
        let topics = [topic_of(path)];
        if let Some(after) = question.after.as_deref() {
            let after = after
                .parse::<u64>()
                .map_err(|_| "after must be a whole number in a string".to_string())?;
            if !self.latest.wait_for_newer(&topics, after) {
                return Ok(Answer::Json(
                    json!({ "seq": after.to_string(), "unchanged": true }),
                ));
            }
        }
        let seq = self.latest.newest(&topics).to_string();
        let answer = match self.latest.select(path, &Variables::new()) {
            Selected::Problem(problem) => {
                json!({ "seq": seq, "found": false, "problem": problem, "log_time_ns": null, "plot": null })
            }
            Selected::Nothing => {
                json!({ "seq": seq, "found": false, "problem": null, "log_time_ns": null, "plot": null })
            }
            Selected::Found {
                values, log_time, ..
            } => match values.first() {
                Some(message @ Value::Message(_)) => json!({
                    "seq": seq,
                    "found": true,
                    "problem": null,
                    "log_time_ns": log_time.to_string(),
                    "plot": plot_of(message),
                }),
                Some(_) => json!({
                    "seq": seq,
                    "found": true,
                    "problem": "The path must reach a message with lines, points or polygons",
                    "log_time_ns": log_time.to_string(),
                    "plot": null,
                }),
                None => {
                    json!({ "seq": seq, "found": false, "problem": null, "log_time_ns": log_time.to_string(), "plot": null })
                }
            },
        };
        Ok(Answer::Json(answer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::Feed;
    use crate::testing;

    fn plot_topic() -> Arc<crate::topic::Topic> {
        testing::json_topic("/plot", "PlotMessage")
    }

    fn processor() -> (Feed, Arc<dyn Processor>) {
        let feed = testing::feed();
        feed.open(Some("ws://robot:8765".into()), None, vec![plot_topic()]);
        let processor = make(&testing::context(&feed));
        (feed, processor)
    }

    fn send(processor: &dyn Processor, log_time: u64, message: Json) {
        processor.take(&[testing::message(
            &plot_topic(),
            log_time,
            message.to_string().into_bytes(),
        )]);
    }

    fn value(json: Json) -> Value {
        fn of(json: &Json) -> Value {
            match json {
                Json::Null => Value::Null,
                Json::Bool(b) => Value::Bool(*b),
                Json::Number(n) => Value::Float(n.as_f64().unwrap_or(f64::NAN)),
                Json::String(s) => Value::String(s.clone()),
                Json::Array(items) => Value::Array(items.iter().map(of).collect()),
                Json::Object(fields) => Value::Message(
                    fields
                        .iter()
                        .map(|(name, v)| (Arc::from(name.as_str()), of(v)))
                        .collect(),
                ),
            }
        }
        of(&json)
    }

    #[test]
    fn plot_should_send_each_series_with_its_points_flat_and_its_styles() {
        let plot = plot_of(&value(json!({
            "title": "Path",
            "xAxisLabel": "x (m)",
            "yAxisLabel": "y (m)",
            "gridColor": "#ccc",
            "lines": [{
                "label": "planned",
                "borderColor": "red",
                "borderWidth": 2,
                "borderDash": [4, 2],
                "data": [{"x": 0, "y": 1}, {"x": 2, "y": 3}],
            }],
        })));

        assert_eq!(plot["title"], "Path");
        assert_eq!(plot["xAxisLabel"], "x (m)");
        assert_eq!(plot["gridColor"], "#ccc");
        let line = &plot["series"][0];
        assert_eq!(line["kind"], "line");
        assert_eq!(line["label"], "planned");
        assert_eq!(line["borderColor"], "red");
        assert_eq!(line["borderWidth"], 2.0);
        assert_eq!(line["borderDash"], json!([4.0, 2.0]));
        assert_eq!(line["pointRadius"], Json::Null);
        assert_eq!(line["xy"], json!([0.0, 1.0, 2.0, 3.0]));
        assert_eq!(plot["points"], 2);
        assert_eq!(plot["cut"], false);
    }

    #[test]
    fn plot_should_draw_lines_then_points_then_polygons_the_lowest_order_last() {
        let plot = plot_of(&value(json!({
            "polygons": [{"label": "zone", "data": []}],
            "points": [{"label": "cones", "data": []}],
            "lines": [
                {"label": "top", "order": -1, "data": []},
                {"label": "path", "data": []},
                {"label": "under", "order": 5, "data": []},
            ],
        })));

        let labels: Vec<&str> = plot["series"]
            .as_array()
            .map(|all| all.iter().filter_map(|s| s["label"].as_str()).collect())
            .unwrap_or_default();
        assert_eq!(labels, ["under", "path", "cones", "zone", "top"]);
        assert_eq!(plot["series"][3]["kind"], "polygon");
        assert_eq!(plot["series"][2]["kind"], "points");
    }

    #[test]
    fn point_should_be_left_out_when_a_coordinate_is_not_a_finite_number() {
        let mut message = value(json!({"points": [{"label": "p", "data": [
            {"x": 1, "y": 1}, {"x": "a", "y": 2}, {"y": 3}, {"x": 4, "y": 4},
        ]}]}));
        // JSON cannot hold NaN, so one is put in by hand.
        if let Value::Message(fields) = &mut message
            && let Some((_, Value::Array(series))) = fields.first_mut()
            && let Some(Value::Message(series)) = series.first_mut()
            && let Some((_, Value::Array(data))) = series.iter_mut().find(|(n, _)| &**n == "data")
        {
            data.push(value(json!({"x": 5, "y": 5})));
            if let Some(Value::Message(point)) = data.last_mut() {
                point[0].1 = Value::Float(f64::NAN);
            }
        }

        let plot = plot_of(&message);

        assert_eq!(plot["series"][0]["xy"], json!([1.0, 1.0, 4.0, 4.0]));
        assert_eq!(plot["points"], 2);
    }

    #[test]
    fn plot_should_cut_points_past_the_most_and_say_how_many_there_were() {
        let data: Vec<Json> = (0..MOST_POINTS + 10)
            .map(|i| json!({"x": i, "y": i}))
            .collect();
        let plot = plot_of(&value(json!({"lines": [{"data": data}]})));

        assert_eq!(
            plot["series"][0]["xy"].as_array().map(Vec::len),
            Some(MOST_POINTS * 2)
        );
        assert_eq!(plot["points"], MOST_POINTS + 10);
        assert_eq!(plot["cut"], true);
    }

    #[test]
    fn plot_should_be_empty_for_a_message_with_none_of_its_fields() {
        let plot = plot_of(&value(json!({"other": 1})));

        assert_eq!(plot["series"], json!([]));
        assert_eq!(plot["title"], Json::Null);
    }

    #[test]
    fn ask_should_read_the_latest_message_at_the_path() {
        let (_feed, processor) = processor();
        send(
            &*processor,
            10,
            json!({"lines": [{"label": "old", "data": []}]}),
        );
        send(
            &*processor,
            20,
            json!({"lines": [{"label": "new", "data": [{"x": 1, "y": 2}]}]}),
        );

        let answer = testing::ask_json(&*processor, json!({"path": "/plot"}));

        assert_eq!(answer["found"], true);
        assert_eq!(answer["log_time_ns"], "20");
        assert_eq!(answer["plot"]["series"][0]["label"], "new");
        assert_eq!(answer["plot"]["series"][0]["xy"], json!([1.0, 2.0]));
    }

    #[test]
    fn ask_should_say_nothing_has_come_before_the_first_message() {
        let (_feed, processor) = processor();

        let answer = testing::ask_json(&*processor, json!({"path": "/plot"}));

        assert_eq!(answer["found"], false);
        assert_eq!(answer["problem"], Json::Null);
        assert_eq!(answer["plot"], Json::Null);
    }

    #[test]
    fn ask_should_give_a_problem_for_a_topic_the_source_does_not_offer() {
        let (_feed, processor) = processor();

        let answer = testing::ask_json(&*processor, json!({"path": "/elsewhere"}));

        assert_eq!(
            answer["problem"],
            "The source offers no topic `/elsewhere` now"
        );
    }

    #[test]
    fn ask_should_give_a_problem_when_the_path_reaches_no_message() {
        let feed = testing::feed();
        let battery = testing::ros1_topic("/battery", "pkg/Battery", "float64 percentage\n");
        feed.open(None, None, vec![Arc::clone(&battery)]);
        let processor = make(&testing::context(&feed));
        processor.take(&[testing::message(
            &battery,
            1,
            testing::Ros1::default().f64(80.0).done(),
        )]);

        let answer = testing::ask_json(&*processor, json!({"path": "/battery.percentage"}));

        assert_eq!(
            answer["problem"],
            "The path must reach a message with lines, points or polygons"
        );
    }

    #[test]
    fn ask_after_the_seq_shown_should_say_unchanged_when_nothing_newer_came() {
        let (_feed, processor) = processor();
        send(&*processor, 1, json!({"lines": []}));
        let first = testing::ask_json(&*processor, json!({"path": "/plot"}));
        let seq = first["seq"].as_str().unwrap_or_default().to_string();

        let again = testing::ask_json(&*processor, json!({"path": "/plot", "after": seq}));

        assert_eq!(again["unchanged"], true);
    }

    #[test]
    fn restart_should_forget_the_latest_message() {
        let (_feed, processor) = processor();
        send(&*processor, 1, json!({"lines": []}));

        processor.restart(&Restart {
            why: super::super::Why::Seek,
            at_ns: Some(0),
            epoch: 1,
        });

        let answer = testing::ask_json(&*processor, json!({"path": "/plot"}));
        assert_eq!(answer["found"], false);
    }
}
