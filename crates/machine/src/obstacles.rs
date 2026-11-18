//! Obstacles a machine reports while it runs, through viam-server's world state store
//! service (`rdk:service:world_state_store`): shapes that modules publish for Viam's
//! own 3D view and for planning around, each placed in a frame of the machine.
//!
//! Its messages are written out here rather than generated, since this crate uses
//! two of its calls and nothing else of the service: `ListUUIDs`, which names what the
//! store holds, and `GetTransform`, which gives one thing's place and shape.

use serde::{Deserialize, Serialize};

use crate::MachineError;
use crate::client::Client;
use crate::connector::Connector;
use crate::frames::{Geometry, Placement, WORLD};
use crate::proto::viam::common::v1 as common;

/// The kind of resource a world state store is.
pub(crate) const WORLD_STATE_STORE: &str = "rdk:service:world_state_store";

/// One obstacle the machine reports.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Obstacle {
    /// The world state store that reports it.
    pub service: String,
    /// What the store calls it.
    pub name: String,
    /// The frame it is placed in: [`WORLD`] or a part's.
    pub parent: String,
    /// Where it is in that frame.
    pub placement: Placement,
    /// Its shape, centred relative to its placement. None for a transform with no
    /// shape, which places nothing that can be hit.
    pub geometry: Option<Geometry>,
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
    fn of(service: &str, transform: &common::Transform) -> Self {
        let observed = transform.pose_in_observer_frame.as_ref();
        Self {
            service: service.to_owned(),
            name: transform.reference_frame.clone(),
            parent: observed
                .map(|p| p.reference_frame.clone())
                .filter(|p| !p.is_empty())
                .unwrap_or_else(|| WORLD.to_owned()),
            placement: Placement::of_pose(observed.and_then(|p| p.pose.as_ref())),
            geometry: transform.physical_object.as_ref().and_then(Geometry::of),
        }
    }
}

impl Client {
    /// Everything the world state store called `service` holds now.
    pub async fn reported_obstacles(&self, service: &str) -> Result<Vec<Obstacle>, MachineError> {
        let listed: ListUuidsResponse = self
            .call(
                "/viam.service.worldstatestore.v1.WorldStateStoreService/ListUUIDs",
                ListUuidsRequest {
                    name: service.to_owned(),
                    extra: None,
                },
            )
            .await?;
        let mut obstacles = Vec::with_capacity(listed.uuids.len());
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
                obstacles.push(Obstacle::of(service, &transform));
            }
        }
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frames::Shape;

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
}
