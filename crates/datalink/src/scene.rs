//! The machine's frame system, as a renderer asks for it to draw the scene.
//!
//! `{"type":"frames","id":1}` is answered with
//! `{"type":"frames","id":1,"revision":3,"system":{"frames":[…]}}`: the frame system the
//! machine connection last read (see `disrupt_machine::FrameSystem` for its form), and
//! its revision, which the `machine` reply also carries, so a renderer asks again only
//! when it changes. `system` and `revision` are null until the frame system has been
//! read, and for a recording that keeps none. A recording played back gives the last
//! frame system the machine had while it was recorded, as revision 0.
//!
//! `{"type":"obstacles","id":2,"since":41}` is answered with
//! `{"type":"obstacles","id":2,"revision":42,"obstacles":[{"service","uuid","name","parent","placement","geometry","colour","opacity","invisible"}],"stores":[{"store","state","since_ns",…}]}`:
//! what every world state store on the machine holds, each placed in a frame (see
//! `disrupt_machine::Obstacle`), as the machine connection follows it, and how each
//! store is followed (`disrupt_machine::StoreState`: `streaming`, `polling` with
//! `why`, `silent` or `failed` with `reason`). `obstacles` is null when nothing
//! changed since revision `since`, so a renderer can ask often for little. A recording
//! played back answers as of a moment, `"at_ns"` (a decimal string; absent means its
//! end): what the stores held then, rebuilt from every change recorded up to it, with
//! `revision` the number of changes by then. A recording made before the stores were
//! kept answers with none.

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

/// The answer to an `obstacles` request on a connection showing `view`.
pub(crate) fn obstacles_reply(
    id: u32,
    since: Option<u64>,
    at_ns: Option<&str>,
    view: &View,
    connector: &Connector,
) -> Reply {
    let (revision, obstacles, stores) = match view {
        View::Live(_) => {
            let visuals = connector.visuals();
            if since == Some(visuals.revision()) {
                let now = visuals.stores();
                (now.0, None, now.1)
            } else {
                let now = visuals.now();
                (now.revision, Some(now.obstacles), now.stores)
            }
        }
        View::Recording(replay) => {
            let at_ns = match at_ns {
                None => replay.span().map_or(0, |(_, end)| end),
                Some(raw) => match raw.parse() {
                    Ok(at_ns) => at_ns,
                    Err(_) => {
                        return Reply::Text(
                            json!({ "type": "error", "id": id, "message": "at_ns must be an integer in a string" })
                                .to_string(),
                        );
                    }
                },
            };
            let then = replay.world_state().at(at_ns);
            let changed = since != Some(then.revision);
            (
                then.revision,
                changed.then_some(then.obstacles),
                then.stores,
            )
        }
    };
    Reply::Text(
        json!({
            "type": "obstacles",
            "id": id,
            "revision": revision,
            "obstacles": obstacles,
            "stores": stores,
        })
        .to_string(),
    )
}
