# F4: layouts and logic

**Outcome.** A person opens the layout file their team uses in Foxglove and sees the same
panels with the same settings. They write message paths with filters and functions, set
variables, write user scripts in TypeScript, and install the extensions they already use.

## Layouts

- Foxglove's layout file is JSON: each panel's settings by id (`"Plot!abc"`), the tiling
  tree, global variables, user scripts and playback settings. It reads into today's
  Dashboards (splits and tab stacks) and writes back, unchanged where nothing changed.
  A panel or setting we do not have yet is kept as it was and shown as such, never
  dropped. *Built* in `crates/layouts` (2026-11-29), not yet in the app: 15 real layouts,
  4 of them Foxglove's own, open and save back byte for byte where nothing changed. Until
  dashboards can hold them, a panel with no kind here is left out of the dashboard and
  put back beside its neighbour on saving (a placeholder kind would keep its tile), Tab
  panels whose tabs hold splits show one panel per tab with no titles, and panels past a
  dashboard's 32 are kept but not shown. A Raw Messages panel of a field or a filtered
  part of a message is not shown yet.
- Layouts are kept per person on this computer, in folders, with history; shared layouts
  come from the platform (F6). Generating a layout for the open data, as Foxglove 3.2
  does, follows.

## Message paths (FoxQL)

The whole grammar Foxglove documents: fields and indexes (negative too), slices that map
over arrays, filters with comparison operators, strings, enums and variables, and chains
of functions (`@abs` and the rest, `@add(n)`, `@norm`, `@rpy`, `@quat`, and for plots
`@delta`, `@derivative`, `@integral`, `@timedelta`).

One parser and evaluator, in Rust, in `crates/paths` (built for ROS 1 and CDR,
2026-11-29; compiled readers for protobuf, JSON and FlatBuffers to come). A path is
compiled against the schema once and then reads bytes straight to values
(`architecture.md`). The UI checks what a person types by asking Rust, so autocompletion
of fields comes from the real schema.

## Variables

Strings, numbers, booleans, arrays and maps, set from the side panel, the 3D panel's
selection, the Variable Slider and extensions; used in paths, filters and settings.
Changing one redraws what uses it and nothing else.

## User scripts

TypeScript that turns input topics into an output topic, kept in the layout, with types
generated from the open data's schemas and Foxglove's. Where they run decides their
speed, and is decided when F4 starts, measured:

- in a worker in the webview, closest to Foxglove (familiar debugging, but each message
  crosses from Rust as a decoded object); or
- in a JavaScript engine embedded in Rust beside the data, which never sends a message
  across and can run on the decoding threads.

Either way a script cannot reach the network or the file system, and a slow one is said
to be slow in the performance view rather than freezing the app.

## Extensions

- **`.foxe` files** (a zip with `package.json` and a CommonJS bundle calling
  `activate(context)`) install from a file or a registry, with the same API surface as
  `@foxglove/extension` 3.6: custom panels, message converters (schema and topic
  converters), topic aliases, and the experimental user-script utilities and video
  decoders. Panels run sandboxed, each in a frame of its own, against a shim of
  Foxglove's panel context (render state, subscribe, message ranges, publish, services,
  parameters, variables, seek, settings tree). Existing community extensions are the test.
- **WASM data loaders** (Foxglove's `foxglove_data_loader` interface) run in Rust under
  `wasmtime`, outside the webview, at native speed.
- Organisation extensions come from the platform (F6).

## Done when

- Ten real layouts from Foxglove users (the docs' examples and public repositories) open
  with the same panels and settings, and save back byte for byte where nothing changed.
- Every example in Foxglove's FoxQL documentation gives the same value here.
- A user script from Foxglove's templates runs unchanged; the cost per message is
  recorded for both places it could run.
- Three published community extensions (a panel, a converter, a data loader) work
  unchanged.
