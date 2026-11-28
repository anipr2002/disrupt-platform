# Foxglove's own schemas

Copied from the Foxglove SDK (`github.com/foxglove/foxglove-sdk`, tag `sdk/v0.31.0`,
commit `fe4b7159`, `schemas/`), under its MIT licence (`LICENSE` here). The SDK's Rust
crate, a dev-dependency, writes the messages the tests read with them.

- `jsonschema/`: the JSON Schemas Foxglove publishes for its messages. The SDK's serde
  encoding writes bytes as base64, as these schemas say, but enums by name, where these
  schemas say a number.
