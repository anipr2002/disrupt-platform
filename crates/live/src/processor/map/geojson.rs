//! GeoJSON as Foxglove's Map reads it from a `foxglove.GeoJSON` message's `geojson`
//! text: one object, or a list of them; a `FeatureCollection`'s features, a `Feature`'s
//! geometry, or a bare geometry, of any type. A feature's `properties.style` (Leaflet's
//! path options: `color`, `weight`, `opacity`, `fillColor`, `fillOpacity`) and
//! `properties.name` are kept for the panel. Coordinates are `[longitude, latitude]`,
//! held projected to Web Mercator as the map draws them.

use serde_json::Value as Json;

use super::mercator;

/// What a shape is drawn as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapeKind {
    /// A dot at each of its one ring's points.
    Points,
    /// Each ring a line.
    Line,
    /// The first ring an outline, the rest holes in it.
    Polygon,
}

impl ShapeKind {
    /// Its name on the wire.
    pub fn name(self) -> &'static str {
        match self {
            ShapeKind::Points => "points",
            ShapeKind::Line => "line",
            ShapeKind::Polygon => "polygon",
        }
    }
}

/// One shape of a feature, in Web Mercator's unit square.
#[derive(Debug, Clone)]
pub struct Shape {
    pub kind: ShapeKind,
    pub rings: Vec<Vec<[f64; 2]>>,
    /// The feature's `properties.style`, as it was written.
    pub style: Option<Json>,
    /// The feature's `properties.name`.
    pub name: Option<String>,
}

/// The most shapes one message gives.
const MOST_SHAPES: usize = 100_000;

/// The shapes `text` holds, or why it cannot be read.
pub fn parse(text: &str) -> Result<Vec<Shape>, String> {
    let json: Json =
        serde_json::from_str(text).map_err(|e| format!("its GeoJSON does not parse: {e}"))?;
    let mut shapes = Vec::new();
    match &json {
        Json::Array(objects) => {
            for object in objects {
                object_shapes(object, &mut shapes);
            }
        }
        object => object_shapes(object, &mut shapes),
    }
    shapes.truncate(MOST_SHAPES);
    Ok(shapes)
}

fn object_shapes(object: &Json, shapes: &mut Vec<Shape>) {
    match object["type"].as_str() {
        Some("FeatureCollection") => {
            for feature in object["features"].as_array().into_iter().flatten() {
                object_shapes(feature, shapes);
            }
        }
        Some("Feature") => {
            let properties = &object["properties"];
            let style = properties
                .get("style")
                .filter(|style| style.is_object())
                .cloned();
            let name = properties
                .get("name")
                .and_then(Json::as_str)
                .map(str::to_string);
            let from = shapes.len();
            geometry_shapes(&object["geometry"], shapes);
            for shape in &mut shapes[from..] {
                shape.style.clone_from(&style);
                shape.name.clone_from(&name);
            }
        }
        _ => geometry_shapes(object, shapes),
    }
}

fn point(value: &Json) -> Option<[f64; 2]> {
    let pair = value.as_array()?;
    let lon = pair.first()?.as_f64()?;
    let lat = pair.get(1)?.as_f64()?;
    (lon.is_finite() && lat.is_finite()).then(|| mercator::project(lat, lon))
}

fn ring(value: &Json) -> Vec<[f64; 2]> {
    value
        .as_array()
        .map(|points| points.iter().filter_map(point).collect())
        .unwrap_or_default()
}

fn rings(value: &Json) -> Vec<Vec<[f64; 2]>> {
    value
        .as_array()
        .map(|rings| {
            rings
                .iter()
                .map(ring)
                .filter(|ring| !ring.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn geometry_shapes(geometry: &Json, shapes: &mut Vec<Shape>) {
    let coordinates = &geometry["coordinates"];
    let made: Vec<(ShapeKind, Vec<Vec<[f64; 2]>>)> = match geometry["type"].as_str() {
        Some("Point") => vec![(
            ShapeKind::Points,
            point(coordinates)
                .map(|p| vec![vec![p]])
                .unwrap_or_default(),
        )],
        Some("MultiPoint") => vec![(ShapeKind::Points, vec![ring(coordinates)])],
        Some("LineString") => vec![(ShapeKind::Line, vec![ring(coordinates)])],
        Some("MultiLineString") => vec![(ShapeKind::Line, rings(coordinates))],
        Some("Polygon") => vec![(ShapeKind::Polygon, rings(coordinates))],
        Some("MultiPolygon") => coordinates
            .as_array()
            .into_iter()
            .flatten()
            .map(|polygon| (ShapeKind::Polygon, rings(polygon)))
            .collect(),
        Some("GeometryCollection") => {
            for inner in geometry["geometries"].as_array().into_iter().flatten() {
                geometry_shapes(inner, shapes);
            }
            return;
        }
        _ => return,
    };
    for (kind, rings) in made {
        let rings: Vec<_> = rings.into_iter().filter(|ring| !ring.is_empty()).collect();
        if !rings.is_empty() {
            shapes.push(Shape {
                kind,
                rings,
                style: None,
                name: None,
            });
        }
    }
}
