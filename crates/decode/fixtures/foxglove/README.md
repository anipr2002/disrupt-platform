# Foxglove's own schemas

Copied from the Foxglove SDK (`github.com/foxglove/foxglove-sdk`, tag `sdk/v0.31.0`,
commit `fe4b7159`, `schemas/`), under its MIT licence (`LICENSE` here).

- `jsonschema/`: the JSON Schemas Foxglove publishes for its messages. The tests read
  messages the SDK's Rust crate (a dev-dependency) wrote with its serde encoding, which writes bytes as base64, as these schemas say, but enums by name, where these
  schemas say a number.
- `flatbuffer/`: Foxglove's `.fbs` files for `RawImage` and `SceneUpdate` and what they
  include, compiled to `.bfbs` by flatc, with a message of each that flatc wrote from the
  `.json` beside it (`../flatbuffer/generate.sh`).
- `omgidl/`: Foxglove's OMG IDL files for `RawImage` and `SceneUpdate` and what they
  include. The tests put them together as one text, as a channel sends it, and read a
  `RawImage` the `cdr` crate (which the SDK uses for these types) wrote.
