#!/usr/bin/env bash
# Fetch and build everything the simulated G1 needs, into target/g1-sim/:
# erh/viam-unitree (the real G1 driver, unchanged but for a macOS build fix and a lock
# on its lidar reader), Unitree's MuJoCo model of the G1, Unitree's Python SDK on
# CycloneDDS 0.10.2, and Disrupt's module for viam-server. Needs the internet the first time, cmake, go and uv.
# Safe to run again: each step is skipped when its output is there.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
T="$ROOT/target/g1-sim"
mkdir -p "$T"

VIAM_UNITREE=3e38c759748a765243143726c85d986cb3a88212
UNITREE_MUJOCO=1eb6642e3f3fdfb7fb13a9794fd6a2dd93ea0e7d
UNITREE_SDK2_PYTHON=814556d15970dd2ecf1c9984e845ca02ab07e206
CYCLONEDDS=0.10.2

fetch() { # repository, commit, directory
  if [ ! -d "$3/.git" ]; then
    git init -q "$3"
    git -C "$3" remote add origin "$1"
  fi
  if [ "$(git -C "$3" rev-parse -q --verify HEAD 2>/dev/null)" != "$2" ]; then
    git -C "$3" fetch -q --depth 1 origin "$2"
    git -C "$3" -c advice.detachedHead=false checkout -q -f FETCH_HEAD
  fi
}

for tool in cmake go uv git; do
  command -v "$tool" >/dev/null || { echo "setup: $tool is not on the PATH" >&2; exit 1; }
done

echo "== the G1 driver, erh/viam-unitree"
fetch https://github.com/erh/viam-unitree "$VIAM_UNITREE" "$T/viam-unitree"
if [ "$(uname)" = Darwin ] && [ ! -f "$T/viam-unitree/brainco_sys_darwin.go" ]; then
  # Its BrainCo hand driver uses Linux-only serial calls; nothing else differs. The
  # driver has no licence file, so no line of it is kept here: name the calls, and
  # give each system its own in macos/.
  sed -i '' -e 's/unix\.TCGETS/termiosGet/' -e 's/unix\.TCSETS/termiosSet/' \
    -e 's/| unix\.B460800/| cflagBaud460800/' -e 's/= unix\.B460800/= speedBaud460800/' \
    -e 's/_ = unix\.IoctlSetInt(h\.fd, unix\.TCFLSH, unix\.TCIOFLUSH)/flushSerial(h.fd)/' \
    "$T/viam-unitree/brainco_modbus.go"
  cp "$ROOT/scripts/g1-sim/macos/brainco_sys_darwin.go" "$ROOT/scripts/g1-sim/macos/brainco_sys_linux.go" "$T/viam-unitree/"
fi
# Its lidar reader lets two reads wait on the one DDS reader at once: the next scan
# wakes both, one takes it and the other fails at once with "take pointcloud2 timed
# out", which Disrupt meets whenever it shows a lidar's cloud and its picture together.
# The reader has a lock that only Close takes; take it for each read too.
if ! grep -A1 '^func (l \*LidarClient) Read(' "$T/viam-unitree/unitree.go" | grep -q 'l\.mu\.Lock()'; then
  perl -0pi -e 's/(\nfunc \(l \*LidarClient\) Read\(timeoutMs int\) \(\*PointCloud2, error\) \{\n)/$1\tl.mu.Lock()\n\tdefer l.mu.Unlock()\n/' \
    "$T/viam-unitree/unitree.go"
  grep -A1 '^func (l \*LidarClient) Read(' "$T/viam-unitree/unitree.go" | grep -q 'l\.mu\.Lock()' \
    || { echo "setup: the driver's lidar reader has changed; fix it by hand" >&2; exit 1; }
  rm -f "$T/viam-unitree/bin/viam-unitree"
fi
cp "$ROOT/scripts/g1-sim/driver/lidar_read_test.go" "$T/viam-unitree/disrupt_lidar_read_test.go"
if [ ! -x "$T/viam-unitree/bin/viam-unitree" ]; then
  (cd "$T/viam-unitree" && NPROC="$(getconf _NPROCESSORS_ONLN)" make build-go)
fi

echo "== Unitree's MuJoCo model of the G1"
fetch https://github.com/unitreerobotics/unitree_mujoco "$UNITREE_MUJOCO" "$T/unitree_mujoco"

echo "== CycloneDDS $CYCLONEDDS for Unitree's Python SDK"
if [ ! -f "$T/cyclonedds/lib/cmake/CycloneDDS/CycloneDDSConfig.cmake" ]; then
  if [ ! -d "$T/cyclonedds-src" ]; then
    git clone -q --depth 1 -b "$CYCLONEDDS" https://github.com/eclipse-cyclonedds/cyclonedds "$T/cyclonedds-src"
  fi
  cmake -S "$T/cyclonedds-src" -B "$T/cyclonedds-src/build" -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_INSTALL_PREFIX="$T/cyclonedds" -DBUILD_EXAMPLES=OFF -DBUILD_TESTING=OFF \
    -DENABLE_SSL=OFF -DENABLE_SECURITY=OFF -DENABLE_SHM=OFF -DCMAKE_POLICY_VERSION_MINIMUM=3.5 >/dev/null
  cmake --build "$T/cyclonedds-src/build" -j "$(getconf _NPROCESSORS_ONLN)" --target install >/dev/null
fi

echo "== Python: MuJoCo and Unitree's SDK"
fetch https://github.com/unitreerobotics/unitree_sdk2_python "$UNITREE_SDK2_PYTHON" "$T/unitree_sdk2_python"
if [ ! -x "$T/venv/bin/python" ]; then
  uv venv -q -p 3.11 "$T/venv"
fi
CYCLONEDDS_HOME="$T/cyclonedds" VIRTUAL_ENV="$T/venv" uv pip install -q \
  "cyclonedds==$CYCLONEDDS" "mujoco==4.0.1" "numpy==2.4.6" "pillow==12.0.0" -e "$T/unitree_sdk2_python"

echo "== Disrupt's module for viam-server"
(cd "$ROOT/modules/robot" && go build -o "$ROOT/target/robot-module/disrupt-robot" .)

echo "setup: done. Start the robot with scripts/g1-sim/run.sh"
