#!/bin/sh
# Writes the reflection schema (.bfbs) of Foxglove's CompressedPointCloud and a message of
# it, with flatc, FlatBuffers' own compiler: the message holds ../../draco/sdk-kdtree-12.drc.
# Run from this folder with flatc 25.12.19 on the PATH, or with FLATC set to it:
#
#   FLATC=/path/to/flatc ./generate.sh
set -eu
FLATC=${FLATC:-flatc}
python3 -I - <<'PY'
import json
payload = open("../../draco/sdk-kdtree-12.drc", "rb").read()
message = {
    "timestamp": {"sec": 1700000000, "nsec": 5},
    "frame_id": "lidar",
    "pose": {
        "position": {"x": 1.0, "y": 2.0, "z": 3.0},
        "orientation": {"x": 0.0, "y": 0.0, "z": 0.0, "w": 1.0},
    },
    "data": list(payload),
    "format": "draco",
}
open("compressed_point_cloud.json", "w").write(json.dumps(message) + "\n")
PY
$FLATC --schema -b --bfbs-builtins --bfbs-comments -o . CompressedPointCloud.fbs
$FLATC -b -o . CompressedPointCloud.fbs compressed_point_cloud.json
