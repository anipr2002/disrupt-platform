//! What a URDF reads as, and where each link lands: the robot at rest, or with every
//! moving joint at one position, fed through a transform buffer and placed in its root.
//!
//! cargo run -p disrupt-urdf --example robot -- <robot.urdf> [position]

use std::error::Error;

use disrupt_transforms::{Buffer, Kind, Placement};
use disrupt_urdf::{Geometry, Sources, parse, resolve};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let path = args.next().ok_or("give a URDF file")?;
    let position: Option<f64> = args.next().map(|p| p.parse()).transpose()?;
    let text = std::fs::read_to_string(&path)?;
    let robot = parse(&text)?;
    println!(
        "{}: {} links, {} joints, root {}",
        robot.name,
        robot.links.len(),
        robot.joints.len(),
        robot.root().map_or("none", |l| l.name.as_str())
    );
    for warning in &robot.warnings {
        println!("  warning: {warning}");
    }

    let url = format!("file://{}", std::fs::canonicalize(&path)?.display());
    let package_path = std::env::var("ROS_PACKAGE_PATH").ok();
    let sources = Sources {
        urdf_url: Some(&url),
        bridge_assets: true,
        ros_package_path: package_path.as_deref(),
    };
    if let Some(Geometry::Mesh { filename, .. }) = robot
        .links
        .iter()
        .flat_map(|l| &l.visuals)
        .map(|v| &v.geometry)
        .find(|g| matches!(g, Geometry::Mesh { .. }))
    {
        println!(
            "  first mesh {filename} → {:?}",
            resolve(filename, &sources)
        );
    }

    let mut buffer = Buffer::new();
    for t in robot.static_transforms(0) {
        buffer.insert(&t, Kind::Static)?;
    }
    let moving = match position {
        Some(q) => robot.transforms(
            robot
                .joints
                .iter()
                .filter(|j| j.kind.moves())
                .map(|j| (j.name.as_str(), q)),
            1,
        ),
        None => robot.rest_transforms(1),
    };
    for t in &moving {
        buffer.insert(t, Kind::Dynamic)?;
    }
    let root = robot
        .root()
        .and_then(|l| buffer.frame(&l.name))
        .ok_or("no root frame")?;
    let mut placement = Placement::new();
    buffer.place(root, 1, i64::MAX, &mut placement);
    for (frame, place) in placement.iter() {
        let name = buffer.name(frame).map_or("?", |n| n);
        match place {
            Ok(t) => println!(
                "  {name:<32} {:>8.4} {:>8.4} {:>8.4}",
                t.translation[0], t.translation[1], t.translation[2]
            ),
            Err(why) => println!("  {name:<32} not placed: {why:?}"),
        }
    }
    Ok(())
}
