//! The machine's frame system, as a renderer asks for it to draw the scene.
//!
//! `{"type":"frames","id":1}` is answered with
//! `{"type":"frames","id":1,"revision":3,"system":{"frames":[…]}}`: the frame system the
//! machine connection last read (see `disrupt_machine::FrameSystem` for its form), and
//! its revision, which the `machine` reply also carries, so a renderer asks again only
//! when it changes. `system` and `revision` are null until the frame system has been
//! read, and for a recording that keeps none. A recording played back gives the last
//! frame system the machine had while it was recorded, as revision 0.

use disrupt_machine::Connector;
use serde_json::json;

use crate::protocol::{Reply, View};

/// The answer to a `frames` request on a connection showing `view`.
pub(crate) fn frames_reply(id: u32, view: &View, connector: &Connector) -> Reply {
    let found = match view {
        View::Live(_) => connector.frame_system(),
        View::Recording(replay) => replay
            .frame_system()
            .map(|system| (0, std::sync::Arc::new(system.clone()))),
    };
    let (revision, system) = match found {
        Some((revision, system)) => (Some(revision), Some(system)),
        None => (None, None),
    };
    Reply::Text(
        json!({
            "type": "frames",
            "id": id,
            "revision": revision,
            "system": system.as_deref(),
        })
        .to_string(),
    )
}
