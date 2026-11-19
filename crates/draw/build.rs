//! Generates Rust types for the draw service of Viam's visualizer, from the
//! definitions vendored under `proto/`. Uses a protobuf compiler written in Rust, so
//! building needs no `protoc`.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let descriptors = protox::compile(["draw/v1/service.proto"], ["proto/viam", "proto"])?;
    prost_build::Config::new()
        // The definitions' comments hold examples in other languages, which rustdoc
        // would try to run as Rust tests.
        .disable_comments(["."])
        // Point and line data arrive as large byte fields; `Bytes` takes them without a copy.
        .bytes(["."])
        .compile_fds(descriptors)?;
    println!("cargo:rerun-if-changed=proto");
    Ok(())
}
