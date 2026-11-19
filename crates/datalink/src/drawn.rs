//! What programs drew with Viam's visualizer client, as a renderer asks for it to draw
//! the Scene (see `disrupt_draw`).
//!
//! `{"type":"drawings","id":1,"since":41}` is answered with
//! `{"type":"drawings","id":1,"revision":42,"listening":{"state":"on","port":3030},
//! "count":3,"entities":[…]}`: every entity drawn, in the order first drawn (see
//! `disrupt_draw::Entity` for its form), or `entities` null when nothing changed since
//! revision `since`, so a renderer can ask often for little. `listening` says whether
//! programs can draw here: `{"state":"off"}`, `{"state":"on","port"}` or
//! `{"state":"failed","port","problem"}`.
//!
//! `{"type":"drawn_points","id":2,"uuid":"…","points":200000}` is answered with an
//! entity's points as a binary `DCL1` message (see `cloud.rs`), thinned to at most
//! `points` like a camera's, in metres in the entity's own frame, timed when they were
//! drawn. It is answered out of order, since thinning a large cloud takes time.
//!
//! `{"type":"clear_drawings","id":3}` takes everything drawn away, as the operator
//! asks, and is answered `{"type":"drawings_cleared","id":3,"removed":3}`.
//!
//! A recording keeps nothing drawn, so one played back answers with nothing, and
//! refuses to clear.

use serde_json::json;

use crate::protocol::{Link, Reply, View};

/// The answer to a `drawings` request on a connection showing `view`.
pub(crate) fn drawings_reply(id: u32, since: Option<u64>, view: &View, link: &Link) -> Reply {
    let listening = link.drawings.listening();
    let (revision, count, entities) = match view {
        View::Live(_) => {
            let drawings = &link.drawings;
            match drawings.since(since) {
                Some(snapshot) => (
                    snapshot.revision,
                    snapshot.entities.len(),
                    Some(snapshot.entities),
                ),
                None => (drawings.revision(), drawings.count(), None),
            }
        }
        View::Recording(_) => (0, 0, (since != Some(0)).then(Vec::new)),
    };
    Reply::Text(
        json!({
            "type": "drawings",
            "id": id,
            "revision": revision,
            "listening": listening,
            "count": count,
            "entities": entities,
        })
        .to_string(),
    )
}

/// The answer to a `drawn_points` request.
pub(crate) async fn points_reply(
    id: u32,
    uuid: &str,
    points: usize,
    view: &View,
    link: &Link,
) -> Reply {
    let found = match view {
        View::Live(_) => link.drawings.cloud(uuid),
        View::Recording(_) => None,
    };
    let Some((t_ns, cloud)) = found else {
        return error(
            id,
            format!("nothing drawn now has the id {uuid} and points"),
        );
    };
    match crate::cloud::thinned(id, t_ns, cloud, points).await {
        Ok(bytes) => Reply::Binary(bytes),
        Err(message) => error(id, message),
    }
}

/// The answer to a `clear_drawings` request.
pub(crate) fn clear_reply(id: u32, link: &Link) -> Reply {
    let removed = link.drawings.clear();
    Reply::Text(json!({ "type": "drawings_cleared", "id": id, "removed": removed }).to_string())
}

fn error(id: u32, message: String) -> Reply {
    Reply::Text(json!({ "type": "error", "id": id, "message": message }).to_string())
}
