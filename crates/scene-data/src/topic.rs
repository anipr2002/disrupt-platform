//! One topic the 3D panel draws: what kind of message it carries, by its schema name,
//! and what it draws now, holding markers and entities across messages.

use disrupt_decode::Value;

use crate::points::ColourBy;
use crate::points::PointOptions;
use crate::{
    Drawing, Entities, Markers, SceneError, compressed_point_cloud, foxglove_grid,
    foxglove_laser_scan, foxglove_point_cloud, foxglove_pose, foxglove_poses, laser_scan,
    occupancy_grid, path, point_cloud2, pose_array, pose_stamped,
};

/// The messages drawn so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// `sensor_msgs/LaserScan`.
    LaserScan,
    /// `foxglove.LaserScan`.
    FoxgloveLaserScan,
    /// `sensor_msgs/PointCloud2`.
    PointCloud2,
    /// `foxglove.PointCloud`.
    FoxglovePointCloud,
    /// `foxglove.CompressedPointCloud`.
    CompressedPointCloud,
    /// `visualization_msgs/Marker`.
    Marker,
    /// `visualization_msgs/MarkerArray`.
    MarkerArray,
    /// `foxglove.SceneUpdate`.
    SceneUpdate,
    /// `nav_msgs/OccupancyGrid`.
    OccupancyGrid,
    /// `foxglove.Grid`.
    FoxgloveGrid,
    /// `nav_msgs/Path`.
    Path,
    /// `geometry_msgs/PoseStamped`.
    PoseStamped,
    /// `geometry_msgs/PoseArray`.
    PoseArray,
    /// `foxglove.PoseInFrame`.
    FoxglovePose,
    /// `foxglove.PosesInFrame`.
    FoxglovePoses,
}

impl Kind {
    /// The kind of message a schema names, in any of the ways sources name it:
    /// `sensor_msgs/LaserScan` (ROS 1), `sensor_msgs/msg/LaserScan` (ROS 2),
    /// `foxglove.PointCloud` (protobuf, JSON, FlatBuffers), `foxglove_msgs/msg/PointCloud`
    /// (ROS 2) and `foxglove::PointCloud` (OMG IDL).
    pub fn of(schema_name: &str) -> Option<Self> {
        let name = schema_name.replace("::", "/").replace("/msg/", "/");
        let foxglove = ["foxglove.", "foxglove/", "foxglove_msgs/"]
            .iter()
            .find_map(|prefix| name.strip_prefix(prefix));
        Some(match (foxglove, name.as_str()) {
            (Some("LaserScan"), _) => Kind::FoxgloveLaserScan,
            (Some("PointCloud"), _) => Kind::FoxglovePointCloud,
            (Some("CompressedPointCloud"), _) => Kind::CompressedPointCloud,
            (Some("SceneUpdate"), _) => Kind::SceneUpdate,
            (Some("Grid"), _) => Kind::FoxgloveGrid,
            (Some("PoseInFrame"), _) => Kind::FoxglovePose,
            (Some("PosesInFrame"), _) => Kind::FoxglovePoses,
            (_, "nav_msgs/OccupancyGrid") => Kind::OccupancyGrid,
            (_, "nav_msgs/Path") => Kind::Path,
            (_, "geometry_msgs/PoseStamped") => Kind::PoseStamped,
            (_, "geometry_msgs/PoseArray") => Kind::PoseArray,
            (_, "sensor_msgs/LaserScan") => Kind::LaserScan,
            (_, "sensor_msgs/PointCloud2") => Kind::PointCloud2,
            (_, "visualization_msgs/Marker") => Kind::Marker,
            (_, "visualization_msgs/MarkerArray") => Kind::MarkerArray,
            _ => return None,
        })
    }
}

/// One topic: its kind, and what it holds.
#[derive(Debug, Clone)]
pub struct Topic {
    kind: Kind,
    markers: Markers,
    entities: Entities,
    latest: Option<Drawing>,
}

impl Topic {
    /// A topic carrying messages of `kind`.
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            markers: Markers::new(),
            entities: Entities::new(),
            latest: None,
        }
    }

    /// A topic whose messages a schema of this name describes.
    pub fn for_schema(schema_name: &str) -> Result<Self, SceneError> {
        Kind::of(schema_name)
            .map(Self::new)
            .ok_or_else(|| SceneError::Unsupported(schema_name.to_string()))
    }

    /// What it carries.
    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// Takes a message received at `received_ns`. A scan or cloud replaces the last;
    /// markers and entities change what is held. Gives the problems with it.
    pub fn add(
        &mut self,
        message: &Value,
        received_ns: i64,
        options: &PointOptions,
    ) -> Result<Vec<String>, SceneError> {
        let drawn = match self.kind {
            Kind::Marker => return self.markers.add_marker(message, received_ns),
            Kind::MarkerArray => return self.markers.add_array(message, received_ns),
            Kind::SceneUpdate => return self.entities.add_update(message, received_ns),
            Kind::LaserScan => laser_scan(message, options)?,
            Kind::FoxgloveLaserScan => foxglove_laser_scan(message, options)?,
            Kind::PointCloud2 => point_cloud2(message, options)?,
            Kind::FoxglovePointCloud => foxglove_point_cloud(message, options)?,
            Kind::CompressedPointCloud => compressed_point_cloud(message, options)?,
            Kind::OccupancyGrid => occupancy_grid(message)?,
            Kind::FoxgloveGrid => foxglove_grid(message, grid_field(options))?,
            Kind::Path => path(message)?,
            Kind::PoseStamped => pose_stamped(message)?,
            Kind::PoseArray => pose_array(message)?,
            Kind::FoxglovePose => foxglove_pose(message)?,
            Kind::FoxglovePoses => foxglove_poses(message)?,
        };
        let problems = drawn.problems.clone();
        self.latest = Some(drawn);
        Ok(problems)
    }

    /// What the topic draws at `now_ns`, with no more than `budget` points in any one
    /// marker's points.
    pub fn drawing(&self, now_ns: i64, budget: usize) -> Drawing {
        match self.kind {
            Kind::Marker | Kind::MarkerArray => self.markers.drawing(now_ns, budget),
            Kind::SceneUpdate => self.entities.drawing(now_ns),
            _ => self.latest.clone().unwrap_or_default(),
        }
    }

    /// Forgets everything held, as when playback jumps.
    pub fn clear(&mut self) {
        self.markers.clear();
        self.entities.clear();
        self.latest = None;
    }
}

/// The field a grid is coloured by: the one a value colour mode names, else its first.
pub fn grid_field(options: &PointOptions) -> &str {
    match &options.colour {
        ColourBy::Value(field) => field,
        _ => "",
    }
}
