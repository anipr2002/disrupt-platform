//! Generates Rust types for the parts of Viam's API this crate speaks, from the
//! definitions vendored under `proto/`. Uses a protobuf compiler written in Rust, so
//! building needs no `protoc`.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let files = [
        "viam/robot/v1/robot.proto",
        "viam/component/arm/v1/arm.proto",
        "viam/component/base/v1/base.proto",
        "viam/component/board/v1/board.proto",
        "viam/component/button/v1/button.proto",
        // Named as the vision service's definition imports it, so it is read once.
        "component/camera/v1/camera.proto",
        "viam/component/encoder/v1/encoder.proto",
        "viam/component/gantry/v1/gantry.proto",
        "viam/component/gripper/v1/gripper.proto",
        "viam/component/inputcontroller/v1/input_controller.proto",
        "viam/component/motor/v1/motor.proto",
        "viam/component/movementsensor/v1/movementsensor.proto",
        "viam/component/powersensor/v1/powersensor.proto",
        "viam/component/sensor/v1/sensor.proto",
        "viam/component/servo/v1/servo.proto",
        "viam/component/switch/v1/switch.proto",
        "viam/service/shell/v1/shell.proto",
        "service/vision/v1/vision.proto",
    ];
    let descriptors = protox::compile(files, ["proto/viam", "proto"])?;
    prost_build::Config::new()
        // The definitions' comments hold examples in other languages, which rustdoc
        // would try to run as Rust tests.
        .disable_comments(["."])
        .compile_fds(descriptors)?;
    println!("cargo:rerun-if-changed=proto");
    Ok(())
}
