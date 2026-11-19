//! A real program drawing with Viam's own visualizer client (`tests/program`), pointed at
//! the listener by `DRAW_SERVICE_PORT` as a person would point it at a moved visualizer.
//! Needs `go` on the `PATH`, and the internet the first time, to fetch the client.

#![allow(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

mod support;

use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use disrupt_draw::{Entity, Pose, Shape};
use support::listening;

/// The program, built once per test run into `target/draw-program`.
fn program() -> PathBuf {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT
        .get_or_init(|| {
            let root = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
            let program = root.join("target/draw-program/draw-program");
            let built = Command::new("go")
                .args(["build", "-o"])
                .arg(&program)
                .arg(".")
                .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/program"))
                .status()
                .unwrap_or_else(|error| {
                    panic!("could not run go ({error}); this test needs Go to build its program")
                });
            assert!(built.success(), "tests/program did not build");
            program.canonicalize().expect("the program was built")
        })
        .clone()
}

/// What the program printed, and whether it succeeded.
struct Ran {
    ok: bool,
    out: String,
    took: Duration,
}

async fn draw(port: u16, args: &[&str]) -> Ran {
    let program = program();
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    tokio::task::spawn_blocking(move || {
        let started = Instant::now();
        let output = Command::new(program)
            .args(&args)
            .env("DRAW_SERVICE_PORT", port.to_string())
            .output()
            .expect("the program runs");
        Ran {
            ok: output.status.success(),
            out: format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ),
            took: started.elapsed(),
        }
    })
    .await
    .expect("the program finished")
}

fn named<'a>(entities: &'a [Entity], name: &str) -> &'a Entity {
    entities
        .iter()
        .find(|e| e.name == name)
        .unwrap_or_else(|| panic!("nothing called {name} in {entities:#?}"))
}

#[tokio::test]
async fn viams_client_should_draw_a_box_a_cloud_and_a_line_where_it_said() {
    let (drawings, port) = listening().await;

    let ran = draw(port, &["-parent", "arm1", "box", "cloud", "line"]).await;

    assert!(ran.ok, "{}", ran.out);
    let entities = drawings.since(None).expect("drawn").entities;
    assert_eq!(entities.len(), 3);

    let bench = named(&entities, "bench box");
    assert_eq!(
        (
            bench.parent.as_str(),
            &bench.shape,
            bench.colours.as_slice()
        ),
        (
            "arm1",
            &Shape::Box {
                x: 200.0,
                y: 100.0,
                z: 50.0
            },
            &[255, 0, 255][..]
        )
    );
    // Viam's client puts a geometry's own pose in its centre.
    assert_eq!(
        (bench.pose, bench.center.x, bench.center.z),
        (Pose::ORIGIN, 100.0, 50.0)
    );

    let sheet = named(&entities, "sheet");
    assert_eq!(
        sheet.shape,
        Shape::Points {
            count: 1000,
            total: 1000,
            size: None
        }
    );
    let (_, cloud) = drawings.cloud(&sheet.uuid).expect("its points");
    let points = cloud.points();
    // Cyan, each point's own, from the cloud.
    assert_eq!(points.colours.as_ref().map(|c| c[0]), Some([0, 255, 255]));
    // Sent in metres; 300 mm up.
    assert!(points.positions.iter().all(|p| (p[2] - 0.3).abs() < 1e-6));

    let path = named(&entities, "path");
    assert_eq!(
        (&path.shape, path.colours.as_slice()),
        (
            &Shape::Line {
                positions: vec![0.0, 0.0, 0.0, 100.0, 100.0, 0.0, 200.0, 0.0, 100.0],
                width: 5.0,
                dot_size: 10.0
            },
            &[255, 128, 0][..]
        )
    );
}

#[tokio::test]
async fn viams_client_should_replace_what_it_draws_again_under_the_same_name() {
    let (drawings, port) = listening().await;

    let first = draw(port, &["box"]).await;
    let second = draw(port, &["box"]).await;

    assert!(first.ok && second.ok, "{}{}", first.out, second.out);
    assert_eq!(first.out, second.out, "the same id both times");
    assert_eq!(drawings.count(), 1);
}

#[tokio::test]
async fn viams_client_should_send_a_cloud_in_chunks_that_arrives_whole() {
    let (drawings, port) = listening().await;

    let ran = draw(port, &["-points", "2500", "-chunk", "1000", "cloud"]).await;

    assert!(ran.ok, "{}", ran.out);
    let sheet = drawings.since(None).expect("drawn").entities.remove(0);
    assert_eq!(
        sheet.shape,
        Shape::Points {
            count: 2500,
            total: 2500,
            size: Some(10.0)
        }
    );
}

#[tokio::test]
async fn viams_client_should_take_everything_away_with_remove_all() {
    let (drawings, port) = listening().await;
    assert!(draw(port, &["box", "line"]).await.ok);

    let ran = draw(port, &["clear"]).await;

    assert!(ran.ok, "{}", ran.out);
    assert_eq!(drawings.count(), 0);
}

#[tokio::test]
async fn viams_client_should_fail_at_once_and_clearly_with_a_cloud_too_large_for_one_call() {
    let (drawings, port) = listening().await;

    // About 36 MB of coloured points, over the 32 MiB a call may carry.
    let ran = draw(port, &["-points", "2250000", "cloud"]).await;

    assert!(!ran.ok, "{}", ran.out);
    assert!(
        ran.out.contains("resource_exhausted") && ran.out.contains("in chunks"),
        "{}",
        ran.out
    );
    assert_eq!(drawings.count(), 0);
    // Building the cloud takes the program seconds; refusing it must add none.
    eprintln!("the program took {:?}", ran.took);
}
