#!/bin/bash
# Runs a command once it holds a slot shared by every checkout on this Mac, so agents
# working at once take turns at heavy work (plan/parallel-work.md).
#
#   scripts/agents/slot.sh heavy -- cargo test --workspace
#   scripts/agents/slot.sh e2e -- pnpm test:e2e
#   scripts/agents/slot.sh ros -- cargo test -p disrupt-foxglove-ws --test ros_loss
#
# `heavy` and `e2e` are one lock, since neither may run beside the other; `ros` is its
# own. The lock is macOS's `lockf` on a file in $DISRUPT_SLOTS (default /tmp/disrupt-slots),
# held for as long as the command runs and released however it ends. The command's exit
# status is passed on.
set -euo pipefail

usage() {
  echo "usage: $0 heavy|e2e|ros -- command [arguments...]" >&2
  exit 2
}

[ $# -ge 3 ] || usage
slot=$1
[ "$2" = "--" ] || usage
shift 2

case "$slot" in
  heavy | e2e) lock=machine ;;
  ros) lock=ros ;;
  *) usage ;;
esac

dir="${DISRUPT_SLOTS:-/tmp/disrupt-slots}"
mkdir -p "$dir"
file="$dir/$lock.lock"

# Say so when another checkout holds the slot, so a wait is not mistaken for a hang.
if ! lockf -k -t 0 "$file" true 2>/dev/null; then
  echo "slot.sh: waiting for the $slot slot ($file)" >&2
fi
# -k keeps the lock file, so every waiter locks the same file.
exec lockf -k "$file" "$@"
