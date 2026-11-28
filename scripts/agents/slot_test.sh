#!/bin/bash
# Checks scripts/agents/slot.sh: two holders of one slot never overlap, `heavy` and `e2e`
# exclude each other, `ros` runs beside them, and a command's exit status comes back.
# Run: scripts/agents/slot_test.sh
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
slot="$here/slot.sh"
export DISRUPT_SLOTS
DISRUPT_SLOTS=$(mktemp -d)
trap 'rm -rf "$DISRUPT_SLOTS"' EXIT
log="$DISRUPT_SLOTS/log"
now() { python3 -c 'import time; print(f"{time.time():.3f}")'; }

hold() { # name slot seconds
  "$slot" "$2" -- bash -c "echo \"$1 start \$(python3 -c 'import time; print(f\"{time.time():.3f}\")')\" >> '$log'; sleep $3; echo \"$1 end \$(python3 -c 'import time; print(f\"{time.time():.3f}\")')\" >> '$log'" 2>/dev/null
}

overlap() { # a b: prints yes if their spans overlap
  python3 - "$log" "$1" "$2" <<'PY'
import sys
spans = {}
for line in open(sys.argv[1]):
    name, edge, t = line.split()
    spans.setdefault(name, {})[edge] = float(t)
a, b = spans[sys.argv[2]], spans[sys.argv[3]]
print("yes" if a["start"] < b["end"] and b["start"] < a["end"] else "no")
PY
}

fail=0
check() { # description expected actual
  if [ "$2" = "$3" ]; then echo "ok: $1"; else echo "FAILED: $1 (expected $2, got $3)"; fail=1; fi
}

hold a heavy 1 & hold b heavy 1 & wait
check "two holders of heavy take turns" no "$(overlap a b)"

hold c heavy 1 & hold d e2e 1 & wait
check "heavy and e2e take turns" no "$(overlap c d)"

hold e heavy 1 & hold f ros 1 & wait
check "ros runs beside heavy" yes "$(overlap e f)"

set +e
"$slot" ros -- bash -c 'exit 7' 2>/dev/null
status=$?
set -e
check "the command's exit status comes back" 7 "$status"

"$slot" nonsense -- true 2>/dev/null && status=0 || status=$?
check "an unknown slot is refused" 2 "$status"

exit $fail
