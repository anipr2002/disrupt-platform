//! Types generated from the draw service's definitions under `proto/` (see `build.rs`).
//!
//! The module tree mirrors the protobuf packages because generated code refers to
//! other packages by relative paths such as `super::super::viam::common::v1`.

#![allow(
    missing_docs,
    dead_code,
    clippy::all,
    reason = "generated code, of which this crate uses a part"
)]

pub mod viam {
    pub mod common {
        pub mod v1 {
            include!(concat!(env!("OUT_DIR"), "/viam.common.v1.rs"));
        }
    }
}

pub mod draw {
    pub mod v1 {
        include!(concat!(env!("OUT_DIR"), "/draw.v1.rs"));
    }
}
