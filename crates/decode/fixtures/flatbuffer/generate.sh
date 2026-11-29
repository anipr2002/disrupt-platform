#!/bin/sh
# Writes the reflection schemas (.bfbs) and messages (.bin) the FlatBuffers tests read, with
# flatc, FlatBuffers' own compiler. Run from this folder with flatc 25.12.19 on the PATH, or
# with FLATC set to it:
#
#   FLATC=/path/to/flatc ./generate.sh
set -eu
FLATC=${FLATC:-flatc}
SCHEMA="--schema -b --bfbs-builtins --bfbs-comments"

# This folder's own schema: every kind of field, a union, structs with arrays.
$FLATC $SCHEMA -o . test.fbs
$FLATC -b -o . test.fbs everything.json empty.json
$FLATC -b --root-type test.Reordered -o . test.fbs reordered.json

# Foxglove's schemas, as an SDK user compiles them.
cd ../foxglove/flatbuffer
$FLATC $SCHEMA -o . RawImage.fbs SceneUpdate.fbs
$FLATC -b -o . RawImage.fbs raw_image.json
$FLATC -b -o . SceneUpdate.fbs scene_update.json
