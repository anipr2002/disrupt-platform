# FlatBuffers written by flatc

`generate.sh` compiles each schema to a reflection schema with flatc 25.12.19, FlatBuffers'
own compiler (`flatc --schema -b --bfbs-builtins --bfbs-comments`), and writes each `.json`
message as a flatbuffer with it (`flatc -b`). The `.bfbs` and `.bin` files are what it
wrote; the tests read them.

- `test.fbs`: every scalar type, defaults, optional scalars (`= null`), a deprecated
  field, an enum, structs with fixed arrays and a nested struct, vectors of scalars,
  bytes, strings, structs and unions, a union, a table holding its own type, and a table
  whose field ids are given out of order. `everything.json` sets nearly all of it,
  `empty.json` nothing, `reordered.json` is a `test.Reordered`. `test.Node` is a tree the
  tests build by hand, to point at the same tables over and over, which flatc never does.
- `../foxglove/flatbuffer/`: Foxglove's own `.fbs` files for `RawImage` and `SceneUpdate`
  and everything they include, with a message of each.

flatc is not installed here; its release for macOS is at
`github.com/google/flatbuffers/releases` (`Mac.flatc.binary.zip`).
