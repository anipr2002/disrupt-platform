#!/usr/bin/env bash
# Rebuild the robot meshes the app ships, in apps/desktop/public/robots/, from the
# makers' own descriptions at pinned commits. Needs the internet, git and uv. The
# built files are committed; run this only to change them.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
T="$ROOT/target/robot-meshes"
OUT="$ROOT/apps/desktop/public/robots"
mkdir -p "$T" "$OUT"

# unitreerobotics/unitree_ros, BSD-3-Clause.
UNITREE_ROS=ed3803887b2690d445b534084df0c50d7507d76a
if [ ! -d "$T/unitree_ros/.git" ]; then
  git clone -q --filter=blob:none --no-checkout https://github.com/unitreerobotics/unitree_ros "$T/unitree_ros"
fi
git -C "$T/unitree_ros" sparse-checkout set robots/g1_description
git -C "$T/unitree_ros" -c advice.detachedHead=false checkout -q "$UNITREE_ROS"

uv run -q --python 3.11 --with numpy==2.4.6 --with fast-simplification==0.2.0 \
  python "$ROOT/scripts/robot-meshes/unitree_g1.py" \
  --urdf "$T/unitree_ros/robots/g1_description/g1_29dof.urdf" \
  --out "$OUT/unitree-g1-29dof.bin"

{
  echo "unitree-g1-29dof.bin is built from the meshes of the Unitree G1 in"
  echo "https://github.com/unitreerobotics/unitree_ros (robots/g1_description,"
  echo "commit $UNITREE_ROS) by scripts/robot-meshes/build.sh, under this licence:"
  echo
  git -C "$T/unitree_ros" show "$UNITREE_ROS:LICENSE"
} > "$OUT/NOTICE-unitree.txt"
