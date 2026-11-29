//! Whether a ROS 2 foxglove_bridge is set up to lose bursts.
//!
//! foxglove_bridge on ROS 2 sizes each subscription from its `min_qos_depth` parameter,
//! 1 as installed, so a burst of messages becomes its last message and the bridge says
//! nothing (`docs/learnings.md`, 2026-11-28). It leaves its own parameters out of the
//! protocol's, but answers ROS 2's `/<node>/get_parameters` service, which it lists among
//! the services it offers. So on connecting, the app asks every foxglove_bridge node it
//! finds there for its `min_qos_depth` and `port`, and says what a depth of one will do.
//!
//! Every bridge on a robot lists every node's services, so which node this app reached
//! is told by its port; where ports are forwarded (as from a container) none matches,
//! and if the bridges differ the warning says it cannot tell which.

use std::time::Duration;

use disrupt_decode::{Decoder, Value};
use disrupt_foxglove_ws::{Client, Service};

/// How long to wait for the bridge to list its services after connecting.
pub const SERVICES_WAIT: Duration = Duration::from_secs(5);

/// The fix, said with every warning.
const FIX: &str = "Start it with `min_qos_depth:=1000` to keep them.";

/// What one bridge node said about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Bridge {
    /// Its node's name, without the leading `/`.
    pub node: String,
    /// How many messages it keeps per topic.
    pub depth: i64,
    /// The port it listens on, if it said.
    pub port: Option<i64>,
}

/// What to warn about, from what the bridges said, for a connection to `port`; `None`
/// when nothing will be lost this way.
pub(crate) fn warning(bridges: &[Bridge], port: Option<u16>) -> Option<String> {
    let reached = bridges
        .iter()
        .find(|bridge| port.is_some_and(|port| bridge.port == Some(i64::from(port))))
        .or(match bridges {
            [only] => Some(only),
            _ => None,
        });
    if let Some(bridge) = reached {
        return (bridge.depth <= 1).then(|| {
            format!(
                "This bridge keeps one message per topic (`min_qos_depth` is {}), so it loses \
                 all but the last message of every burst, without saying so. {FIX}",
                bridge.depth
            )
        });
    }
    if !bridges.iter().any(|bridge| bridge.depth <= 1) {
        return None;
    }
    let each: Vec<String> = bridges
        .iter()
        .map(|bridge| format!("`{}` keeps {}", bridge.node, bridge.depth))
        .collect();
    Some(format!(
        "This robot runs {} foxglove_bridge nodes and this app cannot tell which one it \
         reached: {}. One that keeps one message per topic loses all but the last message of \
         every burst, without saying so. {FIX}",
        bridges.len(),
        each.join(", ")
    ))
}

/// A `GetParameters` request for `names`, as CDR writes it.
pub(crate) fn request(names: &[&str]) -> Vec<u8> {
    let mut data = vec![0x00, 0x01, 0x00, 0x00];
    data.extend_from_slice(&(names.len() as u32).to_le_bytes());
    for name in names {
        // Alignment counts from after the 4-byte header.
        while (data.len() - 4) % 4 != 0 {
            data.push(0);
        }
        data.extend_from_slice(&(name.len() as u32 + 1).to_le_bytes());
        data.extend_from_slice(name.as_bytes());
        data.push(0);
    }
    while (data.len() - 4) % 4 != 0 {
        data.push(0);
    }
    data
}

/// The integers in a `GetParameters` response, one per name asked for, `None` for one
/// that is not an integer.
pub(crate) fn integers(response: &Value) -> Vec<Option<i64>> {
    let Some(Value::Array(values)) = response.get("values") else {
        return Vec::new();
    };
    values
        .iter()
        .map(|value| {
            // rcl_interfaces/ParameterType: 2 is an integer.
            let integer = value.get("type").and_then(Value::as_f64) == Some(2.0);
            match value.get("integer_value") {
                Some(Value::Int(n)) if integer => Some(*n),
                _ => None,
            }
        })
        .collect()
}

/// The node a `get_parameters` service of a foxglove_bridge belongs to.
fn bridge_node(service: &Service) -> Option<&str> {
    let node = service
        .name
        .strip_suffix("/get_parameters")?
        .trim_start_matches('/');
    (service.service_type == "rcl_interfaces/srv/GetParameters" && node.contains("foxglove_bridge"))
        .then_some(node)
}

/// Asks the bridges a connection lists what they keep, and says what to warn about.
pub(crate) async fn check(client: &Client, port: Option<u16>) -> Option<String> {
    let deadline = tokio::time::Instant::now() + SERVICES_WAIT;
    let services = loop {
        let services: Vec<_> = client
            .services()
            .into_iter()
            .filter(|service| bridge_node(service).is_some())
            .collect();
        if !services.is_empty() {
            break services;
        }
        if tokio::time::Instant::now() >= deadline || client.is_closed() {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    let mut bridges = Vec::new();
    for service in services {
        let Some(node) = bridge_node(&service) else {
            continue;
        };
        let Some(response) = &service.response else {
            continue;
        };
        let Ok(decoder) = Decoder::new(
            "cdr",
            &response.schema.name,
            &response.schema.encoding,
            &response.schema.data,
        ) else {
            continue;
        };
        let asked = tokio::time::timeout(
            Duration::from_secs(2),
            client.call_service(service.id, "cdr", &request(&["min_qos_depth", "port"])),
        )
        .await;
        let Ok(Ok(answer)) = asked else {
            continue;
        };
        let Ok(value) = decoder.decode(&answer.payload) else {
            continue;
        };
        let read = integers(&value);
        if let Some(Some(depth)) = read.first() {
            bridges.push(Bridge {
                node: node.to_string(),
                depth: *depth,
                port: read.get(1).copied().flatten(),
            });
        }
    }
    warning(&bridges, port)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn bridge(node: &str, depth: i64, port: i64) -> Bridge {
        Bridge {
            node: node.into(),
            depth,
            port: Some(port),
        }
    }

    #[test]
    fn warning_should_name_a_bridge_that_keeps_one_with_the_fix() {
        let said = warning(&[bridge("foxglove_bridge", 1, 8765)], Some(8765));

        let said = said.expect("a warning");
        assert!(said.contains("keeps one message per topic"), "{said}");
        assert!(said.contains("min_qos_depth:=1000"), "{said}");
    }

    #[test]
    fn warning_should_say_nothing_for_a_bridge_that_keeps_bursts() {
        assert_eq!(
            warning(&[bridge("foxglove_bridge", 1000, 8765)], Some(8765)),
            None
        );
    }

    #[test]
    fn warning_should_take_the_bridge_on_the_port_reached() {
        let bridges = [
            bridge("foxglove_bridge", 1, 8765),
            bridge("foxglove_bridge_deep", 1000, 8766),
        ];

        assert_eq!(warning(&bridges, Some(8766)), None);
        assert!(warning(&bridges, Some(8765)).is_some());
    }

    #[test]
    fn warning_should_take_the_only_bridge_whatever_its_port() {
        assert!(warning(&[bridge("foxglove_bridge", 1, 8765)], Some(18765)).is_some());
    }

    #[test]
    fn warning_should_say_it_cannot_tell_which_when_bridges_differ_and_no_port_matches() {
        let bridges = [
            bridge("foxglove_bridge", 1, 8765),
            bridge("foxglove_bridge_deep", 1000, 8766),
        ];

        let said = warning(&bridges, Some(18767)).expect("a warning");

        assert!(said.contains("cannot tell which"), "{said}");
        assert!(said.contains("`foxglove_bridge` keeps 1"), "{said}");
        assert!(said.contains("`foxglove_bridge_deep` keeps 1000"), "{said}");
    }

    #[test]
    fn warning_should_say_nothing_when_no_bridge_keeps_one() {
        let bridges = [
            bridge("a_foxglove_bridge", 50, 1),
            bridge("b_foxglove_bridge", 1000, 2),
        ];

        assert_eq!(warning(&bridges, Some(3)), None);
    }

    #[test]
    fn request_should_write_names_as_cdr_strings_aligned_to_four() {
        // As the tests against the real bridge write it by hand.
        let mut expected = vec![0x00, 0x01, 0x00, 0x00];
        expected.extend_from_slice(&2u32.to_le_bytes());
        expected.extend_from_slice(&14u32.to_le_bytes());
        expected.extend_from_slice(b"min_qos_depth\0");
        expected.extend_from_slice(&[0, 0]);
        expected.extend_from_slice(&5u32.to_le_bytes());
        expected.extend_from_slice(b"port\0");
        expected.extend_from_slice(&[0, 0, 0]);

        assert_eq!(request(&["min_qos_depth", "port"]), expected);
    }

    #[test]
    fn integers_should_read_each_integer_parameter_and_skip_the_rest() {
        let parameter = |kind: u64, n: i64| {
            Value::Message(vec![
                (Arc::from("type"), Value::UInt(kind)),
                (Arc::from("integer_value"), Value::Int(n)),
            ])
        };
        let response = Value::Message(vec![(
            Arc::from("values"),
            Value::Array(vec![parameter(2, 1), parameter(0, 0), parameter(2, 8765)]),
        )]);

        assert_eq!(integers(&response), [Some(1), None, Some(8765)]);
    }

    #[test]
    fn integers_should_be_empty_for_anything_else() {
        assert!(integers(&Value::Null).is_empty());
    }
}
