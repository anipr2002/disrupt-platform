//! The other end of Disrupt's access service, `disrupt:robot:access`, which runs in
//! our module beside viam-server and serves what viam-server's API does not: the
//! machine's log and its configuration file (see `modules/robot/access`).
//!
//! It is a generic service, so it is found by asking each generic service on the
//! machine `{"disrupt": "hello"}`; the one that answers in kind is it. Everything
//! after that goes through its DoCommand, in the connection's own session and with its
//! API key, so it can reach no more than the key can.

use crate::MachineError;
use crate::client::Client;
use crate::command;

/// The kind of resource the service is.
pub(crate) const GENERIC_SERVICE: &str = "rdk:service:generic";

const SERVICE: &str = "viam.service.generic.v1.GenericService";

/// What the access service on a machine serves, and why not when it cannot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Access {
    /// The service's name in the machine's configuration.
    pub service: String,
    /// The log file viam-server writes, if it writes one.
    pub log_file: Option<String>,
    /// Why the log cannot be read, if it cannot.
    pub log_problem: Option<String>,
    /// The configuration file viam-server reads, if known.
    pub config_file: Option<String>,
    /// Why the configuration cannot be read, if it cannot.
    pub config_problem: Option<String>,
    /// Whether the configuration may be changed through the service.
    pub editable: bool,
    /// Why it may not, if it may not.
    pub edit_problem: Option<String>,
}

impl Access {
    /// Whether the machine's log can be read through the service.
    pub fn has_log(&self) -> bool {
        self.log_file.is_some() && self.log_problem.is_none()
    }

    /// Whether the machine's configuration can be read through the service.
    pub fn has_config(&self) -> bool {
        self.config_file.is_some() && self.config_problem.is_none()
    }
}

fn text(value: &serde_json::Value, key: &str) -> Option<String> {
    value.get(key)?.as_str().map(str::to_owned)
}

/// What the service called `service` said to `hello`, or `None` when it is not ours.
pub(crate) fn parse_hello(service: &str, reply: &serde_json::Value) -> Option<Access> {
    let said = reply.get("disrupt")?;
    said.get("version")?.as_f64()?;
    Some(Access {
        service: service.to_owned(),
        log_file: text(said, "log_file"),
        log_problem: text(said, "log_problem"),
        config_file: text(said, "config_file"),
        config_problem: text(said, "config_problem"),
        editable: said.get("editable")?.as_bool()?,
        edit_problem: text(said, "edit_problem"),
    })
}

async fn ask(
    client: &Client,
    service: &str,
    request: serde_json::Value,
) -> Result<serde_json::Value, MachineError> {
    command::do_command(client, SERVICE, service, command::to_struct(&request)?).await
}

/// Asks the generic service `service` whether it is Disrupt's access service, and what
/// it serves. `None` for any other service, or one that does not answer.
pub(crate) async fn hello(client: &Client, service: &str) -> Option<Access> {
    let reply = ask(client, service, serde_json::json!({ "disrupt": "hello" }))
        .await
        .ok()?;
    parse_hello(service, &reply)
}

/// The log's whole lines from byte `after`, or from near its end when `after` is
/// negative, and the byte to ask from next.
pub(crate) async fn read_log(
    client: &Client,
    service: &str,
    after: i64,
) -> Result<(String, i64), MachineError> {
    let reply = ask(
        client,
        service,
        serde_json::json!({ "disrupt": "log", "after": after }),
    )
    .await?;
    parse_log(&reply)
}

/// The lines and the next byte to ask from, out of a `log` reply.
pub(crate) fn parse_log(reply: &serde_json::Value) -> Result<(String, i64), MachineError> {
    let lines = text(reply, "lines");
    let next = reply.get("next").and_then(serde_json::Value::as_f64);
    match (lines, next) {
        // A byte offset in a JSON number: exact well beyond any log's size.
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a whole number of bytes, far below 2^53"
        )]
        (Some(lines), Some(next)) => Ok((lines, next as i64)),
        _ => Err(MachineError::Protocol {
            what: format!("the access service's log reply {reply}"),
        }),
    }
}

/// The configuration file's path and text.
pub(crate) async fn read_config(
    client: &Client,
    service: &str,
) -> Result<(String, String), MachineError> {
    let reply = ask(
        client,
        service,
        serde_json::json!({ "disrupt": "read_config" }),
    )
    .await?;
    match (text(&reply, "file"), text(&reply, "text")) {
        (Some(file), Some(text)) => Ok((file, text)),
        _ => Err(MachineError::Protocol {
            what: format!("the access service's configuration reply {reply}"),
        }),
    }
}

/// Replaces the configuration file with `text`; viam-server applies it by itself.
pub(crate) async fn write_config(
    client: &Client,
    service: &str,
    text: &str,
) -> Result<(), MachineError> {
    ask(
        client,
        service,
        serde_json::json!({ "disrupt": "write_config", "text": text }),
    )
    .await
    .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_hello_should_read_what_the_service_serves() {
        let reply = serde_json::json!({ "disrupt": {
            "version": 1, "log_file": "/var/log/viam.log", "log_problem": null,
            "config_file": "/etc/viam.json", "config_problem": null,
            "editable": false, "edit_problem": "from Viam's cloud"
        }});

        let access = parse_hello("disrupt", &reply).expect("ours");

        assert_eq!(
            access,
            Access {
                service: "disrupt".to_owned(),
                log_file: Some("/var/log/viam.log".to_owned()),
                log_problem: None,
                config_file: Some("/etc/viam.json".to_owned()),
                config_problem: None,
                editable: false,
                edit_problem: Some("from Viam's cloud".to_owned()),
            }
        );
        assert!(access.has_log() && access.has_config());
    }

    #[test]
    fn parse_hello_should_pass_over_another_service() {
        assert_eq!(
            parse_hello("other", &serde_json::json!({ "ok": true })),
            None
        );
        assert_eq!(
            parse_hello("other", &serde_json::json!({ "disrupt": "something else" })),
            None
        );
    }

    #[test]
    fn has_log_should_be_false_while_there_is_a_problem() {
        let access = Access {
            service: "disrupt".to_owned(),
            log_file: None,
            log_problem: Some("viam-server writes no log file".to_owned()),
            config_file: None,
            config_problem: None,
            editable: false,
            edit_problem: None,
        };

        assert!(!access.has_log());
        assert!(!access.has_config());
    }

    #[test]
    fn parse_log_should_read_the_lines_and_where_to_go_on() {
        let reply = serde_json::json!({ "lines": "a\nb\n", "next": 42.0, "size": 50.0 });

        assert_eq!(parse_log(&reply), Ok(("a\nb\n".to_owned(), 42)));
    }

    #[test]
    fn parse_log_should_refuse_a_reply_without_them() {
        assert!(parse_log(&serde_json::json!({ "lines": "a" })).is_err());
    }
}
