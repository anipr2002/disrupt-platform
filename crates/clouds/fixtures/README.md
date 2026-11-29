# Draco clouds written by real encoders, and what Foxglove's app makes of them

Kept small: 256 points each, a few kilobytes.

## `draco/`: payloads

- `sdk-*.drc`: the Foxglove SDK's own encoder. `sdk-writer/` holds its `encode_draco`
  unchanged (foxglove-sdk `a1f0d77`, `rust/foxglove/src/draco.rs`, MIT, `LICENSE-foxglove-sdk`)
  on the draco-core its lockfile pins, 2.0.0, since the `foxglove` crate builds it only
  with remote access, which brings WebRTC. A small spinning lidar, `x y z intensity`
  (float32) and `ring` (uint16):
  - `sdk-kdtree-12`: the SDK's defaults, kd-tree at 12 bits;
  - `sdk-sequential-12`: sequential at 12 bits;
  - `sdk-lossless`: lossless, with a float64 `range` as well; `sdk-lossless.input.bin` is
    the points that went in;
  - `sdk-empty`: no points.
- `google-*.drc`: Google's C++ Draco, through DracoPy 2.2.0 (`dracopy.py`). The same lidar
  with a colour (three uint8 components) and a uint16 intensity named in metadata, as the
  SDK names fields:
  - `google-sequential-{11,12,14,16}` and `google-kdtree-{11,12,14,16}`;
  - `google-float-intensity`: a float32 intensity, which Google's encoder cannot put in the
    kd-tree unquantized, so it codes the cloud sequentially;
  - `google-names`: the attributes Foxglove's app names for itself: a colour with alpha,
    names to trim and to make unique, one with no name and three components, one of five;
  - `google-mesh` and `google-kdtree-12-truncated`: what the app refuses.
- `empty.drc`: no bytes at all, which the app reads as a cloud with no fields.

To write them again:

```sh
cargo run --manifest-path crates/clouds/fixtures/sdk-writer/Cargo.toml -- crates/clouds/fixtures/draco
uv run --no-project --with DracoPy==2.2.0 --with numpy==2.3.5 python -I \
    crates/clouds/fixtures/dracopy.py crates/clouds/fixtures/draco
```

Both are deterministic: running them again gives the same bytes.

## `expected/`: what Foxglove's app makes of each

`expected.mjs` decodes every payload with draco3d 1.5.7, whose `draco_decoder.wasm` is byte
for byte the WebAssembly Foxglove's app ships for this, and packs it as the app's worker
does, written out readably from the app's bundle. For each payload it writes
`<name>.json` (the stride and fields, or the error it was refused with) and `<name>.bin`
(the points):

```sh
npm install --prefix "$TMP/draco3d" draco3d@1.5.7
DRACO3D="$TMP/draco3d/node_modules/draco3d" node crates/clouds/fixtures/expected.mjs \
    crates/clouds/fixtures/draco crates/clouds/fixtures/expected
```

On 2026-11-29 the app's own worker (`WorkerCompressedPointCloudDecoder.worker-DHPkl4iP.js`,
given the WebAssembly's bytes and asked to `decode` directly rather than over a message
port) was run on every payload in node, and gave the same fields, strides, bytes and errors
as `expected.mjs` for all of them.

Two payloads the app refuses are read by this crate, and its tests say why:
`sdk-lossless` (its float64 field: Google's JavaScript binding cannot hand float64 values
over) and `sdk-empty` (Google's decoder fails on draco-core's coding of an empty integer
attribute).

## `schemas/`: the message in each encoding

Foxglove's own schemas for `CompressedPointCloud` and what it includes, copied from the
Foxglove SDK (`a1f0d77`, `schemas/`, MIT, `LICENSE-foxglove-sdk`):

- `jsonschema/`: its JSON Schema, which marks `data` as base64. The tests read the message
  the SDK's Rust crate writes with serde, and its protobuf through the SDK's own encoder.
- `flatbuffer/`: its `.fbs` files, compiled to `.bfbs` by flatc 25.12.19, and
  `compressed_point_cloud.bin`, which flatc wrote from the `.json` beside it, holding
  `sdk-kdtree-12` (`generate.sh`).
- `omgidl/`: its OMG IDL files, which the tests put together as one text, as a channel
  sends it.
- `ros2/CompressedPointCloud.msg`: `foxglove_msgs/msg/CompressedPointCloud` as a bridge
  sends it: the SDK's `.msg`, then the definitions it uses as foxglove_bridge sent them from
  ROS 2 Jazzy (copied from `crates/decode/fixtures/ros2/fixture_pose/schema`).

The CDR messages, for both, are written in the tests by the `cdr` crate, which the SDK uses
for its OMG IDL types.
