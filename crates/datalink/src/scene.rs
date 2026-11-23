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
//! `{"type":"path","id":5,"signals":[3,4,5],"t0_ns":"…","t1_ns":"…","points":600}` is
//! answered with `{"type":"path","id":5,"points":[{"t_ns":"…","values":[x,y,theta]}]}`:
//! where the signals went together over the window, at most about `points` moments
//! (16,384 at most, 8 signals at most), each the first signal's newest sample in its
//! stretch of the window with the others' values then, a gap as `null` (see
//! `disrupt_engine::Engine::path`). It is how a rover's path is drawn behind it, and
//! answers from a recording played back as from the live engine.
//!
//! `{"type":"place_base","id":6,"base":"rover","source":"odometry"}` says what places a
//! base in the scene: a movement sensor or SLAM service by name, `"source":null` for
//! nothing, or `"automatic":true` for the app's own choice (see
//! `disrupt_machine::Connector::place_base`). It is answered with
//! `{"type":"placed_base","id":6}`, and the frame system's revision changes once the
//! frames have been placed again. A recording played back refuses it. The `machine`
//! reply's `frames` says what places each base and why (`bases`, each `{"base",
//! "source","how"}` with `how` one of `chosen`, `configuration`, `mounted`, `only` and
//! `none`) and what could (`sources`).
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

use std::sync::Arc;

use disrupt_engine::{Engine, SignalId};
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

/// The answer to a `path` request, from `engine`, the live one or a recording's.
pub(crate) async fn path_reply(
    id: u32,
    engine: &Arc<Engine>,
    signals: Vec<u32>,
    t0_ns: &str,
    t1_ns: &str,
    points: usize,
) -> Reply {
    let (Ok(t0_ns), Ok(t1_ns)) = (t0_ns.parse::<i64>(), t1_ns.parse::<i64>()) else {
        return crate::protocol::error(Some(id), "t0_ns and t1_ns must be integers in strings");
    };
    let signals: Vec<SignalId> = signals.into_iter().map(SignalId).collect();
    // A long window scans every sample of the first signal in it; keep it off the
    // async threads, as a reading is.
    let engine = Arc::clone(engine);
    let found =
        tokio::task::spawn_blocking(move || engine.path(&signals, t0_ns, t1_ns, points)).await;
    match found {
        Ok(Ok(path)) => {
            let points: Vec<serde_json::Value> = path
                .into_iter()
                .map(|point| {
                    json!({
                        "t_ns": point.t_ns.to_string(),
                        // JSON has no NaN: a gap is null.
                        "values": point
                            .values
                            .iter()
                            .map(|v| if v.is_finite() { Some(*v) } else { None })
                            .collect::<Vec<_>>(),
                    })
                })
                .collect();
            Reply::Text(json!({ "type": "path", "id": id, "points": points }).to_string())
        }
        Ok(Err(e)) => crate::protocol::error(Some(id), e.to_string()),
        Err(_) => crate::protocol::error(Some(id), "path task failed"),
    }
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
