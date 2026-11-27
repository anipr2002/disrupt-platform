#!/usr/bin/env bash
# Start the simulated G1 and a viam-server that drives it through erh/viam-unitree,
# as on the robot's own computer. Connect Disrupt to localhost:$PORT (default 18140).
# Stop both with Ctrl-C.
#
#   scripts/g1-sim/run.sh             MuJoCo's window, robot standing
#   scripts/g1-sim/run.sh --headless  no window
#   scripts/g1-sim/run.sh --start damp
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
T="$ROOT/target/g1-sim"
PORT="${PORT:-18140}"
IFACE="${IFACE:-$([ "$(uname)" = Darwin ] && echo lo0 || echo lo)}"
VIAM_SERVER="${VIAM_SERVER:-viam-server}"

[ -x "$T/viam-unitree/bin/viam-unitree" ] || { echo "run: build first with scripts/g1-sim/setup.sh" >&2; exit 1; }

HEADLESS=0
for a in "$@"; do [ "$a" = --headless ] && HEADLESS=1; done

"$T/venv/bin/python" "$ROOT/scripts/g1-sim/machine.py" --port "$PORT" --interface "$IFACE" \
  --driver "$T/viam-unitree/bin/viam-unitree" --disrupt "$ROOT/target/robot-module/disrupt-robot" \
  > "$T/machine.json"

SIM=""
VS=""
cleanup() { kill $SIM $VS 2>/dev/null || true; wait 2>/dev/null || true; }
trap cleanup EXIT INT TERM

cd "$ROOT/scripts/g1-sim"
if [ "$HEADLESS" = 1 ] || [ "$(uname)" != Darwin ]; then
  PY="$T/venv/bin/python"
else
  PY="$T/venv/bin/mjpython" # macOS shows MuJoCo's window only under mjpython
fi
"$PY" sim.py --scene "$T/unitree_mujoco/unitree_robots/g1/scene_29dof.xml" --interface "$IFACE" "$@" &
SIM=$!

"$VIAM_SERVER" -config "$T/machine.json" -log-file "$T/viam-server.log" >/dev/null 2>&1 &
VS=$!
echo "run: viam-server on localhost:$PORT, log in $T/viam-server.log"

# macOS's bash has no wait -n: stop when either one ends.
while kill -0 "$SIM" 2>/dev/null && kill -0 "$VS" 2>/dev/null; do sleep 0.5; done
