# Vendored API definitions

Copied unchanged so that building needs no network and no `protoc`; `build.rs`
compiles them with a protobuf compiler written in Rust.

| Folder | Source | Licence |
|---|---|---|
| `draw/v1/` (`service`, `drawing`, `metadata`, `scene`) | [viamrobotics/visualization](https://github.com/viamrobotics/visualization) at `ec76f29c2c7258342e8c8368de0c5679a42a4fed` (2026-11-19), `protos/draw/v1/` | MIT, `draw/LICENSE`, the licence file at the root of that repository at that commit. Its `package.json` says Apache-2.0, which covers the npm package; both are permissive |
| `viam/common/v1/common.proto` | Viam's API, from its Go module `go.viam.com/api` v0.1.606, the version that commit of the visualizer builds against; identical to `crates/machine/proto/viam/common/v1/common.proto` | Apache 2.0, `viam/LICENSE` |

The visualizer's own `snapshot.proto` and `transforms.proto` are not copied: the draw
service does not use them. To update, copy the same files from a newer commit and run
`cargo test -p disrupt-draw`, which drives the listener with Viam's own Go client.
