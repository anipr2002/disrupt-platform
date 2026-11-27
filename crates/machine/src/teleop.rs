//! Ending the motion service's teleop when the machine is stopped.
//!
//! viam-server's `StopAll` stops a move teleop has under way, but leaves the teleop
//! pipeline running, ready to set the arm going again at the next pose it is sent
//! (`docs/learnings.md`, "motion planning on a stock viam-server", section 4). So a
//! stop also tells every motion service to end its teleop: after `StopAll`, never
//! before it or instead of it. A service that refuses, or does not know the command,
//! neither fails the stop nor holds it up for longer than [`TELEOP_PATIENCE`]; what
//! each one answered is given back, so a person can be told.

use std::time::Duration;

use crate::MachineError;
use crate::client::Client;
use crate::connector::Resource;

/// The kind of a motion service.
pub const MOTION: &str = "rdk:service:motion";
/// The motion service viam-server always has, whether or not its configuration lists
/// it.
pub const BUILTIN_MOTION: &str = "builtin";
/// How long a motion service is given to say it has ended its teleop, after which the
/// stop goes on without its answer.
pub const TELEOP_PATIENCE: Duration = Duration::from_secs(1);

/// What a stop did besides stopping every component that can move.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Stopped {
    /// Every motion service told to end its teleop, in order of name.
    pub teleop: Vec<TeleopEnded>,
}

/// One motion service told to end its teleop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeleopEnded {
    /// The service's name, such as `builtin`.
    pub service: String,
    /// Why it did not say it had ended its teleop: what it answered instead, or that it
    /// did not answer in time. `None` when it did.
    pub problem: Option<String>,
}

/// The motion services on a machine with `resources`, in order of name: those it
/// lists, and the built-in one, which every viam-server has.
pub(crate) fn motion_services(resources: &[Resource]) -> Vec<String> {
    let mut services: Vec<String> = resources
        .iter()
        .filter(|r| r.api == MOTION)
        .map(|r| r.name.clone())
        .collect();
    if !services.iter().any(|name| name == BUILTIN_MOTION) {
        services.push(BUILTIN_MOTION.to_owned());
    }
    services.sort_unstable();
    services
}

/// Tells each of `services` on `client`'s machine to end its teleop, all at once, and
/// says what each answered.
pub(crate) async fn end(client: &Client, services: Vec<String>) -> Vec<TeleopEnded> {
    each(services, TELEOP_PATIENCE, |service| {
        let client = client.clone();
        async move {
            client
                .do_command(
                    MOTION,
                    &service,
                    &serde_json::json!({ "teleop_stop": true }),
                )
                .await
                .map(|_| ())
        }
    })
    .await
}

/// Runs `send` for each of `services` at once, giving each `patience` to answer.
async fn each<F, Sent>(services: Vec<String>, patience: Duration, send: F) -> Vec<TeleopEnded>
where
    F: Fn(String) -> Sent,
    Sent: Future<Output = Result<(), MachineError>> + Send + 'static,
{
    // Spawned, so that every service is asked at once and one slow answer holds up
    // no other.
    let asked: Vec<_> = services
        .iter()
        .map(|service| tokio::spawn(tokio::time::timeout(patience, send(service.clone()))))
        .collect();
    let mut ended = Vec::with_capacity(services.len());
    for (service, answer) in services.into_iter().zip(asked) {
        let problem = match answer.await {
            Ok(Ok(Ok(()))) => None,
            Ok(Ok(Err(error))) => Some(error.to_string()),
            Ok(Err(_)) => Some(format!("did not answer within {} ms", patience.as_millis())),
            Err(error) => Some(format!("could not be asked: {error}")),
        };
        ended.push(TeleopEnded { service, problem });
    }
    ended
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resource(api: &str, name: &str) -> Resource {
        Resource {
            api: api.to_owned(),
            name: name.to_owned(),
            plotted: false,
            problem: None,
            model: None,
        }
    }

    #[test]
    fn motion_services_should_add_the_built_in_one_when_it_is_not_listed() {
        let resources = [
            resource("rdk:component:arm", "arm1"),
            resource(MOTION, "planner"),
        ];

        assert_eq!(motion_services(&resources), ["builtin", "planner"]);
    }

    #[test]
    fn motion_services_should_name_the_built_in_one_once() {
        let resources = [resource(MOTION, "builtin"), resource(MOTION, "a-planner")];

        assert_eq!(motion_services(&resources), ["a-planner", "builtin"]);
    }

    #[tokio::test]
    async fn each_should_say_what_a_service_that_refused_answered() {
        let ended = each(
            vec!["builtin".to_owned(), "other".to_owned()],
            Duration::from_secs(1),
            |service| async move {
                if service == "other" {
                    Err(MachineError::Call {
                        method: "DoCommand".to_owned(),
                        reason: "unknown command".to_owned(),
                    })
                } else {
                    Ok(())
                }
            },
        )
        .await;

        assert_eq!(
            ended,
            [
                TeleopEnded {
                    service: "builtin".to_owned(),
                    problem: None
                },
                TeleopEnded {
                    service: "other".to_owned(),
                    problem: Some("DoCommand failed: unknown command".to_owned())
                },
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn each_should_give_up_on_a_service_that_does_not_answer_in_time() {
        let asked = tokio::time::Instant::now();

        let ended = each(
            vec!["quick".to_owned(), "stuck".to_owned()],
            Duration::from_millis(500),
            |service| async move {
                if service == "stuck" {
                    std::future::pending::<()>().await;
                }
                Ok(())
            },
        )
        .await;

        assert_eq!(asked.elapsed(), Duration::from_millis(500));
        assert_eq!(
            ended
                .iter()
                .map(|t| t.problem.as_deref())
                .collect::<Vec<_>>(),
            [None, Some("did not answer within 500 ms")]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn each_should_ask_every_service_at_once() {
        let asked = tokio::time::Instant::now();

        each(
            vec!["a".to_owned(), "b".to_owned(), "c".to_owned()],
            Duration::from_secs(1),
            |_| async {
                tokio::time::sleep(Duration::from_millis(300)).await;
                Ok(())
            },
        )
        .await;

        assert_eq!(asked.elapsed(), Duration::from_millis(300));
    }
}
