//! Types generated from Viam's API definitions under `proto/` (see `build.rs`).
//!
//! The module tree mirrors the protobuf packages because generated code refers to
//! other packages by relative paths such as `super::super::common::v1`.

#![allow(
    missing_docs,
    dead_code,
    clippy::all,
    reason = "generated code, of which this crate uses a small part"
)]

pub mod google {
    pub mod api {
        include!(concat!(env!("OUT_DIR"), "/google.api.rs"));
    }
}

pub mod opentelemetry {
    pub mod proto {
        pub mod common {
            pub mod v1 {
                include!(concat!(
                    env!("OUT_DIR"),
                    "/opentelemetry.proto.common.v1.rs"
                ));
            }
        }
        pub mod resource {
            pub mod v1 {
                include!(concat!(
                    env!("OUT_DIR"),
                    "/opentelemetry.proto.resource.v1.rs"
                ));
            }
        }
        pub mod trace {
            pub mod v1 {
                include!(concat!(env!("OUT_DIR"), "/opentelemetry.proto.trace.v1.rs"));
            }
        }
    }
}

pub mod viam {
    pub mod app {
        pub mod data {
            pub mod v1 {
                include!(concat!(env!("OUT_DIR"), "/viam.app.data.v1.rs"));
            }
        }
        pub mod datasync {
            pub mod v1 {
                include!(concat!(env!("OUT_DIR"), "/viam.app.datasync.v1.rs"));
            }
        }
        pub mod packages {
            pub mod v1 {
                include!(concat!(env!("OUT_DIR"), "/viam.app.packages.v1.rs"));
            }
        }
    }
    pub mod common {
        pub mod v1 {
            include!(concat!(env!("OUT_DIR"), "/viam.common.v1.rs"));
        }
    }
    pub mod robot {
        pub mod v1 {
            include!(concat!(env!("OUT_DIR"), "/viam.robot.v1.rs"));
        }
    }
    pub mod component {
        pub mod arm {
            pub mod v1 {
                include!(concat!(env!("OUT_DIR"), "/viam.component.arm.v1.rs"));
            }
        }
        pub mod base {
            pub mod v1 {
                include!(concat!(env!("OUT_DIR"), "/viam.component.base.v1.rs"));
            }
        }
        pub mod board {
            pub mod v1 {
                include!(concat!(env!("OUT_DIR"), "/viam.component.board.v1.rs"));
            }
        }
        pub mod button {
            pub mod v1 {
                include!(concat!(env!("OUT_DIR"), "/viam.component.button.v1.rs"));
            }
        }
        pub mod camera {
            pub mod v1 {
                include!(concat!(env!("OUT_DIR"), "/viam.component.camera.v1.rs"));
            }
        }
        pub mod encoder {
            pub mod v1 {
                include!(concat!(env!("OUT_DIR"), "/viam.component.encoder.v1.rs"));
            }
        }
        pub mod gantry {
            pub mod v1 {
                include!(concat!(env!("OUT_DIR"), "/viam.component.gantry.v1.rs"));
            }
        }
        pub mod gripper {
            pub mod v1 {
                include!(concat!(env!("OUT_DIR"), "/viam.component.gripper.v1.rs"));
            }
        }
        pub mod inputcontroller {
            pub mod v1 {
                include!(concat!(
                    env!("OUT_DIR"),
                    "/viam.component.inputcontroller.v1.rs"
                ));
            }
        }
        pub mod motor {
            pub mod v1 {
                include!(concat!(env!("OUT_DIR"), "/viam.component.motor.v1.rs"));
            }
        }
        pub mod movementsensor {
            pub mod v1 {
                include!(concat!(
                    env!("OUT_DIR"),
                    "/viam.component.movementsensor.v1.rs"
                ));
            }
        }
        pub mod powersensor {
            pub mod v1 {
                include!(concat!(
                    env!("OUT_DIR"),
                    "/viam.component.powersensor.v1.rs"
                ));
            }
        }
        pub mod servo {
            pub mod v1 {
                include!(concat!(env!("OUT_DIR"), "/viam.component.servo.v1.rs"));
            }
        }
        pub mod switch {
            pub mod v1 {
                include!(concat!(env!("OUT_DIR"), "/viam.component.switch.v1.rs"));
            }
        }
    }
    pub mod service {
        pub mod shell {
            pub mod v1 {
                include!(concat!(env!("OUT_DIR"), "/viam.service.shell.v1.rs"));
            }
        }
        pub mod vision {
            pub mod v1 {
                include!(concat!(env!("OUT_DIR"), "/viam.service.vision.v1.rs"));
            }
        }
    }
}
