//! Obstacles a machine reports while it runs, through viam-server's world state store
//! service (`rdk:service:world_state_store`): shapes that modules publish for Viam's
//! own 3D view and for planning around, each placed in a frame of the machine.
//!
//! Its messages are written out here rather than generated, since this crate uses
//! two of its calls and nothing else of the service: `ListUUIDs`, which names what the
//! store holds, and `GetTransform`, which gives one thing's place and shape.
//!
//! A plan avoids every obstacle the stores hold (`docs/plan.md`, decisions): each is
//! handed to the motion service as an obstacle of the request's world state, in the
//! frame the store placed it in ([`world_state`]). A store that cannot say what it
//! holds, because it did not answer or viam-server says it has failed, stops the plan
//! ([`Connector::obstacles_to_plan_around`]): a plan shown without its obstacles would
//! look as trustworthy as one with them.

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::MachineError;
use crate::client::Client;
use crate::connector::{Connector, Resource};
use crate::frames::{Geometry, Placement, WORLD};
use crate::health::{Health, PartState};
use crate::proto::viam::common::v1 as common;

/// The kind of resource a world state store is.
pub(crate) const WORLD_STATE_STORE: &str = "rdk:service:world_state_store";

/// One obstacle the machine reports.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Obstacle {
    /// The world state store that reports it.
    pub service: String,
    /// The store's id for it, in hexadecimal: what its changes are known by.
    #[serde(default)]
    pub uuid: String,
    /// What the store calls it.
    pub name: String,
    /// The frame it is placed in: [`WORLD`] or a part's.
    pub parent: String,
    /// Where it is in that frame.
    pub placement: Placement,
    /// Its shape, centred relative to its placement. None for a transform with no
    /// shape, which places nothing that can be hit.
    pub geometry: Option<Geometry>,
    /// The colour the store gave it, red, green and blue bytes, if any.
    #[serde(default)]
    pub colour: Option<[u8; 3]>,
    /// How opaque the store said it is, 0 to 1, if it said.
    #[serde(default)]
    pub opacity: Option<f64>,
    /// Whether the store asked for it to be hidden while still held.
    #[serde(default)]
    pub invisible: bool,
}

/// How a transform's metadata says to show it. Viam gives two forms: its
/// visualizer's `draw` package puts `colors` and `opacities` as base64 bytes
/// (`metadata.colors` is red, green and blue, an opacity a byte), and viam-server's own
/// fake store puts `color` as an object of `r`, `g` and `b` bytes and `opacity` from 0
/// to 1. Both are read; a value of neither form is no colour.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Look {
    pub colour: Option<[u8; 3]>,
    pub opacity: Option<f64>,
    pub invisible: bool,
}

impl Look {
    pub(crate) fn of(metadata: Option<&prost_types::Struct>) -> Self {
        use prost_types::value::Kind;
        let Some(fields) = metadata.map(|m| &m.fields) else {
            return Self::default();
        };
        let kind = |key: &str| fields.get(key).and_then(|v| v.kind.as_ref());
        let base64 = |key: &str| match kind(key) {
            Some(Kind::StringValue(text)) => {
                base64::engine::general_purpose::STANDARD.decode(text).ok()
            }
            _ => None,
        };
        let byte = |value: f64| (0.0..=255.0).contains(&value).then(|| value.round() as u8);
        let drawn_colour =
            base64("colors").and_then(|b| Some([*b.first()?, *b.get(1)?, *b.get(2)?]));
        let fake_colour = match kind("color") {
            Some(Kind::StructValue(c)) => {
                let part = |key: &str| match c.fields.get(key).and_then(|v| v.kind.as_ref()) {
                    Some(Kind::NumberValue(n)) => byte(*n),
                    _ => None,
                };
                (|| Some([part("r")?, part("g")?, part("b")?]))()
            }
            _ => None,
        };
        let drawn_opacity =
            base64("opacities").and_then(|b| b.first().map(|&a| f64::from(a) / 255.0));
        let fake_opacity = match kind("opacity") {
            Some(Kind::NumberValue(n)) if (0.0..=1.0).contains(n) => Some(*n),
            _ => None,
        };
        Self {
            colour: drawn_colour.or(fake_colour),
            opacity: drawn_opacity.or(fake_opacity),
            invisible: matches!(kind("invisible"), Some(Kind::BoolValue(true))),
        }
    }
}

/// An id as text: hexadecimal, so any bytes a store uses can be told apart.
pub(crate) fn uuid_text(uuid: &[u8]) -> String {
    use std::fmt::Write as _;
    uuid.iter()
        .fold(String::with_capacity(uuid.len() * 2), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
}

#[derive(Clone, PartialEq, prost::Message)]
struct ListUuidsRequest {
    #[prost(string, tag = "1")]
    name: String,
    #[prost(message, optional, tag = "99")]
    extra: Option<prost_types::Struct>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct ListUuidsResponse {
    #[prost(bytes = "vec", repeated, tag = "1")]
    uuids: Vec<Vec<u8>>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct GetTransformRequest {
    #[prost(string, tag = "1")]
    name: String,
    #[prost(bytes = "vec", tag = "2")]
    uuid: Vec<u8>,
    #[prost(message, optional, tag = "99")]
    extra: Option<prost_types::Struct>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct GetTransformResponse {
    #[prost(message, optional, tag = "2")]
    transform: Option<common::Transform>,
}

impl Obstacle {
    /// The obstacle `transform` describes, as reported by `service`.
    pub(crate) fn of(service: &str, transform: &common::Transform) -> Self {
        let observed = transform.pose_in_observer_frame.as_ref();
        let look = Look::of(transform.metadata.as_ref());
        Self {
            service: service.to_owned(),
            uuid: uuid_text(&transform.uuid),
            name: transform.reference_frame.clone(),
            parent: observed
                .map(|p| p.reference_frame.clone())
                .filter(|p| !p.is_empty())
                .unwrap_or_else(|| WORLD.to_owned()),
            placement: Placement::of_pose(observed.and_then(|p| p.pose.as_ref())),
            geometry: transform.physical_object.as_ref().and_then(Geometry::of),
            colour: look.colour,
            opacity: look.opacity,
            invisible: look.invisible,
        }
    }
}

impl Obstacle {
    /// Where its shape is in its parent frame, set off `along_z` millimetres along the
    /// shape's own z and turned as the shape: its centre for 0, and a capsule's end
    /// caps for plus and minus half its length less its radius. None with no shape.
    pub fn shape_in_parent(&self, along_z: f64) -> Option<Placement> {
        let geometry = self.geometry.as_ref()?;
        Some(self.placement.then(geometry.center).then(Placement {
            z: along_z,
            ..Placement::ORIGIN
        }))
    }
}

/// An obstacle a store holds, as the store gave it, to be handed to the planner.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Held {
    /// The store that holds it.
    pub store: String,
    /// Its name, frame, place and shape, exactly as the store gave them.
    pub transform: common::Transform,
}

impl Held {
    /// The obstacle, as the Scene shows it.
    pub(crate) fn obstacle(&self) -> Obstacle {
        Obstacle::of(&self.store, &self.transform)
    }
}

/// The world state stores to ask before planning, by name, and those viam-server says
/// have failed, with its reason.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Stores {
    pub ask: Vec<String>,
    pub failed: Vec<(String, String)>,
}

impl Stores {
    /// The stores of a machine with `resources` and `health`: those it lists, and those
    /// its health says have failed, which a machine leaves out of what it lists.
    pub(crate) fn of(resources: &[Resource], health: Option<&Health>) -> Self {
        let mut ask: Vec<String> = resources
            .iter()
            .filter(|r| r.api == WORLD_STATE_STORE)
            .map(|r| r.name.clone())
            .collect();
        let mut failed: Vec<(String, String)> = health
            .into_iter()
            .flat_map(|health| &health.parts)
            .filter(|p| p.name.api == WORLD_STATE_STORE && p.state == PartState::Unhealthy)
            .map(|p| {
                let why = p
                    .error
                    .clone()
                    .unwrap_or_else(|| "no reason given".to_owned());
                (p.name.name.clone(), why)
            })
            .collect();
        ask.sort();
        ask.dedup();
        failed.sort();
        ask.retain(|name| !failed.iter().any(|(f, _)| f == name));
        Self { ask, failed }
    }
}

/// A pose as protobuf JSON: millimetres and an orientation vector in degrees.
fn pose_json(at: Placement) -> Value {
    let (o_x, o_y, o_z, theta) = at.rotation.orientation_vector();
    json!({ "x": at.x, "y": at.y, "z": at.z, "o_x": o_x, "o_y": o_y, "o_z": o_z, "theta": theta })
}

/// A shape as protobuf JSON, its centre at `center` and labelled `label`; `None` for a
/// geometry with no shape.
fn geometry_json(geometry: &common::Geometry, center: Placement, label: &str) -> Option<Value> {
    use common::geometry::GeometryType;
    let base64 = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
    let (kind, shape) = match geometry.geometry_type.as_ref()? {
        GeometryType::Box(b) => {
            let dims = b.dims_mm.clone().unwrap_or_default();
            (
                "box",
                json!({ "dims_mm": { "x": dims.x, "y": dims.y, "z": dims.z } }),
            )
        }
        GeometryType::Sphere(s) => ("sphere", json!({ "radius_mm": s.radius_mm })),
        GeometryType::Capsule(c) => (
            "capsule",
            json!({ "radius_mm": c.radius_mm, "length_mm": c.length_mm }),
        ),
        GeometryType::Mesh(m) => (
            "mesh",
            json!({ "content_type": m.content_type, "mesh": base64(&m.mesh) }),
        ),
        GeometryType::Pointcloud(p) => (
            "pointcloud",
            json!({ "point_cloud": base64(&p.point_cloud) }),
        ),
    };
    let mut value = json!({ "center": pose_json(center), "label": label });
    value[kind] = shape;
    Some(value)
}

/// The world state that hands the planner every obstacle in `held`: each in the frame
/// its store placed it in, its shape where the Scene draws it, the store's place for it
/// and then the shape's own centre. Labels must be unique (viam-server refuses two
/// alike), so each is the store's name and the obstacle's, numbered when that repeats.
/// A transform with no shape places nothing and is left out.
pub(crate) fn world_state(held: &[Held]) -> Value {
    let mut frames: Vec<(String, Vec<Value>)> = Vec::new();
    let mut labels: Vec<String> = Vec::new();
    for item in held {
        let Some(geometry) = &item.transform.physical_object else {
            continue;
        };
        let obstacle = item.obstacle();
        let mut label = format!("{}/{}", item.store, obstacle.name);
        let mut n = 1;
        while labels.contains(&label) {
            n += 1;
            label = format!("{}/{} {n}", item.store, obstacle.name);
        }
        let center = obstacle
            .placement
            .then(Placement::of_pose(geometry.center.as_ref()));
        let Some(value) = geometry_json(geometry, center, &label) else {
            continue;
        };
        labels.push(label);
        match frames
            .iter_mut()
            .find(|(frame, _)| *frame == obstacle.parent)
        {
            Some((_, geometries)) => geometries.push(value),
            None => frames.push((obstacle.parent, vec![value])),
        }
    }
    let obstacles: Vec<Value> = frames
        .into_iter()
        .map(|(frame, geometries)| json!({ "reference_frame": frame, "geometries": geometries }))
        .collect();
    json!({ "obstacles": obstacles })
}

impl Client {
    /// Everything the world state store called `service` holds now, as it gave it.
    pub(crate) async fn store_transforms(
        &self,
        service: &str,
    ) -> Result<Vec<common::Transform>, MachineError> {
        let listed: ListUuidsResponse = self
            .call(
                "/viam.service.worldstatestore.v1.WorldStateStoreService/ListUUIDs",
                ListUuidsRequest {
                    name: service.to_owned(),
                    extra: None,
                },
            )
            .await?;
        let mut transforms = Vec::with_capacity(listed.uuids.len());
        for uuid in listed.uuids {
            let reply: GetTransformResponse = self
                .call(
                    "/viam.service.worldstatestore.v1.WorldStateStoreService/GetTransform",
                    GetTransformRequest {
                        name: service.to_owned(),
                        uuid,
                        extra: None,
                    },
                )
                .await?;
            if let Some(transform) = reply.transform {
                transforms.push(transform);
            }
        }
        Ok(transforms)
    }

    /// The thing with id `uuid` the world state store called `service` holds now, as
    /// it gave it; `None` when it gave nothing.
    pub(crate) async fn store_transform(
        &self,
        service: &str,
        uuid: Vec<u8>,
    ) -> Result<Option<common::Transform>, MachineError> {
        let reply: GetTransformResponse = self
            .call(
                "/viam.service.worldstatestore.v1.WorldStateStoreService/GetTransform",
                GetTransformRequest {
                    name: service.to_owned(),
                    uuid,
                    extra: None,
                },
            )
            .await?;
        Ok(reply.transform)
    }

    /// Everything the world state store called `service` holds now.
    pub async fn reported_obstacles(&self, service: &str) -> Result<Vec<Obstacle>, MachineError> {
        let mut obstacles: Vec<Obstacle> = self
            .store_transforms(service)
            .await?
            .iter()
            .map(|transform| Obstacle::of(service, transform))
            .collect();
        obstacles.sort_by(|a, b| (&a.service, &a.name).cmp(&(&b.service, &b.name)));
        Ok(obstacles)
    }
}

impl Connector {
    /// Everything every world state store on the connected machine holds now. A store
    /// that fails to answer is left out, and the others still answer.
    pub fn reported_obstacles(
        &self,
    ) -> impl Future<Output = Result<Vec<Obstacle>, MachineError>> + Send + 'static {
        let client = self.client();
        let stores: Vec<String> = self
            .status()
            .resources
            .into_iter()
            .filter(|r| r.api == WORLD_STATE_STORE)
            .map(|r| r.name)
            .collect();
        async move {
            let client = client.ok_or(MachineError::NotConnected)?;
            let mut obstacles = Vec::new();
            for store in stores {
                match client.reported_obstacles(&store).await {
                    Ok(found) => obstacles.extend(found),
                    Err(error) => {
                        tracing::debug!(store, %error, "a world state store did not answer")
                    }
                }
            }
            Ok(obstacles)
        }
    }

    /// Everything every world state store on the connected machine holds now, to plan
    /// around. Fails, naming the store, when one does not answer, or viam-server says
    /// one has failed, since what it holds is then unknown.
    pub(crate) fn obstacles_to_plan_around(
        &self,
    ) -> impl Future<Output = Result<Vec<Held>, MachineError>> + Send + 'static {
        let client = self.client();
        let status = self.status();
        let stores = Stores::of(&status.resources, status.health.as_ref());
        async move {
            if let Some((store, why)) = stores.failed.into_iter().next() {
                return Err(MachineError::ObstaclesUnknown {
                    store,
                    reason: format!("has failed: {why}"),
                });
            }
            let client = client.ok_or(MachineError::NotConnected)?;
            let mut held = Vec::new();
            for store in stores.ask {
                match client.store_transforms(&store).await {
                    Ok(found) => held.extend(found.into_iter().map(|transform| Held {
                        store: store.clone(),
                        transform,
                    })),
                    Err(error) => {
                        return Err(MachineError::ObstaclesUnknown {
                            store,
                            reason: format!("did not answer ({error})"),
                        });
                    }
                }
            }
            Ok(held)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ResourceName;
    use crate::frames::{Rotation, Shape};
    use crate::health::PartHealth;

    fn transform(name: &str, parent: &str) -> common::Transform {
        common::Transform {
            reference_frame: name.to_owned(),
            pose_in_observer_frame: Some(common::PoseInFrame {
                reference_frame: parent.to_owned(),
                pose: Some(common::Pose {
                    x: -5000.0,
                    o_z: 1.0,
                    ..Default::default()
                }),
                goal_cloud: None,
            }),
            physical_object: Some(common::Geometry {
                center: None,
                label: String::new(),
                geometry_type: Some(common::geometry::GeometryType::Sphere(common::Sphere {
                    radius_mm: 500.0,
                })),
            }),
            uuid: Vec::new(),
            metadata: None,
        }
    }

    #[test]
    fn obstacle_should_keep_its_place_and_shape() {
        let obstacle = Obstacle::of("world", &transform("static-sphere", "world"));

        assert_eq!(obstacle.name, "static-sphere");
        assert_eq!(obstacle.placement.x, -5000.0);
        assert_eq!(
            obstacle.geometry.map(|g| g.shape),
            Some(Shape::Sphere { radius: 500.0 })
        );
    }

    #[test]
    fn obstacle_with_no_observer_should_be_placed_in_the_world() {
        let obstacle = Obstacle::of("world", &transform("box", ""));

        assert_eq!(obstacle.parent, WORLD);
    }

    #[test]
    fn obstacle_should_say_which_store_reports_it() {
        let obstacle = Obstacle::of("shelf-scanner", &transform("box", "cam1"));

        assert_eq!(
            (obstacle.service.as_str(), obstacle.parent.as_str()),
            ("shelf-scanner", "cam1")
        );
    }

    fn held(store: &str, name: &str, parent: &str) -> Held {
        let mut transform = transform(name, parent);
        transform.pose_in_observer_frame = Some(common::PoseInFrame {
            reference_frame: parent.to_owned(),
            // Turned a quarter about z.
            pose: Some(common::Pose {
                x: 100.0,
                y: 200.0,
                z: 300.0,
                o_z: 1.0,
                theta: 90.0,
                ..Default::default()
            }),
            goal_cloud: None,
        });
        if let Some(geometry) = &mut transform.physical_object {
            geometry.center = Some(common::Pose {
                x: 50.0,
                o_z: 1.0,
                ..Default::default()
            });
        }
        Held {
            store: store.to_owned(),
            transform,
        }
    }

    fn near(value: &Value, expected: f64) -> bool {
        value.as_f64().is_some_and(|v| (v - expected).abs() < 1e-9)
    }

    #[test]
    fn world_state_should_put_an_obstacle_in_its_stores_frame() {
        let state = world_state(&[held("seen", "wall", "table")]);

        let frames = state["obstacles"].as_array().unwrap();
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0]["reference_frame"], "table");
    }

    #[test]
    fn world_state_should_centre_the_shape_by_its_place_then_its_own_centre() {
        let state = world_state(&[held("seen", "wall", "table")]);

        // 50 mm along the obstacle's x, which a quarter turn about z makes the table's y.
        let center = &state["obstacles"][0]["geometries"][0]["center"];
        assert!(near(&center["x"], 100.0), "{center}");
        assert!(near(&center["y"], 250.0), "{center}");
        assert!(near(&center["z"], 300.0), "{center}");
        assert!(near(&center["o_z"], 1.0), "{center}");
        assert!(near(&center["theta"], 90.0), "{center}");
    }

    #[test]
    fn world_state_should_give_the_shape_in_protobuf_json() {
        let state = world_state(&[held("seen", "ball", "world")]);

        let geometry = &state["obstacles"][0]["geometries"][0];
        assert!(near(&geometry["sphere"]["radius_mm"], 500.0), "{geometry}");
        assert_eq!(geometry["label"], "seen/ball");
    }

    #[test]
    fn world_state_should_label_every_obstacle_differently() {
        let state = world_state(&[
            held("seen", "box", "world"),
            held("seen", "box", "world"),
            held("other", "box", "world"),
        ]);

        let labels: Vec<&str> = state["obstacles"][0]["geometries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| g["label"].as_str().unwrap())
            .collect();
        assert_eq!(labels, ["seen/box", "seen/box 2", "other/box"]);
    }

    #[test]
    fn world_state_should_leave_out_a_transform_with_no_shape() {
        let mut empty = held("seen", "mark", "world");
        empty.transform.physical_object = None;

        let state = world_state(&[empty]);

        assert_eq!(state["obstacles"], json!([]));
    }

    #[test]
    fn world_state_should_hand_a_mesh_over_as_it_came() {
        let mut scan = held("seen", "scan", "world");
        if let Some(geometry) = &mut scan.transform.physical_object {
            geometry.geometry_type = Some(common::geometry::GeometryType::Mesh(common::Mesh {
                content_type: "ply".to_owned(),
                mesh: b"ply".to_vec(),
                original_file_source_path_diagnostic: None,
            }));
        }

        let state = world_state(&[scan]);

        let mesh = &state["obstacles"][0]["geometries"][0]["mesh"];
        assert_eq!(mesh["content_type"], "ply");
        assert_eq!(mesh["mesh"], "cGx5");
    }

    fn resource(api: &str, name: &str) -> Resource {
        Resource {
            api: api.to_owned(),
            name: name.to_owned(),
            plotted: false,
            problem: None,
            model: None,
        }
    }

    fn part(name: &str, state: PartState, error: Option<&str>) -> PartHealth {
        PartHealth {
            name: ResourceName {
                api: WORLD_STATE_STORE.to_owned(),
                name: name.to_owned(),
            },
            state,
            error: error.map(str::to_owned),
            since_ns: None,
        }
    }

    #[test]
    fn stores_should_ask_every_world_state_store_listed() {
        let stores = Stores::of(
            &[
                resource(WORLD_STATE_STORE, "seen"),
                resource("rdk:component:arm", "arm1"),
            ],
            None,
        );

        assert_eq!(stores.ask, ["seen"]);
        assert!(stores.failed.is_empty());
    }

    #[test]
    fn stores_should_name_a_store_viam_server_says_has_failed_with_its_reason() {
        let health = Health {
            starting: false,
            parts: vec![
                part("broken", PartState::Unhealthy, Some("bad shape")),
                part("seen", PartState::Ready, None),
            ],
            modules: Vec::new(),
        };

        let stores = Stores::of(&[resource(WORLD_STATE_STORE, "seen")], Some(&health));

        assert_eq!(stores.ask, ["seen"]);
        assert_eq!(
            stores.failed,
            [("broken".to_owned(), "bad shape".to_owned())]
        );
    }

    #[test]
    fn stores_should_not_ask_a_listed_store_that_has_failed_since() {
        let health = Health {
            starting: false,
            parts: vec![part("seen", PartState::Unhealthy, None)],
            modules: Vec::new(),
        };

        let stores = Stores::of(&[resource(WORLD_STATE_STORE, "seen")], Some(&health));

        assert!(stores.ask.is_empty());
        assert_eq!(
            stores.failed,
            [("seen".to_owned(), "no reason given".to_owned())]
        );
    }

    fn metadata(fields: &[(&str, prost_types::value::Kind)]) -> prost_types::Struct {
        prost_types::Struct {
            fields: fields
                .iter()
                .map(|(k, v)| {
                    (
                        (*k).to_owned(),
                        prost_types::Value {
                            kind: Some(v.clone()),
                        },
                    )
                })
                .collect(),
        }
    }

    #[test]
    fn look_should_read_the_colour_and_opacity_viam_servers_fake_store_gives() {
        use prost_types::value::Kind;
        let colour = metadata(&[
            ("r", Kind::NumberValue(255.0)),
            ("g", Kind::NumberValue(0.0)),
            ("b", Kind::NumberValue(128.0)),
        ]);
        let given = metadata(&[
            ("color", Kind::StructValue(colour)),
            ("opacity", Kind::NumberValue(0.5)),
        ]);

        let look = Look::of(Some(&given));

        assert_eq!(
            (look.colour, look.opacity),
            (Some([255, 0, 128]), Some(0.5))
        );
    }

    #[test]
    fn look_should_read_the_colours_and_opacities_viams_draw_package_gives() {
        use prost_types::value::Kind;
        // [255, 0, 0] and [128], in base64.
        let given = metadata(&[
            ("colors", Kind::StringValue("/wAA".to_owned())),
            ("opacities", Kind::StringValue("gA==".to_owned())),
            ("invisible", Kind::BoolValue(true)),
        ]);

        let look = Look::of(Some(&given));

        assert_eq!(look.colour, Some([255, 0, 0]));
        assert_eq!(look.opacity, Some(128.0 / 255.0));
        assert!(look.invisible);
    }

    #[test]
    fn look_should_give_no_colour_for_values_out_of_range() {
        use prost_types::value::Kind;
        let colour = metadata(&[
            ("r", Kind::NumberValue(300.0)),
            ("g", Kind::NumberValue(0.0)),
            ("b", Kind::NumberValue(0.0)),
        ]);
        let given = metadata(&[
            ("color", Kind::StructValue(colour)),
            ("opacity", Kind::NumberValue(2.0)),
            ("colors", Kind::StringValue("%%".to_owned())),
        ]);

        assert_eq!(Look::of(Some(&given)), Look::default());
    }

    #[test]
    fn shape_in_parent_should_set_off_along_the_shapes_own_z() {
        let mut ball = Obstacle::of("seen", &held("seen", "ball", "world").transform);
        // A quarter turn about x makes the shape's z the parent's -y.
        if let Some(g) = &mut ball.geometry {
            g.center.rotation = Rotation::from_axis_angle(1.0, 0.0, 0.0, 90.0);
        }

        let at = ball.shape_in_parent(10.0).expect("a shape");

        // 10 along the shape's z is 10 along the centre's -y, turned to the parent's x;
        // the centre is 50 along the place's x, turned to the parent's y.
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        assert!(
            near(at.x, 110.0) && near(at.y, 250.0) && near(at.z, 300.0),
            "{at:?}"
        );
    }

    #[test]
    fn obstacle_should_be_known_by_its_id_in_hexadecimal() {
        let mut t = transform("ball", "world");
        t.uuid = vec![0x0f, 0xa0, b'a'];

        assert_eq!(Obstacle::of("seen", &t).uuid, "0fa061");
    }

    #[test]
    fn pose_json_should_turn_back_into_the_same_placement() {
        let at = Placement {
            x: 1.0,
            y: 2.0,
            z: 3.0,
            rotation: Rotation::from_orientation_vector(0.3, -0.4, 0.5, 25.0),
        };

        let json = pose_json(at);
        let back = Placement::of_pose(Some(&common::Pose {
            x: json["x"].as_f64().unwrap(),
            y: json["y"].as_f64().unwrap(),
            z: json["z"].as_f64().unwrap(),
            o_x: json["o_x"].as_f64().unwrap(),
            o_y: json["o_y"].as_f64().unwrap(),
            o_z: json["o_z"].as_f64().unwrap(),
            theta: json["theta"].as_f64().unwrap(),
        }));

        let r = (back.rotation, at.rotation);
        let dot = r.0.w * r.1.w + r.0.x * r.1.x + r.0.y * r.1.y + r.0.z * r.1.z;
        assert!((dot.abs() - 1.0).abs() < 1e-9, "{back:?} is not {at:?}");
        assert_eq!((back.x, back.y, back.z), (1.0, 2.0, 3.0));
    }
}
