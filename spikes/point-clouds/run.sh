#!/usr/bin/env bash
# Runs the spike against a viam-server with fake cameras on port 18094.
# Usage: run.sh <out-dir>   (the clouds are saved there; results print as JSON lines)
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
out="$1"
mkdir -p "$out"
bin="${CARGO_TARGET_DIR:-$here/target}/release/point-clouds"

# A camera that reads a cloud from a file needs the file first: take one from the
# small fake camera, then start again with the file camera added.
sed "s#FILE_PCD#$out/small.pcd#" "$here/fake-camera.json" > "$out/config.json"
viam-server -config "$out/config.json" > "$out/viam.log" 2>&1 &
server=$!
trap 'kill $server 2>/dev/null || true' EXIT
until nc -z localhost 18094 2>/dev/null; do sleep 0.5; done
sleep 2
"$bin" localhost:18094 "$out" "${@:2}"
