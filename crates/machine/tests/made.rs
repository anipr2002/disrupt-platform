//! Machines this app makes: a configuration written into its folder, run by a real
//! viam-server.

mod support;

use std::sync::Arc;
use std::time::Duration;

use disrupt_engine::Engine;
use disrupt_machine::{Connector, MadeMachines, Parts, State};
use support::eventually;

const SOON: Duration = Duration::from_secs(20);

#[tokio::test(flavor = "multi_thread")]
async fn a_machine_made_with_simulated_parts_should_run_with_every_part_working() {
    let dir = tempfile::tempdir().expect("temporary folder");
    let machines = MadeMachines::at(dir.path());
    let made = machines.make("simulated", Parts::Simulated).expect("made");
    let connector = Connector::new(Arc::new(Engine::new(1)), Duration::from_secs(10));

    connector
        .run(&made.config)
        .await
        .expect("starts viam-server");

    assert!(
        eventually(SOON, || {
            let status = connector.status();
            status.state == State::Connected
                && made
                    .components
                    .iter()
                    .all(|name| status.resources.iter().any(|r| &r.name == name))
        })
        .await,
        "status is {:?}",
        connector.status()
    );
    // Every part answers when read: a failed read would have left a problem by now.
    tokio::time::sleep(Duration::from_secs(1)).await;
    let failing: Vec<_> = connector
        .status()
        .resources
        .into_iter()
        .filter(|resource| resource.problem.is_some())
        .collect();
    assert!(failing.is_empty(), "{failing:?}");
}
