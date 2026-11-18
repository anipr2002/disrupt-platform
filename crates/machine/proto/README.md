# Vendored API definitions

Copied unchanged so that building needs no network and no `protoc`; `build.rs`
compiles them with a protobuf compiler written in Rust.

| Folder | Source | Licence |
|---|---|---|
| `viam/` (`robot`, `common`, the components, the shell service, and the `app` files `robot` imports) | [viamrobotics/api](https://github.com/viamrobotics/api) at `6865716d1291cddc5de6a3047a0f969facfddcc8` (2026-11-12) | Apache 2.0, `viam/LICENSE` |
| `viam/service/vision/` | the same API, from its Go module `go.viam.com/api` v0.1.603, whose copies of the files above are identical to these | Apache 2.0, `viam/LICENSE` |
| `opentelemetry/` | the copy inside viamrobotics/api | Apache 2.0 |
| `google/api/` (`annotations`, `http`) | [googleapis/googleapis](https://github.com/googleapis/googleapis) | Apache 2.0, `google/LICENSE` |

To update, copy the same files from a newer checkout of viamrobotics/api and run
`cargo test -p disrupt-machine`, which talks to a real viam-server.
