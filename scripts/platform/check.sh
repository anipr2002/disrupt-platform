#!/usr/bin/env bash
# Checks the platform as Compose runs it, end to end: the stack starts, the server refuses
# a request with no token, the first admin signs in and makes an API key, a recording is
# uploaded with that key by the server's own image, listed with a token for it, and the
# upload is in the audit log, which only an admin may read.
#
#   scripts/platform/check.sh          # starts the stack, checks, and leaves it running
#   scripts/platform/check.sh --down   # also stops it and deletes its volumes after
#
# Uses the defaults in compose.yaml (or `.env` beside it, or the environment).
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
compose=(docker compose -f "$here/compose.yaml")
server="http://127.0.0.1:${DISRUPT_PLATFORM_PORT:-4890}"
auth="${DISRUPT_AUTH_PUBLIC_URL:-http://127.0.0.1:4894}"
org="${DISRUPT_PLATFORM_ORGANIZATION:-org_disrupt}"
email="${DISRUPT_AUTH_ADMIN_EMAIL:-admin@example.com}"
password="${DISRUPT_AUTH_ADMIN_PASSWORD:-disrupt-change-me}"
recording="$root/crates/files/fixtures/mcap/recorder.mcap"
device="check-$(date +%s)"

if [[ "${1:-}" == "--down" ]]; then
  trap '"${compose[@]}" down -v >/dev/null 2>&1 || true' EXIT
fi

fail() {
  echo "FAILED: $*" >&2
  exit 1
}

# The value of `field` in the JSON on stdin.
field() {
  python3 -I -c 'import json, sys; print(json.load(sys.stdin)[sys.argv[1]])' "$1"
}

"${compose[@]}" up -d --build --wait >/dev/null

status=$(curl -s -o /dev/null -w '%{http_code}' "$server/v1/recordings")
[[ "$status" == 401 ]] || fail "a request with no token got $status, not 401"
echo "ok: a request with no token is refused"

where=$(curl -fsS "$server/v1/sign-in" | field signIn)
[[ "$where" == "$auth" ]] || fail "the server sends people to $where, not $auth"
echo "ok: the server says where to sign in"

session=$(curl -fsS -X POST "$auth/api/auth/sign-in/email" \
  -H 'content-type: application/json' -H "origin: $auth" \
  --data "$(python3 -I -c 'import json, sys; print(json.dumps({"email": sys.argv[1], "password": sys.argv[2]}))' "$email" "$password")" |
  field token)
echo "ok: the first admin signs in"

key=$(curl -fsS -X POST "$auth/api/auth/api-key/create" \
  -H 'content-type: application/json' -H "origin: $auth" -H "authorization: Bearer $session" \
  --data "{\"organizationId\":\"$org\",\"name\":\"$device\",\"metadata\":{\"role\":\"member\"}}" |
  field key)
echo "ok: the admin makes an API key"

docker run --rm --network host -v "$recording:/recording.mcap:ro" \
  -e DISRUPT_PLATFORM_API_KEY="$key" disrupt-platform:dev \
  upload /recording.mcap --server "$server" --device "$device" >/dev/null
echo "ok: the server's own program uploads with the key"

token=$(curl -fsS -X POST "$auth/platform/token?organizationId=$org" -H "x-api-key: $key" | field token)
listed=$(curl -fsS "$server/v1/recordings?deviceName=$device" -H "authorization: Bearer $token")
count=$(printf '%s' "$listed" | python3 -I -c 'import json, sys; print(len(json.load(sys.stdin)))')
[[ "$count" == 1 ]] || fail "the device's recordings listed $count, not 1: $listed"
echo "ok: the recording is listed with the key's token"

status=$(curl -s -o /dev/null -w '%{http_code}' "$server/v1/audit-log" -H "authorization: Bearer $token")
[[ "$status" == 403 ]] || fail "a member read the audit log with $status, not 403"
echo "ok: a member may not read the audit log"

admin=$(curl -fsS -X POST "$auth/platform/token?organizationId=$org" -H "authorization: Bearer $session" | field token)
log=$(curl -fsS "$server/v1/audit-log?limit=2000" -H "authorization: Bearer $admin")
printf '%s' "$log" | python3 -I -c '
import json, sys
entries = json.load(sys.stdin)
actions = {e["action"] for e in entries}
missing = {"sign-in", "device.add", "recording.add"} - actions
sys.exit(f"the audit log lacks {sorted(missing)}" if missing else 0)
' || fail "the audit log is missing entries"
echo "ok: the audit log holds the sign-in, the device and the upload"
