//! A camera's lens through a real viam-server: what the camera reports, or else what
//! its configuration holds, as a module's camera that reports none is drawn from.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

mod support;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use disrupt_engine::Engine;
use disrupt_machine::{Connector, LensIntrinsics, State};
use support::eventually;

const SOON: Duration = Duration::from_secs(30);

/// A configuration file in a folder of its own, removed when dropped.
struct Machine {
    dir: PathBuf,
    path: PathBuf,
}

impl Machine {
    /// Disrupt's clock camera, which reports no lens, with one in its configuration.
    fn with_clock_camera() -> Self {
        let port = free_port();
        let dir = std::env::temp_dir().join(format!("disrupt-lens-{port}"));
        std::fs::create_dir_all(&dir).expect("the temporary folder is writable");
        let path = dir.join("machine.json");
        let config = serde_json::json!({
            "network": { "bind_address": format!("localhost:{port}") },
            "modules": [{
                "type": "local",
                "name": "disrupt",
                "executable_path": support::robot_module(),
            }],
            "components": [{
                "name": "head",
                "api": "rdk:component:camera",
                "model": "disrupt:sim:clockcamera",
                "attributes": {
                    "intrinsic_parameters": {
                        "width_px": 640, "height_px": 360,
                        "fx": 468.9, "fy": 468.9, "ppx": 319.5, "ppy": 179.5
                    },
                    "distortion_parameters": { "rk1": -0.05 }
                }
            }]
        });
        std::fs::write(&path, config.to_string()).expect("writes");
        Self { dir, path }
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
    listener.local_addr().expect("an address").port()
}

#[tokio::test(flavor = "multi_thread")]
async fn camera_lens_should_take_the_configured_lens_of_a_camera_that_reports_none() {
    let machine = Machine::with_clock_camera();
    let connector = Connector::new(Arc::new(Engine::new(1)), Duration::from_secs(10));
    connector
        .run(&machine.path)
        .await
        .expect("starts viam-server");
    assert!(
        eventually(SOON, || {
            let status = connector.status();
            status.state == State::Connected && status.resources.iter().any(|r| r.name == "head")
        })
        .await,
        "status is {:?}",
        connector.status()
    );

    let lens = connector.camera_lens("head").await.expect("a lens");

    assert_eq!(
        lens.intrinsics,
        Some(LensIntrinsics {
            width_px: 640,
            height_px: 360,
            fx: 468.9,
            fy: 468.9,
            ppx: 319.5,
            ppy: 179.5,
        })
    );
    assert_eq!(
        lens.distortion.map(|d| d.parameters),
        Some(vec![-0.05, 0.0, 0.0, 0.0, 0.0])
    );
}
