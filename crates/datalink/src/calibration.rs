//! Calibrating a camera: finding a checkerboard in its pictures, solving for its lens,
//! placing it, and what it says of its lens now. The work is `disrupt_calibration`'s;
//! this module carries it over the link, and runs the arithmetic off async threads.
//!
//! | Client sends | Server replies |
//! |---|---|
//! | `{"type":"board","id":1,"camera":"cam","board":{"columns":9,"rows":6,"square_mm":25},"after_ns":"…"}` | text: `{"type":"board","id":1,"t_ns":"…","width_px":640,"height_px":480,"corners":[[u,v]…],"found_ms":3.1}` for the camera's newest picture, newer than `after_ns` when that is given; `corners` is null when not every corner is in it. The picture itself is the `image` at `t_ns` |
//! | `{"type":"calibrate","id":2,"board":{…},"width_px":640,"height_px":480,"pictures":[[[u,v]…]…]}` | text: `{"type":"calibration","id":2,"intrinsics":{"width_px","height_px","fx","fy","ppx","ppy"},"distortion":{"rk1","rk2","rk3","tp1","tp2"},"spread":{…the nine, one standard deviation each},"error_px","pictures":[{"error_px","worst_px"}],"solve_ms"}` |
//! | `{"type":"place_camera","id":3,"board":{…},"intrinsics":{…},"distortion":{…},"sightings":[{"corners":[[u,v]…],"board_in_parent":{"x","y","z","rotation":{"w","x","y","z"}}}]}` | text: `{"type":"camera_placed","id":3,"camera_in_parent":{"x","y","z","rotation":{…}},"error_px","pictures":[{"error_px","worst_px","apart_mm","apart_deg"}],"solve_ms"}` |
//! | `{"type":"camera_lens","id":4,"camera":"cam"}` | text: `{"type":"camera_lens","id":4,"intrinsics":{…}|null,"distortion":{…}|null,"distortion_model":"brown_conrady"|null}`, what viam-server's `GetProperties` says |
//!
//! Lengths are in millimetres and pixels have their centres at whole numbers. Corners
//! are listed row by row from the board's origin, the inner corner beside a dark corner
//! square (see `disrupt_calibration::board`). A recording played back cannot be
//! calibrated from: its pictures are kept, but its machine cannot be changed.

use std::time::Instant;

use disrupt_calibration::{
    Board, Calibration, CalibrationError, Distortion, Intrinsics, Placement, Sighting,
};
use disrupt_machine::{CameraLens, Connector, KeptPicture, MachineError};
use nalgebra::{Isometry3, Quaternion, Translation3, UnitQuaternion};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::protocol::Reply;

/// A checkerboard, as a request describes it.
#[derive(Debug, Clone, Copy, Deserialize)]
pub(crate) struct WireBoard {
    columns: u32,
    rows: u32,
    #[serde(default = "default_square")]
    square_mm: f64,
}

fn default_square() -> f64 {
    25.0
}

impl WireBoard {
    fn board(&self) -> Result<Board, CalibrationError> {
        Board::new(self.columns, self.rows, self.square_mm)
    }
}

/// Intrinsics, named as Viam's `intrinsic_parameters`.
#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq)]
pub(crate) struct WireIntrinsics {
    width_px: u32,
    height_px: u32,
    fx: f64,
    fy: f64,
    ppx: f64,
    ppy: f64,
}

impl From<Intrinsics> for WireIntrinsics {
    fn from(i: Intrinsics) -> Self {
        Self {
            width_px: i.width_px,
            height_px: i.height_px,
            fx: i.fx,
            fy: i.fy,
            ppx: i.ppx,
            ppy: i.ppy,
        }
    }
}

impl From<WireIntrinsics> for Intrinsics {
    fn from(i: WireIntrinsics) -> Self {
        Self {
            width_px: i.width_px,
            height_px: i.height_px,
            fx: i.fx,
            fy: i.fy,
            ppx: i.ppx,
            ppy: i.ppy,
        }
    }
}

/// Distortion, named as Viam's `distortion_parameters`; a term left out is zero.
#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, PartialEq)]
pub(crate) struct WireDistortion {
    #[serde(default)]
    rk1: f64,
    #[serde(default)]
    rk2: f64,
    #[serde(default)]
    rk3: f64,
    #[serde(default)]
    tp1: f64,
    #[serde(default)]
    tp2: f64,
}

impl From<Distortion> for WireDistortion {
    fn from(d: Distortion) -> Self {
        Self {
            rk1: d.rk1,
            rk2: d.rk2,
            rk3: d.rk3,
            tp1: d.tp1,
            tp2: d.tp2,
        }
    }
}

impl From<WireDistortion> for Distortion {
    fn from(d: WireDistortion) -> Self {
        Self {
            rk1: d.rk1,
            rk2: d.rk2,
            rk3: d.rk3,
            tp1: d.tp1,
            tp2: d.tp2,
        }
    }
}

/// A turn as a quaternion, as the Scene writes one.
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
struct WireRotation {
    w: f64,
    x: f64,
    y: f64,
    z: f64,
}

/// A placement in millimetres, as the Scene writes one.
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
pub(crate) struct WirePlacement {
    x: f64,
    y: f64,
    z: f64,
    rotation: WireRotation,
}

impl From<WirePlacement> for Isometry3<f64> {
    fn from(p: WirePlacement) -> Self {
        let r = p.rotation;
        Isometry3::from_parts(
            Translation3::new(p.x, p.y, p.z),
            UnitQuaternion::from_quaternion(Quaternion::new(r.w, r.x, r.y, r.z)),
        )
    }
}

impl From<Isometry3<f64>> for WirePlacement {
    fn from(p: Isometry3<f64>) -> Self {
        let t = p.translation.vector;
        let q = p.rotation;
        Self {
            x: t.x,
            y: t.y,
            z: t.z,
            rotation: WireRotation {
                w: q.w,
                x: q.i,
                y: q.j,
                z: q.k,
            },
        }
    }
}

/// One picture of a board at a known place.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireSighting {
    corners: Vec<[f64; 2]>,
    board_in_parent: WirePlacement,
}

fn error(id: u32, message: impl std::fmt::Display) -> Reply {
    Reply::Text(json!({ "type": "error", "id": id, "message": message.to_string() }).to_string())
}

/// The `board` reply: where the board's corners are in `picture`, found off the async
/// threads.
pub(crate) async fn board(
    id: u32,
    wire: WireBoard,
    picture: Result<KeptPicture, MachineError>,
) -> Reply {
    let board = match wire.board() {
        Ok(board) => board,
        Err(e) => return error(id, e),
    };
    let picture = match picture {
        Ok(picture) => picture,
        Err(e) => return error(id, e),
    };
    let t_ns = picture.t_ns;
    let found = tokio::task::spawn_blocking(move || {
        let started = Instant::now();
        let grey = disrupt_calibration::picture::gray(&picture.image.bytes, &picture.image.mime)?;
        let corners = disrupt_calibration::find_corners(&grey.view(), &board);
        Ok::<_, CalibrationError>((grey.width, grey.height, corners, started.elapsed()))
    })
    .await;
    match found {
        Ok(Ok((width, height, corners, took))) => Reply::Text(
            json!({
                "type": "board",
                "id": id,
                "t_ns": t_ns.to_string(),
                "width_px": width,
                "height_px": height,
                "corners": corners,
                "found_ms": took.as_secs_f64() * 1e3,
            })
            .to_string(),
        ),
        Ok(Err(e)) => error(id, e),
        Err(e) => error(id, format!("finding the board failed: {e}")),
    }
}

/// The `calibration` reply: the camera's lens, solved off the async threads.
pub(crate) async fn calibrate(
    id: u32,
    wire: WireBoard,
    width_px: u32,
    height_px: u32,
    pictures: Vec<Vec<[f64; 2]>>,
) -> Reply {
    let solved = tokio::task::spawn_blocking(move || {
        let started = Instant::now();
        let board = wire.board()?;
        disrupt_calibration::calibrate(&board, &pictures, width_px, height_px)
            .map(|c| (c, started.elapsed()))
    })
    .await;
    match solved {
        Ok(Ok((calibration, took))) => {
            calibration_reply(id, &calibration, took.as_secs_f64() * 1e3)
        }
        Ok(Err(e)) => error(id, e),
        Err(e) => error(id, format!("solving failed: {e}")),
    }
}

fn calibration_reply(id: u32, c: &Calibration, solve_ms: f64) -> Reply {
    let s = c.spread;
    Reply::Text(
        json!({
            "type": "calibration",
            "id": id,
            "intrinsics": WireIntrinsics::from(c.intrinsics),
            "distortion": WireDistortion::from(c.distortion),
            "spread": {
                "fx": s.fx, "fy": s.fy, "ppx": s.ppx, "ppy": s.ppy,
                "rk1": s.rk1, "rk2": s.rk2, "rk3": s.rk3, "tp1": s.tp1, "tp2": s.tp2,
            },
            "error_px": c.error_px,
            "pictures": c.pictures.iter().map(|p| json!({
                "error_px": p.error_px,
                "worst_px": p.worst_px,
            })).collect::<Vec<_>>(),
            "solve_ms": solve_ms,
        })
        .to_string(),
    )
}

/// The `camera_placed` reply: where the camera is, solved off the async threads.
pub(crate) async fn place(
    id: u32,
    wire: WireBoard,
    intrinsics: WireIntrinsics,
    distortion: WireDistortion,
    sightings: Vec<WireSighting>,
) -> Reply {
    let solved = tokio::task::spawn_blocking(move || {
        let started = Instant::now();
        let board = wire.board()?;
        let sightings: Vec<Sighting> = sightings
            .into_iter()
            .map(|s| Sighting {
                corners: s.corners,
                board_in_parent: s.board_in_parent.into(),
            })
            .collect();
        disrupt_calibration::place(&board, &intrinsics.into(), &distortion.into(), &sightings)
            .map(|p| (p, started.elapsed()))
    })
    .await;
    match solved {
        Ok(Ok((placement, took))) => placed_reply(id, &placement, took.as_secs_f64() * 1e3),
        Ok(Err(e)) => error(id, e),
        Err(e) => error(id, format!("placing failed: {e}")),
    }
}

fn placed_reply(id: u32, p: &Placement, solve_ms: f64) -> Reply {
    Reply::Text(
        json!({
            "type": "camera_placed",
            "id": id,
            "camera_in_parent": WirePlacement::from(p.camera_in_parent),
            "error_px": p.error_px,
            "pictures": p.pictures.iter().map(|q| json!({
                "error_px": q.error_px,
                "worst_px": q.worst_px,
                "apart_mm": q.apart_mm,
                "apart_deg": q.apart_deg,
            })).collect::<Vec<_>>(),
            "solve_ms": solve_ms,
        })
        .to_string(),
    )
}

/// The `camera_lens` reply. Brown–Conrady distortion is named term by term; another
/// model is named and its terms left out, since the Scene draws only that one.
pub(crate) async fn lens(id: u32, connector: &Connector, camera: &str) -> Reply {
    match connector.camera_lens(camera).await {
        Ok(lens) => lens_reply(id, &lens),
        Err(e) => error(id, e),
    }
}

fn lens_reply(id: u32, lens: &CameraLens) -> Reply {
    let intrinsics = lens.intrinsics.map(|i| WireIntrinsics {
        width_px: i.width_px,
        height_px: i.height_px,
        fx: i.fx,
        fy: i.fy,
        ppx: i.ppx,
        ppy: i.ppy,
    });
    let model = lens.distortion.as_ref().map(|d| d.model.as_str());
    // RDK's `NewBrownConrady` takes rk1, rk2, rk3, tp1, tp2 in that order, missing ones zero.
    let distortion = lens
        .distortion
        .as_ref()
        .filter(|d| d.model.is_empty() || d.model == "brown_conrady")
        .map(|d| {
            let at = |n: usize| d.parameters.get(n).copied().unwrap_or(0.0);
            WireDistortion {
                rk1: at(0),
                rk2: at(1),
                rk3: at(2),
                tp1: at(3),
                tp2: at(4),
            }
        });
    Reply::Text(
        json!({
            "type": "camera_lens",
            "id": id,
            "intrinsics": intrinsics,
            "distortion": distortion,
            "distortion_model": model,
        })
        .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use disrupt_machine::{LensDistortion, LensIntrinsics};

    fn json(reply: Reply) -> serde_json::Value {
        match reply {
            Reply::Text(text) => serde_json::from_str(&text).expect("JSON"),
            Reply::Binary(_) => panic!("a text reply"),
        }
    }

    #[test]
    fn lens_reply_should_name_brown_conrady_terms_in_rdks_order() {
        let lens = CameraLens {
            intrinsics: Some(LensIntrinsics {
                width_px: 640,
                height_px: 480,
                fx: 600.0,
                fy: 598.0,
                ppx: 321.0,
                ppy: 239.0,
            }),
            distortion: Some(LensDistortion {
                model: "brown_conrady".to_owned(),
                parameters: vec![-0.2, 0.05, 0.01, 0.001, -0.002],
            }),
        };
        let reply = json(lens_reply(4, &lens));
        assert_eq!(reply["intrinsics"]["fx"], 600.0);
        assert_eq!(reply["distortion"]["rk3"], 0.01);
        assert_eq!(reply["distortion"]["tp2"], -0.002);
        assert_eq!(reply["distortion_model"], "brown_conrady");
    }

    #[test]
    fn lens_reply_should_leave_out_the_terms_of_another_model() {
        let lens = CameraLens {
            intrinsics: None,
            distortion: Some(LensDistortion {
                model: "brown_conrady_k6".to_owned(),
                parameters: vec![0.1; 8],
            }),
        };
        let reply = json(lens_reply(4, &lens));
        assert!(reply["intrinsics"].is_null());
        assert!(reply["distortion"].is_null());
        assert_eq!(reply["distortion_model"], "brown_conrady_k6");
    }

    #[tokio::test]
    async fn calibrate_should_say_why_a_board_cannot_be_used() {
        let board = WireBoard {
            columns: 2,
            rows: 6,
            square_mm: 25.0,
        };
        let reply = json(calibrate(9, board, 640, 480, vec![]).await);
        assert_eq!(reply["type"], "error");
        assert_eq!(reply["id"], 9);
    }

    #[test]
    fn placements_should_cross_the_wire_unchanged() {
        let wire: WirePlacement = serde_json::from_str(
            r#"{"x":1,"y":2,"z":3,"rotation":{"w":0.7071067811865476,"x":0,"y":0,"z":0.7071067811865476}}"#,
        )
        .expect("a placement");
        let back = WirePlacement::from(Isometry3::from(wire));
        assert!((back.rotation.z - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-12);
        assert_eq!((back.x, back.y, back.z), (1.0, 2.0, 3.0));
    }
}
