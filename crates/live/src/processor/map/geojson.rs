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

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(shapes: &[Shape]) -> Vec<(ShapeKind, Vec<usize>)> {
        shapes
            .iter()
            .map(|shape| (shape.kind, shape.rings.iter().map(Vec::len).collect()))
            .collect()
    }

    #[test]
    fn every_geometry_type_should_become_its_shapes() {
        let text = r#"{"type": "GeometryCollection", "geometries": [
            {"type": "Point", "coordinates": [1, 2]},
            {"type": "MultiPoint", "coordinates": [[1, 2], [3, 4]]},
            {"type": "LineString", "coordinates": [[1, 2], [3, 4], [5, 6]]},
            {"type": "MultiLineString", "coordinates": [[[1, 2], [3, 4]], [[5, 6], [7, 8]]]},
            {"type": "Polygon", "coordinates": [[[0, 0], [1, 0], [1, 1], [0, 0]], [[0.2, 0.2], [0.3, 0.2], [0.2, 0.3], [0.2, 0.2]]]},
            {"type": "MultiPolygon", "coordinates": [[[[0, 0], [1, 0], [0, 1], [0, 0]]], [[[5, 5], [6, 5], [5, 6], [5, 5]]]]}
        ]}"#;

        let shapes = parse(text).expect("parses");

        assert_eq!(
            kinds(&shapes),
            [
                (ShapeKind::Points, vec![1]),
                (ShapeKind::Points, vec![2]),
                (ShapeKind::Line, vec![3]),
                (ShapeKind::Line, vec![2, 2]),
                (ShapeKind::Polygon, vec![4, 4]),
                (ShapeKind::Polygon, vec![4]),
                (ShapeKind::Polygon, vec![4]),
            ]
        );
    }

    #[test]
    fn coordinates_should_be_longitude_then_latitude_in_web_mercator() {
        let shapes = parse(r#"{"type": "Point", "coordinates": [90, 0]}"#).expect("parses");

        assert_eq!(shapes[0].rings[0][0], [0.75, 0.5]);
    }

    #[test]
    fn feature_should_give_its_style_and_name_to_each_of_its_shapes() {
        let text = r##"[{"type": "Feature",
            "properties": {"name": "lot", "style": {"color": "#00f", "weight": 2}},
            "geometry": {"type": "MultiLineString", "coordinates": [[[1, 2], [3, 4]], [[5, 6], [7, 8]]]}},
            {"type": "Feature", "properties": {"style": "red"},
            "geometry": {"type": "Point", "coordinates": [1, 2]}}]"##;

        let shapes = parse(text).expect("parses");

        assert_eq!(shapes[0].name.as_deref(), Some("lot"));
        assert_eq!(
            shapes[0].style,
            Some(serde_json::json!({"color": "#00f", "weight": 2}))
        );
        // A style that is not an object is not Leaflet's and is left out.
        assert_eq!(shapes[1].style, None);
    }

    #[test]
    fn points_that_are_not_numbers_and_rings_left_empty_should_be_left_out() {
        let text =
            r#"{"type": "MultiLineString", "coordinates": [[[1, 2], ["a", 4]], [["b", 1]]]}"#;

        let shapes = parse(text).expect("parses");

        assert_eq!(kinds(&shapes), [(ShapeKind::Line, vec![1])]);
        assert!(
            parse(r#"{"type": "Point", "coordinates": []}"#)
                .expect("parses")
                .is_empty()
        );
        assert!(parse(r#"{"type": "Circle"}"#).expect("parses").is_empty());
    }

    #[test]
    fn text_that_is_not_json_should_say_so() {
        let why = parse("{").expect_err("refused");

        assert!(why.starts_with("its GeoJSON does not parse: "), "{why}");
    }
}
