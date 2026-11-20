//! A camera's point clouds through the connector: taken when asked for, made ready
//! to thin off the async threads, and kept for looking back.
//!
//! A cloud is taken only when something asks for one, unlike a picture, which each
//! camera's loop takes on its own: the operator looking at it, or an agent. A cloud
//! can be a hundred times larger than a picture. Each is decoded and put in Z order on a blocking thread,
//! since a camera's cloud can hold a million points. One every
//! [`KEEP_EVERY_NS`](disrupt_engine::cloud::KEEP_EVERY_NS) a camera is also kept,
//! thinned to [`KEPT_POINTS`], within [`CLOUD_MEMORY`](disrupt_engine::cloud::CLOUD_MEMORY),
//! and forgotten when another machine is connected to.

use std::sync::{Arc, PoisonError};
use std::time::Duration;

use disrupt_engine::cloud::{Cloud, KEPT_POINTS};
use tokio::task::JoinSet;

use super::{CAMERA, Connector, component_in, now_ns};
use crate::{MachineError, decode_pcd};

/// How long a camera's cloud may take to arrive. Longer than other calls: the fake
/// camera's 14.7 MB take 2.4 s over Wi-Fi at 50 Mbit/s before viam-server's own time to
/// write them.
const CLOUD_TIMEOUT: Duration = Duration::from_secs(10);

/// A camera's cloud, as taken.
#[derive(Debug, Clone)]
pub struct TakenCloud {
    /// When it was taken, in nanoseconds since 1970 by this computer's clock: halfway
    /// between asking and hearing back, as for pictures.
    pub t_ns: i64,
    /// The whole cloud, ready to thin for a view.
    pub cloud: Arc<Cloud>,
    /// The copy kept to look back at, thinned to [`KEPT_POINTS`], when this cloud was
    /// one to keep; the one to record.
    pub kept: Option<Arc<Cloud>>,
}

impl Connector {
    /// The newest point cloud from the camera called `component`. Not placed among
    /// stops, since looking moves nothing.
    pub fn cloud(
        &self,
        component: &str,
    ) -> impl Future<Output = Result<TakenCloud, MachineError>> + Send + 'static {
        let found = component_in(&self.shared.lock(), component).and_then(|(client, api)| {
            if api == CAMERA {
                Ok(client)
            } else {
                Err(MachineError::InvalidCommand {
                    reason: format!("{component} is a {api}, which has no point cloud"),
                })
            }
        });
        let component = component.to_owned();
        let shared = Arc::clone(&self.shared);
        let generation = shared.lock().generation;
        async move {
            let client = found?.with_timeout(CLOUD_TIMEOUT);
            let asked = now_ns();
            let bytes = client.point_cloud(&component).await?;
            let answered = now_ns();
            let t_ns = asked + (answered - asked) / 2;
            let due = shared
                .clouds
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .due(&component, t_ns);
            let (cloud, kept) = tokio::task::spawn_blocking(move || ready(&bytes, due))
                .await
                .map_err(|_| MachineError::Protocol {
                    what: "a point cloud that could not be read".to_owned(),
                })??;
            // Kept for looking back, unless another was kept meanwhile or the machine
            // changed while it was taken.
            let kept = kept.filter(|kept| {
                let mut clouds = shared.clouds.lock().unwrap_or_else(PoisonError::into_inner);
                let keep = shared.lock().generation == generation && clouds.due(&component, t_ns);
                if keep {
                    clouds.add(&component, t_ns, Arc::clone(kept));
                }
                keep
            });
            Ok(TakenCloud { t_ns, cloud, kept })
        }
    }

    /// The newest cloud `camera` took at or before `at_ns` that is still kept, and
    /// when it took it.
    pub fn cloud_at(&self, camera: &str, at_ns: i64) -> Option<(i64, Arc<Cloud>)> {
        self.shared
            .clouds
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .at(camera, at_ns)
    }

    /// The machine's cameras that say they give point clouds, by name. viam-server
    /// says so of any camera whose driver can make one, so one may still fail to.
    pub fn cloud_cameras(&self) -> impl Future<Output = Vec<String>> + Send + 'static {
        let found = {
            let inner = self.shared.lock();
            inner.client.clone().map(|client| {
                let cameras: Vec<String> = inner
                    .status
                    .resources
                    .iter()
                    .filter(|r| r.api == CAMERA)
                    .map(|r| r.name.clone())
                    .collect();
                (client, cameras)
            })
        };
        async move {
            let Some((client, cameras)) = found else {
                return Vec::new();
            };
            let mut asking = JoinSet::new();
            for camera in cameras {
                let client = client.clone();
                asking.spawn(async move {
                    let gives = client.gives_point_clouds(&camera).await;
                    (camera, gives == Ok(true))
                });
            }
            let mut giving: Vec<String> = asking
                .join_all()
                .await
                .into_iter()
                .filter_map(|(camera, gives)| gives.then_some(camera))
                .collect();
            giving.sort();
            giving
        }
    }
}

/// The cloud in `bytes`, made ready to thin, and the copy to keep of it when `keep`.
fn ready(bytes: &[u8], keep: bool) -> Result<(Arc<Cloud>, Option<Arc<Cloud>>), MachineError> {
    let unreadable = |error: disrupt_engine::cloud::CloudError| MachineError::Protocol {
        what: format!("a point cloud with {error}"),
    };
    let cloud = Cloud::new(decode_pcd(bytes)?).map_err(unreadable)?;
    let kept = if keep {
        Some(Arc::new(
            Cloud::new(cloud.thin(KEPT_POINTS).points).map_err(unreadable)?,
        ))
    } else {
        None
    };
    Ok((Arc::new(cloud), kept))
}
