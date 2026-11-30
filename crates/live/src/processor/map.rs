//! Map: GNSS fixes and GeoJSON on map tiles, for Foxglove's Map panel.
//!
//! **Kept from messages.** Each wanted topic of `sensor_msgs/NavSatFix` (ROS 1 and 2),
//! `foxglove.LocationFix` (or Foxglove's ROS message of it) or `foxglove.LocationFixes`
//! keeps its fixes in log-time order: where it was, its altitude, its position covariance
//! (east, east–north and north, in m²) with its type, and whether the receiver had a fix.
//! A fix with no latitude or longitude, or none of a receiver with no fix, is passed
//! over, as Foxglove does. Past [`MOST_FIXES`] a topic keeps its newest, ten times what
//! Foxglove's Map holds before it stops answering. A `foxglove.GeoJSON` topic keeps the
//! shapes of its latest message (`geojson.rs`). Every other type is passed over. From
//! files, a fix topic's whole range is read at once on a thread of its own, as
//! Foxglove's Map preloads it, and messages played back are not read again; a seek keeps
//! it. A live source keeps its fixes across a connection made again; another source
//! forgets them all.
//!
//! **Asked for what to draw**, with the region of the map the panel holds in world
//! pixels at a zoom level (`256 × 2^zoom` across the world, Web Mercator):
//!
//! ```json
//! {"topics":["/gps/fix","/field"],"zoom":17,"region":[x0,y0,x1,y1],
//!  "at":"1700000000000000000","after":"41","known":{"/gps/fix":"40:17:…"}}
//! ```
//!
//! it waits, given `after`, up to [`CHANGE_WAIT`] for anything newer and otherwise answers
//! `{"seq","unchanged":true}`. Each topic's history is thinned to what the region can
//! show (`docs/plan.md`, rule 1): each segment of the line is sent only if it reaches a
//! cell of a few pixels that no segment before it reached and could be seen in the
//! region at all, so a lap over the same road or a receiver standing still costs nothing
//! and what is sent is bounded by the pixels the line covers; where segments were let go
//! the line breaks. At most [`MOST_POINTS`] across the topics: past that the cells are
//! made coarser, so the line becomes a band, never a shortcut. A topic's geometry is sent only when its version, which
//! changes with its fixes and the region, differs from the one the panel says it holds
//! (`known`). The answer is laid out so, little endian:
//!
//! ```text
//!      0  4  magic        "DMP1"
//!      4  4  JSON length  n
//!      8  n  JSON         UTF-8, spaces to four
//!            points       f32 pairs, x y in pixels from the region's top-left corner:
//!                         for each topic sent, in order, its history, then each of its
//!                         shapes' rings; a NaN pair in a history breaks its line
//! ```
//!
//! The JSON says `seq`, `zoom`, `origin` (the region's top-left corner) and, for each
//! topic asked for, in order, `{topic, kind, schema, total, dropped, loading, problem,
//! version, sent, count, shapes, bounds, latest}`: `kind` is `fix`, `geojson`, or null
//! for a type the map does not draw; `count` the history's points sent; `shapes` each
//! shape's `{kind, rings, style, name}` with `rings` the points of each; `bounds` the
//! extent of everything kept in Web Mercator's unit square, `[x0,y0,x1,y1]`; `latest` the
//! last fix logged at or before `at` (the last of all when `at` is left out) as `{lat,
//! lon, alt, logTimeNs, noFix, covarianceType, ellipse}`, where `ellipse` is the position
//! covariance's one-sigma ellipse, `{major, minor}` in metres and `angle` in radians
//! anticlockwise from east, as Foxglove computes it from each covariance type.
//!
//! **Asked for a tile**, `{"tile":{"z":17,"x":…,"y":…,"layer":"map"}}` (`layer` as
//! Foxglove's: `map`, `satellite`, or `custom` with `url`), it answers with the image's
//! bytes, fetched and kept by `tiles.rs`. The window's security policy lets the page
//! reach only the data link.

mod geojson;
mod tiles;

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use disrupt_decode::Value;
use disrupt_files::Topics;
use serde::Deserialize;
use serde_json::{Value as Json, json};

use crate::problems::{Kind as ProblemKind, Level, Problem};
use crate::source::{Recorded, SourceView};
use crate::topic::Topic;

use super::{Answer, Asked, Context, Message, Processor, Restart, Why};
use geojson::Shape;
use tiles::{TileAsk, Tiles};

/// The longest a request for something newer waits.
pub const CHANGE_WAIT: Duration = Duration::from_secs(1);
/// The most fixes a topic keeps; past this, its newest.
pub const MOST_FIXES: usize = 1_000_000;
/// How far apart, in pixels, two points of a GeoJSON ring must be for both to be drawn.
pub const TOLERANCE_PX: f64 = 0.75;
/// The most points of history an answer carries across its topics.
pub const MOST_POINTS: usize = 200_000;
/// The first four bytes of an answer.
const MAGIC: &[u8; 4] = b"DMP1";
/// Fixes read from files between handing them over.
const LOAD_BATCH: usize = 8192;
/// The most topics asked about at once.
const MOST_TOPICS: usize = 64;
/// The deepest zoom level geometry is asked for at.
const DEEPEST: u8 = 30;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Web Mercator, as map tiles are drawn: the world as a unit square, x east from
/// longitude −180°, y south from latitude 85.0511°.
pub(crate) mod mercator {
    use std::f64::consts::PI;

    /// The latitude Web Mercator stops at, north and south.
    pub const MOST_LATITUDE: f64 = 85.051_128_779_806_59;
    /// Where `lat`, `lon` (degrees) is in the unit square.
    pub fn project(lat: f64, lon: f64) -> [f64; 2] {
        let lat = lat.clamp(-MOST_LATITUDE, MOST_LATITUDE).to_radians();
        let x = (lon + 180.0) / 360.0;
        let y = (1.0 - (lat.tan() + 1.0 / lat.cos()).ln() / PI) / 2.0;
        [x, y]
    }

    /// The latitude and longitude, in degrees, of a point of the unit square.
    pub fn unproject([x, y]: [f64; 2]) -> (f64, f64) {
        let lon = x * 360.0 - 180.0;
        let lat = (PI * (1.0 - 2.0 * y)).sinh().atan().to_degrees();
        (lat, lon)
    }
}

/// What a topic holds, as the map reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MapKind {
    /// One fix a message: `NavSatFix`, `LocationFix`.
    Fix,
    /// Several fixes a message: `foxglove.LocationFixes`.
    Fixes,
    /// Shapes: `foxglove.GeoJSON`.
    GeoJson,
}

/// What `schema` holds for the map, by its name as each encoding writes it.
fn kind_of(schema: &str) -> Option<MapKind> {
    let bare = schema.rsplit(['/', '.', ':']).next().unwrap_or(schema);
    match bare {
        "NavSatFix" | "LocationFix" => Some(MapKind::Fix),
        "LocationFixes" => Some(MapKind::Fixes),
        "GeoJSON" => Some(MapKind::GeoJson),
        _ => None,
    }
}

/// One fix, as kept: about fifty bytes, so a million fit in fifty megabytes.
#[derive(Debug, Clone, Copy)]
struct Fix {
    log_time: u64,
    /// Where it was, in Web Mercator's unit square.
    at: [f64; 2],
    alt: f32,
    /// East variance, east–north covariance, north variance, in m².
    covariance: [f32; 3],
    covariance_type: u8,
    no_fix: bool,
}

fn number(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64)
}

/// A covariance type as protobuf's enum names may write it.
fn covariance_type(value: Option<&Value>) -> u8 {
    match value {
        Some(Value::String(name)) => match name.as_str() {
            "APPROXIMATED" | "COVARIANCE_TYPE_APPROXIMATED" => 1,
            "DIAGONAL_KNOWN" | "COVARIANCE_TYPE_DIAGONAL_KNOWN" => 2,
            "KNOWN" | "COVARIANCE_TYPE_KNOWN" => 3,
            _ => 0,
        },
        other => number(other).map_or(0, |n| n.clamp(0.0, 3.0) as u8),
    }
}

/// The fix `value` holds, logged at `log_time`, if it says where it was.
fn fix_of(value: &Value, log_time: u64) -> Option<Fix> {
    let lat = number(value.get("latitude"))?;
    let lon = number(value.get("longitude"))?;
    if !lat.is_finite() || !lon.is_finite() || lat.abs() > 90.0 || lon.abs() > 180.0 {
        return None;
    }
    let no_fix = number(value.get("status").and_then(|status| status.get("status")))
        .is_some_and(|status| status < 0.0);
    if no_fix && lat == 0.0 && lon == 0.0 {
        return None;
    }
    let covariance = match value.get("position_covariance") {
        Some(Value::Array(items)) if items.len() >= 5 => {
            let at = |i: usize| number(items.get(i)).unwrap_or(f64::NAN) as f32;
            [at(0), at(1), at(4)]
        }
        _ => [f32::NAN; 3],
    };
    Some(Fix {
        log_time,
        at: mercator::project(lat, lon),
        alt: number(value.get("altitude")).unwrap_or(f64::NAN) as f32,
        covariance,
        covariance_type: covariance_type(value.get("position_covariance_type")),
        no_fix,
    })
}

/// The fixes a message of `kind` holds.
fn fixes_of(kind: MapKind, value: &Value, log_time: u64) -> Vec<Fix> {
    match kind {
        MapKind::Fix => fix_of(value, log_time).into_iter().collect(),
        MapKind::Fixes => match value.get("fixes") {
            Some(Value::Array(fixes)) => fixes
                .iter()
                .filter_map(|fix| fix_of(fix, log_time))
                .collect(),
            _ => Vec::new(),
        },
        MapKind::GeoJson => Vec::new(),
    }
}

/// A fix's one-sigma ellipse, as Foxglove draws it: `{major, minor}` in metres and the
/// major axis's angle in radians anticlockwise from east; none where the type says the
/// covariance is unknown or it is not a number.
fn ellipse(fix: &Fix) -> Option<Json> {
    let [east, cross, north] = fix.covariance.map(f64::from);
    let (major, minor, angle) = match fix.covariance_type {
        2 => (east.sqrt(), north.sqrt(), 0.0),
        1 | 3 => {
            let mean = (east + north) / 2.0;
            let spread = (((east - north) / 2.0).powi(2) + cross * cross).sqrt();
            let angle = 0.5 * (2.0 * cross).atan2(east - north);
            (
                (mean + spread).sqrt(),
                (mean - spread).max(0.0).sqrt(),
                angle,
            )
        }
        _ => return None,
    };
    (major.is_finite() && minor.is_finite() && angle.is_finite())
        .then(|| json!({ "major": major, "minor": minor, "angle": angle }))
}

/// What one topic holds.
#[derive(Debug)]
struct Track {
    kind: MapKind,
    fixes: VecDeque<Fix>,
    /// Fixes let go of past [`MOST_FIXES`].
    dropped: u64,
    shapes: Vec<Shape>,
    /// Extent of all it holds, in the unit square.
    bounds: Option<[f64; 4]>,
    /// The processor's `seq` when it last changed.
    seq: u64,
    problem: Option<String>,
    failures: u64,
    /// Read whole from files, so messages played back are passed over.
    whole: bool,
    loading: bool,
    /// The source's generation it was read whole from.
    generation: u64,
}

impl Track {
    fn new(kind: MapKind) -> Self {
        Self {
            kind,
            fixes: VecDeque::new(),
            dropped: 0,
            shapes: Vec::new(),
            bounds: None,
            seq: 0,
            problem: None,
            failures: 0,
            whole: false,
            loading: false,
            generation: 0,
        }
    }

    fn widen(&mut self, [x, y]: [f64; 2]) {
        self.bounds = Some(match self.bounds {
            None => [x, y, x, y],
            Some([x0, y0, x1, y1]) => [x0.min(x), y0.min(y), x1.max(x), y1.max(y)],
        });
    }

    /// Adds `fix` in log-time order, letting the oldest go past [`MOST_FIXES`].
    fn push(&mut self, fix: Fix) {
        self.widen(fix.at);
        match self.fixes.back() {
            Some(last) if last.log_time > fix.log_time => {
                let at = self
                    .fixes
                    .partition_point(|kept| kept.log_time <= fix.log_time);
                self.fixes.insert(at, fix);
            }
            _ => self.fixes.push_back(fix),
        }
        if self.fixes.len() > MOST_FIXES {
            self.fixes.pop_front();
            self.dropped += 1;
        }
    }

    fn set_shapes(&mut self, shapes: Vec<Shape>) {
        self.bounds = None;
        for shape in &shapes {
            for ring in &shape.rings {
                for point in ring {
                    self.widen(*point);
                }
            }
        }
        self.shapes = shapes;
    }

    /// The last fix logged at or before `at`, or the last of all.
    fn latest(&self, at: Option<u64>) -> Option<&Fix> {
        match at {
            None => self.fixes.back(),
            Some(at) => {
                let after = self.fixes.partition_point(|fix| fix.log_time <= at);
                after.checked_sub(1).and_then(|i| self.fixes.get(i))
            }
        }
    }

    fn clear(&mut self) {
        self.fixes.clear();
        self.shapes.clear();
        self.bounds = None;
        self.dropped = 0;
        self.problem = None;
        self.failures = 0;
    }
}

#[derive(Default)]
struct State {
    tracks: HashMap<Arc<str>, Track>,
    /// Counts every change; never starts over, so versions made from it stay unique.
    seq: u64,
    restarts: u64,
}

impl State {
    fn changed(&mut self, topic: &str) {
        self.seq += 1;
        let seq = self.seq;
        if let Some(track) = self.tracks.get_mut(topic) {
            track.seq = seq;
        }
    }
}

struct Shared {
    state: Mutex<State>,
    arrived: Condvar,
}

/// Map's processor.
pub(crate) struct Map {
    source: SourceView,
    shared: Arc<Shared>,
    tiles: Tiles,
}

pub(crate) fn make(context: &Context) -> Arc<dyn Processor> {
    Arc::new(Map {
        source: context.source.clone(),
        shared: Arc::new(Shared {
            state: Mutex::new(State::default()),
            arrived: Condvar::new(),
        }),
        tiles: Tiles::default(),
    })
}

#[derive(Deserialize)]
struct Question {
    #[serde(default)]
    tile: Option<TileAsk>,
    #[serde(default)]
    topics: Vec<String>,
    #[serde(default)]
    zoom: Option<u8>,
    #[serde(default)]
    region: Option<[f64; 4]>,
    #[serde(default)]
    at: Option<String>,
    #[serde(default)]
    after: Option<String>,
    #[serde(default)]
    known: HashMap<String, String>,
}

/// Where a point is against a region `w` × `h` from the origin: left, right, above,
/// below, as Cohen and Sutherland's clipping codes them; zero inside.
fn outcode([x, y]: [f64; 2], w: f64, h: f64) -> u8 {
    let mut code = 0;
    if x < 0.0 {
        code |= 1;
    } else if x > w {
        code |= 2;
    }
    if y < 0.0 {
        code |= 4;
    } else if y > h {
        code |= 8;
    }
    code
}

/// The cells of a region a line has been drawn through, so a stretch that only goes over
/// what was drawn before (another lap of the same road, a receiver standing still) is let
/// go: the points sent are bounded by the pixels the line covers, not by how often it
/// covered them.
struct Cover {
    cells: Vec<bool>,
    columns: usize,
    rows: usize,
    size: f64,
}

/// The most cells a cover holds; larger regions get larger cells.
const MOST_CELLS: f64 = 4_000_000.0;
/// A cover's cell, in pixels: the width of the line drawn and a pixel either side, so two
/// laps closer than that, which no one could tell apart, are drawn as one.
const CELL_PX: f64 = 3.0;
/// The most cells looked at along one segment.
const MOST_STEPS: f64 = 4096.0;

impl Cover {
    fn new(w: f64, h: f64, size: f64) -> Self {
        let size = size.max((w * h / MOST_CELLS).sqrt());
        let columns = (w / size).ceil().max(1.0) as usize + 1;
        let rows = (h / size).ceil().max(1.0) as usize + 1;
        Self {
            cells: vec![false; columns * rows],
            columns,
            rows,
            size,
        }
    }

    fn index(&self, [x, y]: [f64; 2]) -> Option<usize> {
        if !(x >= 0.0 && y >= 0.0) {
            return None;
        }
        let (column, row) = ((x / self.size) as usize, (y / self.size) as usize);
        (column < self.columns && row < self.rows).then(|| row * self.columns + column)
    }

    /// Marks the cells of the region the segment from `a` to `b` passes through; whether
    /// any of them had not been reached before.
    fn mark(&mut self, a: [f64; 2], b: [f64; 2]) -> bool {
        let length = (b[0] - a[0]).hypot(b[1] - a[1]);
        let steps = (length / (self.size * 0.5)).ceil().clamp(1.0, MOST_STEPS) as usize;
        let mut fresh = false;
        for i in 0..=steps {
            let t = i as f64 / steps as f64;
            let point = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
            if let Some(cell) = self.index(point)
                && !self.cells[cell]
            {
                self.cells[cell] = true;
                fresh = true;
            }
        }
        fresh
    }
}

/// Where a line breaks in the points sent: the next point starts a new line.
const BREAK: f32 = f32::NAN;

/// The points of a history worth drawing in a region `w` × `h` from the origin, in order,
/// appended to `out` as f32 pairs; how many, breaks included. While the line goes on, a
/// point in the same cell of `cover` as the last one sent is held back, and the next that
/// leaves it is sent if the line from the last one sent reaches a cell no segment before
/// it reached. Where it reaches none (a lap over what was drawn) or both ends lie outside
/// on the same side of the region (it cannot be seen), the line stops; it starts again,
/// after a break (a NaN pair), exactly at the point before the first segment worth drawing.
fn thin_history(
    points: impl Iterator<Item = [f64; 2]>,
    w: f64,
    h: f64,
    cover: &mut Cover,
    out: &mut Vec<f32>,
) -> usize {
    let start = out.len();
    let push = |out: &mut Vec<f32>, point: [f64; 2]| {
        out.push(point[0] as f32);
        out.push(point[1] as f32);
    };
    // The point before and its place against the region.
    let mut before: Option<([f64; 2], u8)> = None;
    // While the line goes on: the last point sent, and the last held back since.
    let mut line: Option<[f64; 2]> = None;
    let mut held: Option<[f64; 2]> = None;
    for point in points {
        let code = outcode(point, w, h);
        let Some((previous, previous_code)) = before else {
            if let Some(cell) = cover.index(point) {
                cover.cells[cell] = true;
            }
            push(out, point);
            before = Some((point, code));
            line = Some(point);
            continue;
        };
        before = Some((point, code));
        if previous_code & code != 0 {
            // Both ends on one side of the region: it cannot be seen, and the line stops.
            if line.take().is_some()
                && let Some(last) = held.take()
            {
                push(out, last);
            }
            continue;
        }
        match line {
            Some(sent) => {
                let here = cover.index(point);
                if here.is_some() && here == cover.index(sent) {
                    held = Some(point);
                    continue;
                }
                if cover.mark(sent, point) {
                    push(out, point);
                    line = Some(point);
                } else {
                    if let Some(last) = held {
                        push(out, last);
                    }
                    line = None;
                }
                held = None;
            }
            None => {
                if cover.mark(previous, point) {
                    out.push(BREAK);
                    out.push(BREAK);
                    push(out, previous);
                    push(out, point);
                    line = Some(point);
                    held = None;
                }
            }
        }
    }
    if line.is_some()
        && let Some(last) = held
    {
        push(out, last);
    }
    (out.len() - start) / 2
}

/// A ring of a shape, each point kept when it is `tolerance` or further from the last
/// kept, and the last always; how many.
fn thin_ring(points: impl Iterator<Item = [f64; 2]>, tolerance: f64, out: &mut Vec<f32>) -> usize {
    let start = out.len();
    let mut last: Option<[f64; 2]> = None;
    let mut held: Option<[f64; 2]> = None;
    for point in points {
        match last {
            Some(from) if (point[0] - from[0]).hypot(point[1] - from[1]) < tolerance => {
                held = Some(point);
            }
            _ => {
                out.push(point[0] as f32);
                out.push(point[1] as f32);
                last = Some(point);
                held = None;
            }
        }
    }
    if let Some(point) = held {
        out.push(point[0] as f32);
        out.push(point[1] as f32);
    }
    (out.len() - start) / 2
}

impl Map {
    /// Reads `topic`'s whole range from `recording`, on a thread of its own, unless it
    /// has been read for this source already.
    fn load_whole(&self, topic: &Arc<Topic>, kind: MapKind, recording: Arc<Recorded>) {
        let generation = self.source.generation();
        {
            let mut state = lock(&self.shared.state);
            let track = state
                .tracks
                .entry(Arc::clone(&topic.name))
                .or_insert_with(|| Track::new(kind));
            if track.whole && track.generation == generation {
                return;
            }
            track.clear();
            track.kind = kind;
            track.whole = true;
            track.loading = true;
            track.generation = generation;
            state.changed(&topic.name);
        }
        let shared = Arc::clone(&self.shared);
        let source = self.source.clone();
        let name = Arc::clone(&topic.name);
        let topic = Arc::clone(topic);
        let spawned = std::thread::Builder::new()
            .name("disrupt-map-load".into())
            .spawn(move || {
                let mut failed: Option<String> = None;
                let mut failures = 0u64;
                let mut batch: Vec<Fix> = Vec::with_capacity(LOAD_BATCH);
                let flush =
                    |batch: &mut Vec<Fix>, done: bool, failures: u64, failed: &Option<String>| {
                        let mut state = lock(&shared.state);
                        let Some(track) = state.tracks.get_mut(&topic.name) else {
                            return false;
                        };
                        if !track.whole || track.generation != generation {
                            return false;
                        }
                        for fix in batch.drain(..) {
                            track.push(fix);
                        }
                        track.failures = failures;
                        if failed.is_some() {
                            track.problem.clone_from(failed);
                        }
                        if done {
                            track.loading = false;
                        }
                        state.changed(&topic.name);
                        drop(state);
                        shared.arrived.notify_all();
                        true
                    };
                let decoder = match &topic.decoder {
                    Ok(decoder) => decoder,
                    Err(why) => {
                        flush(
                            &mut batch,
                            true,
                            0,
                            &Some(format!("`{}` cannot be read: {why}", topic.name)),
                        );
                        return;
                    }
                };
                if let Some(range) = recording.time.clone() {
                    let messages = recording
                        .files
                        .messages(&Topics::only([topic.name.to_string()]), range);
                    for message in messages {
                        if source.generation() != generation {
                            return;
                        }
                        let message = match message {
                            Ok(message) => message,
                            Err(error) => {
                                failed = Some(error.to_string());
                                break;
                            }
                        };
                        match decoder.decode(&message.data) {
                            Ok(value) => batch.extend(fixes_of(kind, &value, message.log_time)),
                            Err(error) => {
                                failures += 1;
                                failed = Some(format!("a message would not decode: {error}"));
                            }
                        }
                        if batch.len() >= LOAD_BATCH && !flush(&mut batch, false, failures, &failed)
                        {
                            return;
                        }
                    }
                }
                flush(&mut batch, true, failures, &failed);
            });
        if let Err(error) = spawned {
            let mut state = lock(&self.shared.state);
            if let Some(track) = state.tracks.get_mut(&*name) {
                track.loading = false;
                track.problem = Some(format!("no thread to read it on: {error}"));
            }
        }
    }

    /// Waits until something changed after `after`, or a restart, or `deadline`.
    fn wait_newer(&self, after: u64, deadline: Instant) -> bool {
        let mut state = lock(&self.shared.state);
        let restarts = state.restarts;
        loop {
            if state.seq > after || state.restarts != restarts {
                return true;
            }
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                return false;
            };
            state = self
                .shared
                .arrived
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    fn drawing(&self, question: &Question) -> Result<Answer, String> {
        if question.topics.len() > MOST_TOPICS {
            return Err(format!("ask about at most {MOST_TOPICS} topics at once"));
        }
        let at = question
            .at
            .as_deref()
            .map(str::parse::<u64>)
            .transpose()
            .map_err(|_| "at must be a whole number of nanoseconds in a string".to_string())?;
        // Fix topics of files are read whole first.
        if let Some(recording) = self.source.recording() {
            for name in &question.topics {
                if let Some(topic) = self.source.topic(name)
                    && let Some(kind @ (MapKind::Fix | MapKind::Fixes)) = kind_of(&topic.schema)
                {
                    self.load_whole(&topic, kind, Arc::clone(&recording));
                }
            }
        }
        if let Some(after) = &question.after {
            let after = after
                .parse::<u64>()
                .map_err(|_| "after must be a whole number in a string".to_string())?;
            if !self.wait_newer(after, Instant::now() + CHANGE_WAIT) {
                return Ok(Answer::Json(
                    json!({ "seq": after.to_string(), "unchanged": true }),
                ));
            }
        }
        let geometry = match (question.zoom, question.region) {
            (Some(zoom), Some(region))
                if zoom <= DEEPEST && region.iter().all(|v| v.is_finite()) =>
            {
                Some((zoom, region))
            }
            (None, _) | (_, None) => None,
            _ => return Err("zoom must be at most 30 and the region four numbers".into()),
        };
        let state = lock(&self.shared.state);
        let mut floats: Vec<f32> = Vec::new();
        let fix_topics = question
            .topics
            .iter()
            .filter(|name| {
                state
                    .tracks
                    .get(name.as_str())
                    .is_some_and(|track| track.kind != MapKind::GeoJson)
            })
            .count()
            .max(1);
        let budget = MOST_POINTS / fix_topics;
        let mut answers = Vec::with_capacity(question.topics.len());
        for name in &question.topics {
            let topic = self.source.topic(name);
            let schema = topic.as_ref().map(|t| t.schema.clone()).unwrap_or_default();
            let kind = kind_of(&schema);
            let Some(track) = state.tracks.get(name.as_str()) else {
                let problem = match (&topic, kind) {
                    (None, _) => Some(format!("The source offers no topic `{name}` now")),
                    (Some(_), None) => Some(format!(
                        "`{name}` is a {schema}, which the map does not draw"
                    )),
                    _ => None,
                };
                answers.push(json!({
                    "topic": name,
                    "kind": kind.map(|kind| if kind == MapKind::GeoJson { "geojson" } else { "fix" }),
                    "schema": schema,
                    "total": 0,
                    "dropped": 0,
                    "loading": false,
                    "problem": problem,
                    "version": null,
                    "sent": false,
                    "count": 0,
                    "shapes": [],
                    "bounds": null,
                    "latest": null,
                }));
                continue;
            };
            let version = geometry.map(|(zoom, [x0, y0, x1, y1])| {
                format!("{}:{zoom}:{x0}:{y0}:{x1}:{y1}", track.seq)
            });
            let sent = version.is_some() && question.known.get(name.as_str()) != version.as_ref();
            let mut count = 0;
            let mut shapes = Vec::new();
            if sent && let Some((zoom, [x0, y0, x1, y1])) = geometry {
                let scale = 256.0 * 2f64.powi(i32::from(zoom));
                let (w, h) = (x1 - x0, y1 - y0);
                let to_px = |[x, y]: [f64; 2]| [x * scale - x0, y * scale - y0];
                let start = floats.len();
                // Past the budget, coarser cells: the line is drawn as a band, never as a
                // shortcut across what it did.
                let mut cell = CELL_PX;
                loop {
                    floats.truncate(start);
                    let mut cover = Cover::new(w, h, cell);
                    count = thin_history(
                        track.fixes.iter().map(|fix| to_px(fix.at)),
                        w,
                        h,
                        &mut cover,
                        &mut floats,
                    );
                    if count <= budget || cell > 1024.0 {
                        break;
                    }
                    cell *= 2.0;
                }
                for shape in &track.shapes {
                    let rings: Vec<usize> = shape
                        .rings
                        .iter()
                        .map(|ring| {
                            if shape.kind == geojson::ShapeKind::Points {
                                for point in ring {
                                    let [x, y] = to_px(*point);
                                    floats.push(x as f32);
                                    floats.push(y as f32);
                                }
                                ring.len()
                            } else {
                                // Shapes are not clipped: a ring is drawn whole or not at all.
                                thin_ring(ring.iter().map(|p| to_px(*p)), TOLERANCE_PX, &mut floats)
                            }
                        })
                        .collect();
                    shapes.push(json!({
                        "kind": shape.kind.name(),
                        "rings": rings,
                        "style": shape.style,
                        "name": shape.name,
                    }));
                }
            }
            let latest = track.latest(at).map(|fix| {
                let (lat, lon) = mercator::unproject(fix.at);
                json!({
                    "lat": lat,
                    "lon": lon,
                    "alt": if fix.alt.is_finite() { Json::from(f64::from(fix.alt)) } else { Json::Null },
                    "logTimeNs": fix.log_time.to_string(),
                    "noFix": fix.no_fix,
                    "covarianceType": fix.covariance_type,
                    "ellipse": ellipse(fix),
                })
            });
            answers.push(json!({
                "topic": name,
                "kind": if track.kind == MapKind::GeoJson { "geojson" } else { "fix" },
                "schema": schema,
                "total": track.fixes.len(),
                "dropped": track.dropped,
                "loading": track.loading,
                "problem": track.problem,
                "version": version,
                "sent": sent,
                "count": count,
                "shapes": shapes,
                "bounds": track.bounds,
                "latest": latest,
            }));
        }
        let header = json!({
            "seq": state.seq.to_string(),
            "zoom": geometry.map(|(zoom, _)| zoom),
            "origin": geometry.map(|(_, [x0, y0, _, _])| [x0, y0]),
            "topics": answers,
        });
        drop(state);
        let mut text = serde_json::to_vec(&header).map_err(|e| e.to_string())?;
        while text.len() % 4 != 0 {
            text.push(b' ');
        }
        let mut bytes = Vec::with_capacity(8 + text.len() + floats.len() * 4);
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(
            &u32::try_from(text.len())
                .map_err(|_| "the answer is too large".to_string())?
                .to_le_bytes(),
        );
        bytes.extend_from_slice(&text);
        for value in floats {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        Ok(Answer::Binary(bytes))
    }
}

impl Processor for Map {
    fn take(&self, messages: &[Message]) {
        let mut state = lock(&self.shared.state);
        let mut changed = false;
        for message in messages {
            // Every topic some panel wants comes here; only fixes and GeoJSON are read.
            let Some(kind) = kind_of(&message.topic.schema) else {
                continue;
            };
            if state
                .tracks
                .get(&message.topic.name)
                .is_some_and(|track| track.whole)
            {
                continue;
            }
            let Ok(decoder) = &message.topic.decoder else {
                continue;
            };
            let decoded = decoder.decode(&message.data);
            let track = state
                .tracks
                .entry(Arc::clone(&message.topic.name))
                .or_insert_with(|| Track::new(kind));
            match decoded {
                Ok(value) if kind == MapKind::GeoJson => match value.get("geojson") {
                    Some(Value::String(text)) => match geojson::parse(text) {
                        Ok(shapes) => {
                            track.set_shapes(shapes);
                            track.problem = None;
                        }
                        Err(why) => {
                            track.failures += 1;
                            track.problem = Some(why);
                        }
                    },
                    _ => {
                        track.failures += 1;
                        track.problem = Some("a message has no `geojson` text".into());
                    }
                },
                Ok(value) => {
                    for fix in fixes_of(kind, &value, message.log_time) {
                        track.push(fix);
                    }
                }
                Err(error) => {
                    track.failures += 1;
                    track.problem = Some(format!("a message would not decode: {error}"));
                }
            }
            let name = Arc::clone(&message.topic.name);
            state.changed(&name);
            changed = true;
        }
        drop(state);
        if changed {
            self.shared.arrived.notify_all();
        }
    }

    fn restart(&self, restart: &Restart) {
        let mut state = lock(&self.shared.state);
        match restart.why {
            Why::Opened => state.tracks.clear(),
            // A seek keeps what was read whole; the rest arrives again from the new time.
            Why::Seek => state.tracks.retain(|_, track| track.whole),
            // Nothing arrived in between: the history goes on.
            Why::Reconnected => {}
        }
        state.restarts += 1;
        state.seq += 1;
        drop(state);
        self.shared.arrived.notify_all();
    }

    fn ask(&self, asked: &Asked<'_>) -> Result<Answer, String> {
        let question: Question = serde_json::from_value(asked.body.clone())
            .map_err(|error| format!("malformed question: {error}"))?;
        match &question.tile {
            Some(tile) => self.tiles.get(tile).map(Answer::Binary),
            None => self.drawing(&question),
        }
    }

    fn problems(&self) -> Vec<Problem> {
        let state = lock(&self.shared.state);
        let mut problems = Vec::new();
        for (topic, track) in &state.tracks {
            if let Some(problem) = &track.problem
                && track.failures > 0
            {
                problems.push(Problem {
                    level: Level::Warning,
                    kind: ProblemKind::Decoding,
                    topic: Some(topic.to_string()),
                    message: format!(
                        "{} {} on `{topic}` could not be shown on the map: {problem}",
                        track.failures,
                        if track.failures == 1 {
                            "message"
                        } else {
                            "messages"
                        }
                    ),
                    count: Some(track.failures),
                    from_ns: None,
                    until_ns: None,
                    action: None,
                });
            }
            if track.dropped > 0 {
                problems.push(Problem {
                    level: Level::Info,
                    kind: ProblemKind::Decoding,
                    topic: Some(topic.to_string()),
                    message: format!(
                        "The map keeps the newest {MOST_FIXES} fixes of `{topic}`; {} older ones are not shown",
                        track.dropped
                    ),
                    count: Some(track.dropped),
                    from_ns: None,
                    until_ns: None,
                    action: None,
                });
            }
        }
        problems
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::FRAC_PI_4;

    use super::*;
    use crate::source::Feed;
    use crate::testing::{self, Ros1};

    /// `sensor_msgs/NavSatFix` as ROS 1 defines it.
    const NAV_SAT_FIX: &str = "Header header\nNavSatStatus status\nfloat64 latitude\n\
        float64 longitude\nfloat64 altitude\nfloat64[9] position_covariance\n\
        uint8 position_covariance_type\n\
        ================================================================================\n\
        MSG: std_msgs/Header\nuint32 seq\ntime stamp\nstring frame_id\n\
        ================================================================================\n\
        MSG: sensor_msgs/NavSatStatus\nint8 status\nuint16 service\n";

    fn gps() -> Arc<Topic> {
        testing::ros1_topic("/gps/fix", "sensor_msgs/NavSatFix", NAV_SAT_FIX)
    }

    /// A NavSatFix at `lat`, `lon`, with a fix, and its covariance as given.
    fn nav_sat_fix(lat: f64, lon: f64, status: i8, covariance: [f64; 9], kind: u8) -> Vec<u8> {
        let mut message = Ros1::default()
            .u32(0)
            .time(0)
            .string("gps")
            .i8(status)
            .u16(1)
            .f64(lat)
            .f64(lon)
            .f64(12.5);
        for value in covariance {
            message = message.f64(value);
        }
        message.u8(kind).done()
    }

    fn fix_at(log_time: u64, lat: f64, lon: f64) -> Message {
        testing::message(&gps(), log_time, nav_sat_fix(lat, lon, 0, [0.0; 9], 0))
    }

    /// Map seeing a live source offering `/gps/fix`, `/fixes`, `/field` and `/greeting`.
    fn live() -> (Feed, Arc<dyn Processor>) {
        let feed = testing::feed();
        feed.open(
            Some("ws://robot:8765".into()),
            None,
            vec![
                gps(),
                testing::json_topic("/fixes", "foxglove.LocationFixes"),
                testing::json_topic("/field", "foxglove.GeoJSON"),
                testing::ros1_topic("/greeting", "std_msgs/String", "string data\n"),
            ],
        );
        let map = make(&testing::context(&feed));
        (feed, map)
    }

    /// An answer read back as `DMP1` lays it out: its JSON, and its points.
    fn drawing(bytes: &[u8]) -> (Json, Vec<[f32; 2]>) {
        assert_eq!(&bytes[..4], b"DMP1");
        let length = u32::from_le_bytes(bytes[4..8].try_into().expect("4")) as usize;
        assert_eq!(length % 4, 0, "the points start on a four-byte boundary");
        let header = serde_json::from_slice(&bytes[8..8 + length]).expect("JSON");
        let floats: Vec<f32> = bytes[8 + length..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        assert_eq!(floats.len() % 2, 0);
        (header, floats.chunks(2).map(|p| [p[0], p[1]]).collect())
    }

    fn ask_drawing(map: &dyn Processor, body: Json) -> (Json, Vec<[f32; 2]>) {
        drawing(&testing::ask_binary(map, body))
    }

    /// The whole world at zoom 1 is 512 pixels across; this region is its middle.
    fn middle(topics: &[&str]) -> Json {
        json!({"topics": topics, "zoom": 1, "region": [200.0, 200.0, 300.0, 300.0]})
    }

    #[test]
    fn kind_should_be_read_from_the_types_name_in_every_encoding() {
        for name in [
            "sensor_msgs/NavSatFix",
            "sensor_msgs/msg/NavSatFix",
            "foxglove.LocationFix",
            "foxglove_msgs/msg/LocationFix",
        ] {
            assert_eq!(kind_of(name), Some(MapKind::Fix), "{name}");
        }
        assert_eq!(kind_of("foxglove.LocationFixes"), Some(MapKind::Fixes));
        assert_eq!(kind_of("foxglove_msgs/GeoJSON"), Some(MapKind::GeoJson));
        assert_eq!(kind_of("nav_msgs/Odometry"), None);
    }

    #[test]
    fn mercator_should_put_the_equator_and_meridian_in_the_middle_and_come_back() {
        assert_eq!(mercator::project(0.0, 0.0), [0.5, 0.5]);
        assert_eq!(
            mercator::project(90.0, -180.0),
            mercator::project(mercator::MOST_LATITUDE, -180.0)
        );
        let (lat, lon) = mercator::unproject(mercator::project(51.5, -0.12));
        assert!((lat - 51.5).abs() < 1e-9 && (lon + 0.12).abs() < 1e-9);
        let top = mercator::project(mercator::MOST_LATITUDE, 0.0)[1];
        assert!(top.abs() < 1e-9, "{top}");
    }

    fn value(json: Json) -> Value {
        let topic = testing::json_topic("/j", "foxglove.LocationFix");
        let decoder = topic.decoder.as_ref().expect("reads JSON");
        decoder
            .decode(json.to_string().as_bytes())
            .expect("decodes")
    }

    #[test]
    fn fix_without_a_place_or_outside_the_world_should_be_passed_over() {
        assert!(fix_of(&value(json!({"latitude": 1.0})), 1).is_none());
        assert!(fix_of(&value(json!({"latitude": 91.0, "longitude": 0.0})), 1).is_none());
        assert!(fix_of(&value(json!({"latitude": 0.0, "longitude": 181.0})), 1).is_none());
    }

    #[test]
    fn receiver_without_a_fix_should_be_passed_over_only_at_zero_zero() {
        let at_zero = json!({"latitude": 0.0, "longitude": 0.0, "status": {"status": -1}});
        let somewhere = json!({"latitude": 1.0, "longitude": 2.0, "status": {"status": -1}});

        assert!(fix_of(&value(at_zero), 1).is_none());
        assert!(fix_of(&value(somewhere), 1).expect("kept").no_fix);
    }

    #[test]
    fn fix_should_keep_east_cross_and_north_covariance_and_named_types() {
        let fix = fix_of(
            &value(json!({
                "latitude": 1.0, "longitude": 2.0,
                "position_covariance": [4.0, 0.5, 9.0, 0.5, 1.0, 9.0, 9.0, 9.0, 9.0],
                "position_covariance_type": "COVARIANCE_TYPE_KNOWN",
            })),
            1,
        )
        .expect("a fix");

        assert_eq!(fix.covariance, [4.0, 0.5, 1.0]);
        assert_eq!(fix.covariance_type, 3);
        assert_eq!(
            covariance_type(Some(&Value::String("APPROXIMATED".into()))),
            1
        );
        assert_eq!(
            covariance_type(Some(&Value::String("DIAGONAL_KNOWN".into()))),
            2
        );
        assert_eq!(covariance_type(Some(&Value::UInt(7))), 3);
    }

    fn fix_with(covariance: [f32; 3], covariance_type: u8) -> Fix {
        Fix {
            log_time: 0,
            at: [0.5, 0.5],
            alt: 0.0,
            covariance,
            covariance_type,
            no_fix: false,
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn ellipse_of_a_diagonal_covariance_should_lie_along_east() {
        let ellipse = ellipse(&fix_with([4.0, 3.0, 1.0], 2)).expect("an ellipse");

        // The cross term is not known for a diagonal: left out, as Foxglove does.
        assert_eq!(ellipse, json!({"major": 2.0, "minor": 1.0, "angle": 0.0}));
    }

    #[test]
    fn ellipse_of_a_known_covariance_should_follow_its_eigenvectors() {
        let ellipse = ellipse(&fix_with([2.0, 1.0, 2.0], 3)).expect("an ellipse");

        // Eigenvalues 3 and 1, the larger along north-east.
        assert!(close(
            ellipse["major"].as_f64().expect("major"),
            3f64.sqrt()
        ));
        assert!(close(ellipse["minor"].as_f64().expect("minor"), 1.0));
        assert!(close(ellipse["angle"].as_f64().expect("angle"), FRAC_PI_4));
    }

    #[test]
    fn ellipse_should_not_be_drawn_when_the_covariance_is_unknown_or_not_a_number() {
        assert_eq!(ellipse(&fix_with([1.0, 0.0, 1.0], 0)), None);
        assert_eq!(ellipse(&fix_with([f32::NAN; 3], 2)), None);
    }

    /// A pixel's points, from a path given as pixel places.
    fn thinned(points: &[[f64; 2]], w: f64, h: f64) -> (usize, Vec<f32>) {
        let mut cover = Cover::new(w, h, CELL_PX);
        let mut out = Vec::new();
        let count = thin_history(points.iter().copied(), w, h, &mut cover, &mut out);
        (count, out)
    }

    #[test]
    fn receiver_standing_still_should_cost_two_points_however_long_it_stands() {
        let still = vec![[50.0, 50.0]; 10_000];

        let (count, _) = thinned(&still, 100.0, 100.0);

        assert!(count <= 2, "{count}");
    }

    #[test]
    fn second_lap_over_the_same_road_should_add_nothing_but_its_ends() {
        let lap: Vec<[f64; 2]> = (0..100).map(|i| [10.0 + f64::from(i), 50.0]).collect();
        let twice: Vec<[f64; 2]> = lap.iter().chain(&lap).copied().collect();

        let (once, _) = thinned(&lap, 200.0, 100.0);
        let (both, _) = thinned(&twice, 200.0, 100.0);

        assert!(both <= once + 1, "{once} then {both}");
    }

    #[test]
    fn line_leaving_the_region_should_break_and_start_again_where_it_comes_back() {
        // In, out past the right edge and back along a row it has not drawn.
        let path = [
            [10.0, 10.0],
            [50.0, 10.0],
            [150.0, 10.0],
            [160.0, 20.0],
            [150.0, 60.0],
            [50.0, 60.0],
        ];

        let (_, out) = thinned(&path, 100.0, 100.0);

        let points: Vec<[f32; 2]> = out.chunks(2).map(|p| [p[0], p[1]]).collect();
        let breaks = points.iter().filter(|p| p[0].is_nan()).count();
        assert_eq!(breaks, 1, "{points:?}");
        // It starts again at the point before the first segment worth drawing.
        let after = points.iter().position(|p| p[0].is_nan()).expect("a break") + 1;
        assert_eq!(points[after], [150.0, 60.0]);
        assert_eq!(*points.last().expect("points"), [50.0, 60.0]);
    }

    #[test]
    fn points_sent_should_be_bounded_by_the_cells_the_line_covers() {
        // A thousand laps of a small square, each a little off the last.
        let mut path = Vec::new();
        for lap in 0..1000 {
            let wobble = f64::from(lap % 7) * 0.1;
            for [x, y] in [[10.0, 10.0], [40.0, 10.0], [40.0, 40.0], [10.0, 40.0]] {
                path.push([x + wobble, y + wobble]);
            }
        }

        let (count, _) = thinned(&path, 100.0, 100.0);

        assert!(count < 100, "{count}");
    }

    #[test]
    fn ring_should_keep_points_further_apart_than_the_tolerance_and_its_last() {
        let ring = [[0.0, 0.0], [0.1, 0.0], [0.2, 0.0], [5.0, 0.0], [5.1, 0.0]];
        let mut out = Vec::new();

        let count = thin_ring(ring.into_iter(), TOLERANCE_PX, &mut out);

        assert_eq!(count, 3);
        assert_eq!(out, [0.0, 0.0, 5.0, 0.0, 5.1, 0.0]);
    }

    #[test]
    fn fixes_should_be_drawn_in_pixels_from_the_regions_corner() {
        let (_feed, map) = live();
        map.take(&[fix_at(1, 0.0, 0.0)]);

        let (header, points) = ask_drawing(&*map, middle(&["/gps/fix"]));

        let topic = &header["topics"][0];
        assert_eq!(header["zoom"], 1);
        assert_eq!(header["origin"], json!([200.0, 200.0]));
        assert_eq!(topic["kind"], "fix");
        assert_eq!(topic["schema"], "sensor_msgs/NavSatFix");
        assert_eq!(
            (topic["total"].clone(), topic["count"].clone()),
            (json!(1), json!(1))
        );
        assert_eq!(topic["sent"], true);
        assert_eq!(points, [[56.0, 56.0]]);
    }

    #[test]
    fn latest_should_be_the_last_fix_logged_at_or_before_the_time_asked() {
        let (_feed, map) = live();
        map.take(&[
            fix_at(10, 1.0, 2.0),
            fix_at(20, 3.0, 4.0),
            fix_at(30, 5.0, 6.0),
        ]);

        let (at_25, _) = ask_drawing(&*map, json!({"topics": ["/gps/fix"], "at": "25"}));
        let (newest, _) = ask_drawing(&*map, json!({"topics": ["/gps/fix"]}));
        let (before, _) = ask_drawing(&*map, json!({"topics": ["/gps/fix"], "at": "5"}));

        let latest = &at_25["topics"][0]["latest"];
        assert_eq!(latest["logTimeNs"], "20");
        assert!(close(latest["lat"].as_f64().expect("lat"), 3.0));
        assert!(close(latest["lon"].as_f64().expect("lon"), 4.0));
        assert_eq!(latest["alt"], 12.5);
        assert_eq!(latest["noFix"], false);
        assert_eq!(newest["topics"][0]["latest"]["logTimeNs"], "30");
        assert_eq!(before["topics"][0]["latest"], Json::Null);
        // Asked without a region, nothing is drawn.
        assert_eq!(newest["topics"][0]["sent"], false);
    }

    #[test]
    fn fix_logged_out_of_order_should_be_kept_in_log_time_order() {
        let (_feed, map) = live();
        map.take(&[fix_at(30, 5.0, 6.0), fix_at(10, 1.0, 2.0)]);

        let (header, _) = ask_drawing(&*map, json!({"topics": ["/gps/fix"]}));

        assert_eq!(header["topics"][0]["latest"]["logTimeNs"], "30");
    }

    #[test]
    fn latest_fix_should_carry_its_covariance_ellipse() {
        let (_feed, map) = live();
        let covariance = [4.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 9.0];
        map.take(&[testing::message(
            &gps(),
            1,
            nav_sat_fix(1.0, 2.0, 0, covariance, 2),
        )]);

        let (header, _) = ask_drawing(&*map, json!({"topics": ["/gps/fix"]}));

        let latest = &header["topics"][0]["latest"];
        assert_eq!(latest["covarianceType"], 2);
        assert_eq!(
            latest["ellipse"],
            json!({"major": 2.0, "minor": 1.0, "angle": 0.0})
        );
    }

    #[test]
    fn geometry_the_panel_holds_should_not_be_sent_again() {
        let (_feed, map) = live();
        map.take(&[fix_at(1, 0.0, 0.0)]);
        let (first, _) = ask_drawing(&*map, middle(&["/gps/fix"]));
        let version = first["topics"][0]["version"].clone();

        let mut again = middle(&["/gps/fix"]);
        again["known"] = json!({"/gps/fix": version});
        let (header, points) = ask_drawing(&*map, again);

        assert_eq!(header["topics"][0]["sent"], false);
        assert_eq!(header["topics"][0]["version"], version);
        assert!(points.is_empty());
    }

    #[test]
    fn new_fix_should_change_the_version() {
        let (_feed, map) = live();
        map.take(&[fix_at(1, 0.0, 0.0)]);
        let (first, _) = ask_drawing(&*map, middle(&["/gps/fix"]));

        map.take(&[fix_at(2, 0.1, 0.1)]);
        let (second, _) = ask_drawing(&*map, middle(&["/gps/fix"]));

        assert_ne!(
            first["topics"][0]["version"],
            second["topics"][0]["version"]
        );
    }

    #[test]
    fn location_fixes_should_give_each_fix_of_a_message() {
        let (_feed, map) = live();
        let fixes = testing::json_topic("/fixes", "foxglove.LocationFixes");
        let message = json!({"fixes": [
            {"latitude": 0.0, "longitude": 0.0},
            {"latitude": 0.1, "longitude": 0.1},
            {"longitude": 0.1},
        ]});
        map.take(&[testing::message(
            &fixes,
            1,
            message.to_string().into_bytes(),
        )]);

        let (header, _) = ask_drawing(&*map, json!({"topics": ["/fixes"]}));

        assert_eq!(header["topics"][0]["total"], 2);
        assert_eq!(header["topics"][0]["kind"], "fix");
    }

    #[test]
    fn topic_not_offered_or_not_drawn_should_say_why() {
        let (_feed, map) = live();

        let (header, _) = ask_drawing(&*map, json!({"topics": ["/nowhere", "/greeting"]}));

        assert_eq!(
            header["topics"][0]["problem"],
            "The source offers no topic `/nowhere` now"
        );
        assert_eq!(
            header["topics"][1]["problem"],
            "`/greeting` is a std_msgs/String, which the map does not draw"
        );
        assert_eq!(header["topics"][1]["kind"], Json::Null);
    }

    #[test]
    fn question_out_of_bounds_should_be_refused() {
        let (_feed, map) = live();
        let many: Vec<String> = (0..65).map(|i| format!("/t{i}")).collect();

        assert!(testing::ask(&*map, json!({"topics": many})).is_err());
        assert!(
            testing::ask(
                &*map,
                json!({"topics": [], "zoom": 31, "region": [0, 0, 1, 1]})
            )
            .is_err()
        );
        assert!(testing::ask(&*map, json!({"topics": [], "at": "soon"})).is_err());
    }

    #[test]
    fn history_past_a_million_fixes_should_keep_the_newest_and_say_so() {
        let mut track = Track::new(MapKind::Fix);
        for i in 0..=MOST_FIXES as u64 {
            track.push(Fix {
                log_time: i,
                ..fix_with([f32::NAN; 3], 0)
            });
        }
        let map = Map {
            source: SourceView::default(),
            shared: Arc::new(Shared {
                state: Mutex::new(State::default()),
                arrived: Condvar::new(),
            }),
            tiles: Tiles::at(None),
        };
        lock(&map.shared.state)
            .tracks
            .insert(Arc::from("/gps/fix"), track);

        let problems = map.problems();
        let state = lock(&map.shared.state);
        let kept = &state.tracks["/gps/fix"];

        assert_eq!(kept.fixes.len(), MOST_FIXES);
        assert_eq!(kept.fixes.front().map(|f| f.log_time), Some(1));
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].level, Level::Info);
        assert_eq!(
            problems[0].message,
            "The map keeps the newest 1000000 fixes of `/gps/fix`; 1 older ones are not shown"
        );
    }

    #[test]
    fn history_past_the_point_budget_should_be_drawn_with_coarser_cells() {
        let (_feed, map) = live();
        // Rows 4 px apart across a region 2,400 px square at zoom 12: 360,000 fixes,
        // each in a cell of its own at the finest.
        let zoom = 12;
        let scale = 256.0 * 2f64.powi(zoom);
        let messages: Vec<Message> = (0..600u32)
            .flat_map(|row| (0..600u32).map(move |column| (row, column)))
            .enumerate()
            .map(|(i, (row, column))| {
                let column = if row % 2 == 0 { column } else { 599 - column };
                let (lat, lon) = mercator::unproject([
                    (2.0 + f64::from(column) * 4.0) / scale + 0.5,
                    (2.0 + f64::from(row) * 4.0) / scale + 0.3,
                ]);
                fix_at(i as u64, lat, lon)
            })
            .collect();
        map.take(&messages);
        let x0 = 0.5 * scale;
        let y0 = 0.3 * scale;

        let (header, points) = ask_drawing(
            &*map,
            json!({"topics": ["/gps/fix"], "zoom": zoom, "region": [x0, y0, x0 + 2400.0, y0 + 2400.0]}),
        );

        let count = header["topics"][0]["count"].as_u64().expect("count");
        assert_eq!(header["topics"][0]["total"], 360_000);
        assert!(count as usize <= MOST_POINTS, "{count}");
        assert!(count > 1000, "{count}");
        assert_eq!(points.len() as u64, count);
    }

    const FIELD: &str = r##"{"type": "FeatureCollection", "features": [
        {"type": "Feature", "properties": {"name": "fence", "style": {"color": "#f00"}},
         "geometry": {"type": "LineString", "coordinates": [[0, 0], [0.01, 0.01]]}},
        {"type": "Feature", "properties": {},
         "geometry": {"type": "Polygon", "coordinates": [[[0, 0], [0.01, 0], [0.01, 0.01], [0, 0]]]}},
        {"type": "Point", "coordinates": [0.02, 0.02]}
    ]}"##;

    #[test]
    fn geojson_should_be_drawn_as_its_shapes_with_their_style_and_name() {
        let (_feed, map) = live();
        let field = testing::json_topic("/field", "foxglove.GeoJSON");
        let message = json!({ "geojson": FIELD }).to_string().into_bytes();
        map.take(&[testing::message(&field, 1, message)]);

        let (header, points) = ask_drawing(
            &*map,
            json!({"topics": ["/field"], "zoom": 18, "region": [0.5 * 256.0 * 262_144.0 - 100.0, 0.5 * 256.0 * 262_144.0 - 100.0, 0.5 * 256.0 * 262_144.0 + 100.0, 0.5 * 256.0 * 262_144.0 + 100.0]}),
        );

        let topic = &header["topics"][0];
        assert_eq!(topic["kind"], "geojson");
        let shapes = topic["shapes"].as_array().expect("shapes");
        let kinds: Vec<&str> = shapes
            .iter()
            .map(|s| s["kind"].as_str().expect("a kind"))
            .collect();
        assert_eq!(kinds, ["line", "polygon", "points"]);
        assert_eq!(shapes[0]["name"], "fence");
        assert_eq!(shapes[0]["style"], json!({"color": "#f00"}));
        assert_eq!(shapes[1]["name"], Json::Null);
        assert_eq!(shapes[0]["rings"], json!([2]));
        assert_eq!(shapes[1]["rings"], json!([4]));
        assert_eq!(shapes[2]["rings"], json!([1]));
        assert_eq!(points.len(), 7);
        // Longitude 0 is the region's middle, 100 px in.
        assert!((points[0][0] - 100.0).abs() < 0.01, "{points:?}");
        let bounds = topic["bounds"].as_array().expect("bounds");
        assert!(bounds[0].as_f64() < bounds[2].as_f64());
    }

    #[test]
    fn geojson_that_does_not_parse_should_be_counted_in_problems() {
        let (_feed, map) = live();
        let field = testing::json_topic("/field", "foxglove.GeoJSON");
        let bad = json!({ "geojson": "{" }).to_string().into_bytes();
        map.take(&[testing::message(&field, 1, bad)]);

        let problems = map.problems();

        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].kind, ProblemKind::Decoding);
        assert!(
            problems[0].message.starts_with(
                "1 message on `/field` could not be shown on the map: its GeoJSON does not parse"
            ),
            "{}",
            problems[0].message
        );
    }

    #[test]
    fn panel_asking_for_newer_should_be_told_nothing_changed_after_waiting() {
        let (_feed, map) = live();
        map.take(&[fix_at(1, 0.0, 0.0)]);
        let (first, _) = ask_drawing(&*map, json!({"topics": ["/gps/fix"]}));
        let seq = first["seq"].as_str().expect("seq").to_string();
        let started = Instant::now();

        let answer = testing::ask_json(&*map, json!({"topics": ["/gps/fix"], "after": seq}));

        assert!(started.elapsed() >= CHANGE_WAIT - Duration::from_millis(50));
        assert_eq!(answer, json!({"seq": seq, "unchanged": true}));
    }

    #[test]
    fn panel_asking_for_newer_should_be_answered_as_soon_as_a_fix_comes() {
        let (_feed, map) = live();
        map.take(&[fix_at(1, 0.0, 0.0)]);
        let (first, _) = ask_drawing(&*map, json!({"topics": ["/gps/fix"]}));
        let seq = first["seq"].as_str().expect("seq").to_string();
        let later = Arc::clone(&map);
        let sender = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            later.take(&[fix_at(2, 1.0, 1.0)]);
        });
        let started = Instant::now();

        let (header, _) = ask_drawing(&*map, json!({"topics": ["/gps/fix"], "after": seq}));

        sender.join().expect("sent");
        assert!(started.elapsed() < CHANGE_WAIT);
        assert_eq!(header["topics"][0]["total"], 2);
    }

    #[test]
    fn connection_made_again_should_keep_the_history_and_another_source_forget_it() {
        let (_feed, map) = live();
        map.take(&[fix_at(1, 0.0, 0.0)]);

        map.restart(&Restart {
            why: Why::Reconnected,
            at_ns: None,
            epoch: 2,
        });
        let (kept, _) = ask_drawing(&*map, json!({"topics": ["/gps/fix"]}));
        map.restart(&Restart {
            why: Why::Opened,
            at_ns: None,
            epoch: 3,
        });
        let (forgotten, _) = ask_drawing(&*map, json!({"topics": ["/gps/fix"]}));

        assert_eq!(kept["topics"][0]["total"], 1);
        assert_eq!(forgotten["topics"][0]["total"], 0);
    }

    /// Map seeing a recording of fixes on `/gps/fix` along the equator, a fix every
    /// 100 ms.
    fn recording(folder: &tempfile::TempDir, count: u32) -> (Feed, Arc<dyn Processor>) {
        let file = folder.path().join("gps.mcap");
        let fixes: Vec<(u64, Vec<u8>)> = (0..count)
            .map(|i| {
                let message = nav_sat_fix(0.0, f64::from(i) * 0.001, 0, [0.0; 9], 0);
                (1_000_000_000 + u64::from(i) * 100_000_000, message)
            })
            .collect();
        testing::write_mcap_ros1(
            &file,
            &[("/gps/fix", "sensor_msgs/NavSatFix", NAV_SAT_FIX, fixes)],
        );
        let path = file.to_string_lossy().into_owned();
        let recorded = crate::files::open_recorded(std::slice::from_ref(&path)).expect("opens");
        let feed = testing::feed();
        feed.open(Some(path), Some(Arc::new(recorded)), vec![gps()]);
        let map = make(&testing::context(&feed));
        (feed, map)
    }

    /// Asks until the topic is no longer loading.
    fn loaded(map: &dyn Processor) -> Json {
        let started = Instant::now();
        loop {
            let (header, _) = ask_drawing(map, json!({"topics": ["/gps/fix"]}));
            if header["topics"][0]["loading"] == false {
                return header;
            }
            assert!(started.elapsed() < Duration::from_secs(10), "still loading");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn fixes_of_a_recording_should_be_read_whole_when_first_asked_for() {
        let folder = tempfile::tempdir().expect("a folder");
        let (_feed, map) = recording(&folder, 50);

        let header = loaded(&*map);

        assert_eq!(header["topics"][0]["total"], 50);
        assert_eq!(header["topics"][0]["latest"]["logTimeNs"], "5900000000");
    }

    #[test]
    fn fixes_played_back_should_not_be_taken_again_once_read_whole() {
        let folder = tempfile::tempdir().expect("a folder");
        let (_feed, map) = recording(&folder, 50);
        loaded(&*map);

        map.take(&[fix_at(1_000_000_000, 0.0, 0.0)]);
        let header = loaded(&*map);

        assert_eq!(header["topics"][0]["total"], 50);
    }

    #[test]
    fn seek_should_keep_what_was_read_whole() {
        let folder = tempfile::tempdir().expect("a folder");
        let (_feed, map) = recording(&folder, 50);
        loaded(&*map);

        map.restart(&Restart {
            why: Why::Seek,
            at_ns: Some(2_000_000_000),
            epoch: 2,
        });
        let (header, _) = ask_drawing(&*map, json!({"topics": ["/gps/fix"]}));

        // Not read again: whole and not loading from the first answer after the seek.
        assert_eq!(header["topics"][0]["loading"], false);
        assert_eq!(header["topics"][0]["total"], 50);
    }

    /// A drawing answer with JSON padded to four bytes, a fix history that leaves the
    /// region and comes back (a break), its latest fix with a covariance ellipse, GeoJSON
    /// shapes of each kind with a style and a name, a topic the source does not offer
    /// and one the map does not draw. The desktop app's reader is tested against the same bytes; after a
    /// deliberate change to the layout, write it again with
    /// `UPDATE_FIXTURES=1 cargo test -p disrupt-live fixture`.
    #[test]
    fn drawing_should_match_the_fixture_shared_with_the_reader() {
        let (_feed, map) = live();
        // At zoom 1 the world is 512 px across; the region is 200 to 300 px each way. The
        // names asked about leave the JSON two bytes short of four, so it is padded.
        let at = |x: f64, y: f64| mercator::unproject([(200.0 + x) / 512.0, (200.0 + y) / 512.0]);
        let covariance = [4.0, 1.0, 0.0, 1.0, 2.0, 0.0, 0.0, 0.0, 9.0];
        let path = [
            (10.0, 10.0),
            (50.0, 10.0),
            (150.0, 10.0),
            (160.0, 40.0),
            (150.0, 60.0),
            (50.0, 60.0),
        ];
        let mut messages: Vec<Message> = path
            .iter()
            .enumerate()
            .map(|(i, &(x, y))| {
                let (lat, lon) = at(x, y);
                testing::message(
                    &gps(),
                    i as u64 + 1,
                    nav_sat_fix(lat, lon, 0, covariance, 3),
                )
            })
            .collect();
        let lon_lat = |x: f64, y: f64| {
            let (lat, lon) = at(x, y);
            json!([lon, lat])
        };
        let geojson = json!({"type": "FeatureCollection", "features": [
            {"type": "Feature",
             "properties": {"name": "fence", "style": {"color": "#f00", "weight": 2}},
             "geometry": {"type": "LineString",
                          "coordinates": [lon_lat(20.0, 80.0), lon_lat(80.0, 80.0)]}},
            {"type": "Feature", "properties": {"name": "lot"},
             "geometry": {"type": "Polygon", "coordinates": [[
                 lon_lat(20.0, 20.0), lon_lat(40.0, 20.0), lon_lat(40.0, 40.0),
                 lon_lat(20.0, 20.0)]]}},
            {"type": "MultiPoint", "coordinates": [lon_lat(70.0, 30.0), lon_lat(75.0, 35.0)]},
        ]});
        let field = testing::json_topic("/field", "foxglove.GeoJSON");
        messages.push(testing::message(
            &field,
            10,
            json!({ "geojson": geojson.to_string() })
                .to_string()
                .into_bytes(),
        ));
        map.take(&messages);

        let bytes = testing::ask_binary(
            &*map,
            json!({"topics": ["/gps/fix", "/field", "/away", "/greeting"], "zoom": 1,
                   "region": [200.0, 200.0, 300.0, 300.0], "at": "5"}),
        );

        testing::fixture("answers/map.bin", &bytes);
    }
}
