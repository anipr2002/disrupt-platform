//! What this app knows of a component's driver from its model, and does differently
//! because of it: which arms keep to the speed limit themselves and which this app
//! paces, which arms only say where they are, and which commands drop a robot.
//!
//! viam-server's API does not say which model drives a component, so the model comes
//! from the machine's configuration, when this app can read it: a machine it runs
//! from a file, or one with Disrupt's access service (see `access.rs`). With neither,
//! every model is unknown, and an arm is treated as it always was: sent the limit,
//! which its driver may ignore.
//!
//! The lists are short on purpose, each entry read from the driver's source
//! (`docs/learnings.md`, 2026-11-23 and 2026-11-27). A model not listed is treated by
//! the safer rule: an arm whose model is known but not listed is paced.

use serde::Serialize;
use serde_json::Value;

/// The kind of resource an arm is.
const ARM: &str = "rdk:component:arm";
/// The kind of resource a switch is.
const SWITCH: &str = "rdk:component:switch";

/// How a run of an arm keeps to the machine's speed limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Pacing {
    /// The driver takes the limit sent in `MoveOptions` as a ceiling, so a run is
    /// handed to it whole: Universal Robots' driver and Disrupt's simulated arm.
    Driver,
    /// The driver ignores the limit, so this app sends the arm small steps no faster
    /// than the limit, and a stop ends them at once (see `pace.rs`).
    Paced,
    /// viam-server's own arms with no hardware, which ignore the limit and move
    /// nothing real: a run is handed to them whole, as to any driver.
    Simulated,
    /// The model is not known, so neither is what the driver does with the limit.
    Unknown,
}

/// Models whose drivers take `MoveOptions` as ceilings. Universal Robots' driver
/// replaces its configured speed with the one sent rather than holding below it, which
/// is still a ceiling on the run (`docs/learnings.md`, 2026-11-23).
const HONOURS_LIMIT: &[&str] = &["viam:universal-robots:", "disrupt:sim:arm"];

/// viam-server's own arms that move nothing real.
const SIMULATED: &[&str] = &["rdk:builtin:fake", "rdk:builtin:simulated"];

/// Arms that only say where their joints are, refusing every move: the G1's body
/// (pelvis, legs and waist), which is an arm only to put its kinematics in the frame
/// system, and Disrupt's simulated one.
const READ_ONLY: &[&str] = &["erh:viam-unitree:g1-body", "disrupt:sim:humanoid-body"];

/// Matches `model` against a list whose entries are whole models or, ending in `:`,
/// every model of a family.
fn listed(list: &[&str], model: &str) -> bool {
    list.iter().any(|entry| {
        if entry.ends_with(':') {
            model.starts_with(entry)
        } else {
            model == *entry
        }
    })
}

/// How a run of an arm of `model` keeps to the speed limit.
pub fn pacing(model: Option<&str>) -> Pacing {
    match model {
        None => Pacing::Unknown,
        Some(model) if listed(HONOURS_LIMIT, model) => Pacing::Driver,
        Some(model) if listed(SIMULATED, model) => Pacing::Simulated,
        Some(_) => Pacing::Paced,
    }
}

/// Whether an arm of `model` refuses every move, so nothing should offer one.
pub fn read_only(model: Option<&str>) -> bool {
    model.is_some_and(|model| listed(READ_ONLY, model))
}

/// What a person or agent asks of a component, as far as dropping a robot goes.
#[derive(Debug, Clone, Copy)]
pub enum Asked<'a> {
    /// A switch set to the position with this label.
    SwitchTo(&'a str),
    /// A DoCommand with this request.
    DoCommand(&'a Value),
}

/// One command known to drop a robot: what it is, and what to say before it is sent.
struct Drop {
    /// The models it applies to.
    models: &'static [&'static str],
    /// Whether it is this command.
    is: fn(&Asked<'_>) -> bool,
    /// What happens, in plain words, said before it is sent.
    says: &'static str,
}

/// The G1's mode switch under its community driver, and Disrupt's simulated one.
const G1_MODE: &[&str] = &["erh:viam-unitree:g1-mode", "disrupt:sim:humanoid-mode"];
/// The G1's generic component, which takes mode changes as DoCommands.
const G1_GENERIC: &[&str] = &["erh:viam-unitree:g1", "disrupt:sim:humanoid"];

/// The G1's modes that take the torque from its motors: zero torque (0) and damp (1).
const DROPPING_MODES: &[i64] = &[0, 1];

/// The `command` field of a DoCommand, if it is `name`.
fn named<'a>(asked: &Asked<'a>, name: &str) -> Option<&'a Value> {
    match asked {
        Asked::DoCommand(request)
            if request.get("command").and_then(Value::as_str) == Some(name) =>
        {
            Some(request)
        }
        _ => None,
    }
}

const DROPS: &[Drop] = &[
    Drop {
        models: G1_MODE,
        is: |asked| matches!(asked, Asked::SwitchTo("zero_torque")),
        says: "Zero torque turns every motor off. A standing robot falls unless it hangs on a gantry.",
    },
    Drop {
        models: G1_MODE,
        is: |asked| matches!(asked, Asked::SwitchTo("damp")),
        says: "Damp makes every motor go limp. A standing robot drops unless it hangs on a gantry.",
    },
    Drop {
        models: G1_GENERIC,
        is: |asked| {
            named(asked, "set_fsm_id")
                .and_then(|request| request.get("id"))
                .and_then(Value::as_f64)
                .is_some_and(|id| DROPPING_MODES.iter().any(|m| *m as f64 == id))
        },
        says: "Mode 0 turns every motor off and mode 1 makes them go limp. A standing robot drops unless it hangs on a gantry.",
    },
    Drop {
        models: G1_GENERIC,
        is: |asked| named(asked, "try_fsm").is_some(),
        says: "Trying every mode passes through zero torque and damp. A standing robot drops unless it hangs on a gantry.",
    },
    Drop {
        models: G1_GENERIC,
        is: |asked| {
            named(asked, "ready_to_move")
                .and_then(|request| request.get("force"))
                .and_then(Value::as_bool)
                .unwrap_or(false)
        },
        says: "Forced, ready to move damps every motor before standing up, so a standing robot sags and may fall unless it hangs on a gantry.",
    },
];

/// What to say before `asked` is sent to a component of `model` and kind `api`, when it
/// is known to drop a robot; `None` when it is not known to.
pub fn drops(model: Option<&str>, api: &str, asked: Asked<'_>) -> Option<&'static str> {
    let model = model?;
    let fits = match asked {
        Asked::SwitchTo(_) => api == SWITCH,
        Asked::DoCommand(_) => true,
    };
    if !fits {
        return None;
    }
    DROPS
        .iter()
        .find(|drop| listed(drop.models, model) && (drop.is)(&asked))
        .map(|drop| drop.says)
}

/// Whether `model` has switch positions that drop a robot, so a switch's labels need
/// reading before it is set.
pub(crate) fn has_dropping_positions(model: Option<&str>) -> bool {
    model.is_some_and(|model| listed(G1_MODE, model))
}

/// Whether `api` is an arm's.
pub(crate) fn is_arm(api: &str) -> bool {
    api == ARM
}

/// Each component's model, by name, from a machine's configuration: its main part's
/// components only, since a remote part's are configured on that part.
pub(crate) fn models_in(config: &str) -> Vec<(String, String)> {
    let Ok(config) = serde_json::from_str::<Value>(config) else {
        return Vec::new();
    };
    config
        .get("components")
        .and_then(Value::as_array)
        .map(|components| {
            components
                .iter()
                .filter_map(|c| {
                    let name = c.get("name")?.as_str()?;
                    let model = c.get("model")?.as_str()?;
                    Some((name.to_owned(), model.to_owned()))
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pacing_should_leave_runs_to_drivers_known_to_keep_to_the_limit() {
        assert_eq!(pacing(Some("viam:universal-robots:ur5e")), Pacing::Driver);
        assert_eq!(pacing(Some("disrupt:sim:arm")), Pacing::Driver);
    }

    #[test]
    fn pacing_should_pace_every_other_known_model() {
        assert_eq!(pacing(Some("erh:viam-unitree:g1-left-arm")), Pacing::Paced);
        assert_eq!(pacing(Some("disrupt:sim:humanoid-arm")), Pacing::Paced);
        assert_eq!(pacing(Some("viam:ufactory:xArm6")), Pacing::Paced);
    }

    #[test]
    fn pacing_should_not_pace_viam_servers_own_arms_that_move_nothing() {
        assert_eq!(pacing(Some("rdk:builtin:fake")), Pacing::Simulated);
        assert_eq!(pacing(Some("rdk:builtin:simulated")), Pacing::Simulated);
    }

    #[test]
    fn pacing_should_be_unknown_without_a_model() {
        assert_eq!(pacing(None), Pacing::Unknown);
    }

    #[test]
    fn a_family_entry_should_not_match_a_model_that_only_begins_alike() {
        assert_eq!(pacing(Some("disrupt:sim:arm2")), Pacing::Paced);
    }

    #[test]
    fn read_only_should_be_the_g1_body_and_its_simulation() {
        assert!(read_only(Some("erh:viam-unitree:g1-body")));
        assert!(read_only(Some("disrupt:sim:humanoid-body")));
        assert!(!read_only(Some("erh:viam-unitree:g1-left-arm")));
        assert!(!read_only(None));
    }

    #[test]
    fn drops_should_name_the_modes_that_take_torque_away() {
        for model in G1_MODE {
            let said = drops(Some(model), SWITCH, Asked::SwitchTo("damp"));
            assert!(said.is_some_and(|s| s.contains("gantry")), "{model}");
            assert!(drops(Some(model), SWITCH, Asked::SwitchTo("zero_torque")).is_some());
            assert!(drops(Some(model), SWITCH, Asked::SwitchTo("stand")).is_none());
            assert!(drops(Some(model), SWITCH, Asked::SwitchTo("walk")).is_none());
            assert!(drops(Some(model), SWITCH, Asked::SwitchTo("sit")).is_none());
        }
    }

    #[test]
    fn drops_should_not_apply_a_models_positions_to_another_model() {
        assert!(drops(Some("rdk:builtin:fake"), SWITCH, Asked::SwitchTo("damp")).is_none());
        assert!(drops(None, SWITCH, Asked::SwitchTo("damp")).is_none());
    }

    #[test]
    fn drops_should_name_the_generic_commands_that_take_torque_away() {
        let g1 = Some("erh:viam-unitree:g1");
        let generic = "rdk:component:generic";
        for request in [
            json!({"command": "set_fsm_id", "id": 1}),
            json!({"command": "set_fsm_id", "id": 0.0}),
            json!({"command": "try_fsm"}),
            json!({"command": "ready_to_move", "force": true}),
        ] {
            assert!(
                drops(g1, generic, Asked::DoCommand(&request)).is_some(),
                "{request}"
            );
        }
        for request in [
            json!({"command": "set_fsm_id", "id": 200}),
            json!({"command": "ready_to_move"}),
            json!({"command": "ready_to_move", "force": false}),
            json!({"command": "motor_status"}),
            json!({"command": "wave_hand"}),
        ] {
            assert!(
                drops(g1, generic, Asked::DoCommand(&request)).is_none(),
                "{request}"
            );
        }
    }

    #[test]
    fn models_in_should_read_each_components_model() {
        let config = r#"{"components":[
            {"name":"left-arm","api":"rdk:component:arm","model":"erh:viam-unitree:g1-left-arm"},
            {"name":"odd"}]}"#;
        assert_eq!(
            models_in(config),
            vec![(
                "left-arm".to_owned(),
                "erh:viam-unitree:g1-left-arm".to_owned()
            )]
        );
        assert!(models_in("not json").is_empty());
    }
}
