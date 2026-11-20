//! What programs drew with Viam's visualizer client, as a renderer asks for it to draw
//! the Scene (see `disrupt_draw`).
//!
//! `{"type":"drawings","id":1,"since":41}` is answered with
//! `{"type":"drawings","id":1,"revision":42,"listening":{"state":"on","port":3030},
//! "count":3,"entities":[…],"cleared_ns":null}`: every entity drawn, in the order first
//! drawn (see `disrupt_draw::Entity` for its form), or `entities` null when nothing
//! changed since revision `since`, so a renderer can ask often for little. `listening`
//! says whether programs can draw here: `{"state":"off"}`, `{"state":"on","port"}` or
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
//! A recording played back answers both questions as of a moment, `"at_ns"` (a decimal
//! string; absent means the recording's end): what was drawn then, rebuilt from every
//! change recorded up to it, with `revision` the number of changes by then, so the same
//! revision is the same drawings; `cleared_ns` when the operator last cleared
//! everything by then, or null; and a thing's points as they were then, thinned when
//! recorded as a camera's kept clouds are. A recording refuses to clear.

use std::sync::Arc;

use disrupt_recorder::Replay;
use serde_json::json;

use crate::protocol::{Link, Reply, View};

/// The answer to a `drawings` request on a connection showing `view`.
pub(crate) fn drawings_reply(
    id: u32,
    since: Option<u64>,
    at_ns: Option<&str>,
    view: &View,
    link: &Link,
) -> Reply {
    let listening = link.drawings.listening();
    let (revision, count, entities, cleared_ns) = match view {
        View::Live(_) => {
            let drawings = &link.drawings;
            match drawings.since(since) {
                Some(snapshot) => (
                    snapshot.revision,
                    snapshot.entities.len(),
                    Some(snapshot.entities),
                    None,
                ),
                None => (drawings.revision(), drawings.count(), None, None),
            }
        }
        View::Recording(replay) => {
            let Some(at_ns) = moment(replay, at_ns) else {
                return error(id, "at_ns must be an integer in a string".to_owned());
            };
            let then = replay.drawn().at(at_ns);
            let count = then.entities.len();
            let entities = (since != Some(then.revision)).then_some(then.entities);
            (then.revision, count, entities, then.cleared_ns)
        }
    };
    Reply::Text(
        json!({
            "type": "drawings",
            "id": id,
            "revision": revision,
            "listening": listening,
            "count": count,
            "entities": entities,
            "cleared_ns": cleared_ns.map(|t| t.to_string()),
        })
        .to_string(),
    )
}

/// `at_ns` read, or the end of `replay` when absent; `None` when it is not a number.
fn moment(replay: &Replay, at_ns: Option<&str>) -> Option<i64> {
    match at_ns {
        None => Some(replay.span().map_or(0, |(_, end)| end)),
        Some(raw) => raw.parse().ok(),
    }
}

/// The answer to a `drawn_points` request.
pub(crate) async fn points_reply(
    id: u32,
    uuid: &str,
    points: usize,
    at_ns: Option<String>,
    view: &View,
    link: &Link,
) -> Reply {
    let found = match view {
        View::Live(_) => link.drawings.cloud(uuid),
        View::Recording(replay) => match recorded_points(Arc::clone(replay), uuid, at_ns).await {
            Ok(found) => found,
            Err(message) => return error(id, message),
        },
    };
    let Some((t_ns, cloud)) = found else {
        let when = match view {
            View::Live(_) => "now",
            View::Recording(_) => "then",
        };
        return error(
            id,
            format!("nothing drawn {when} has the id {uuid} and points"),
        );
    };
    match crate::cloud::thinned(id, t_ns, cloud, points).await {
        Ok(bytes) => Reply::Binary(bytes),
        Err(message) => error(id, message),
    }
}

/// The points `uuid` had at `at_ns` in a recording, read from its file.
async fn recorded_points(
    replay: Arc<Replay>,
    uuid: &str,
    at_ns: Option<String>,
) -> Result<Option<(i64, Arc<disrupt_engine::cloud::Cloud>)>, String> {
    let at_ns = moment(&replay, at_ns.as_deref())
        .ok_or_else(|| "at_ns must be an integer in a string".to_owned())?;
    let uuid = uuid.to_owned();
    let found = tokio::task::spawn_blocking(move || replay.drawn_cloud(&uuid, at_ns))
        .await
        .map_err(|_| "reading the drawn points failed".to_owned())?
        .map_err(|e| e.to_string())?;
    Ok(found.map(|f| (f.t_ns, Arc::new(f.cloud))))
}

/// The answer to a `clear_drawings` request.
pub(crate) fn clear_reply(id: u32, link: &Link) -> Reply {
    let removed = link.drawings.clear();
    Reply::Text(json!({ "type": "drawings_cleared", "id": id, "removed": removed }).to_string())
}

fn error(id: u32, message: String) -> Reply {
    Reply::Text(json!({ "type": "error", "id": id, "message": message }).to_string())
}
