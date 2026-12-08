#!/usr/bin/env bash
# Regenerate evidence/: every input MemoryMesh is tested with, and the exact output it
# produced on this machine. Uses a throw-away database; your real memory is not touched
# (except `doctor`/`setup --dry-run`, which only read your agents' config files).
#
#   scripts/evidence.sh            # needs a release build (built if missing)
set -uo pipefail
cd "$(dirname "$0")/.."
ROOT=$(pwd)
OUT="$ROOT/evidence"
MM="$ROOT/target/release/mm"
mkdir -p "$OUT/tui"
[ -x "$MM" ] || cargo build --release --quiet
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"; [ -n "${SERVER:-}" ] && kill "$SERVER" 2>/dev/null' EXIT
export MEMORYMESH_DB="$WORK/mesh.db"

clean() { sed -E 's/\x1b\[[0-9;]*m//g' | sed "s#$HOME#~#g; s#$WORK#\$TMP#g"; }
run() {
  printf '$ mm'; printf ' %q' "${@}"; printf '\n'
  "$MM" "$@" 2>&1 | clean
  echo
}
stamp() { echo "# generated $(date -u +%Y-%m-%dT%H:%M:%SZ) on $(uname -sm) by scripts/evidence.sh"; echo; }

echo "· tests"
{ stamp; cargo test --release 2>&1 | grep -E "Running |^test |test result" | clean; } > "$OUT/tests.txt"

echo "· bench"
{ stamp; run bench; } > "$OUT/bench.txt"

echo "· demo"
{ stamp; run demo --fresh; } > "$OUT/demo.txt"

echo "· cli session"
{
  export MEMORYMESH_DB="$WORK/cli.db"
  stamp
  echo "## Fresh memory: python on server_x changes, a rumour contradicts it, a library depends on it"
  echo
  run --agent ops-bot remember server_x python_version 3.11 -c prod -s ops-team -t 0.9 --at 2026-01-05
  run --agent ci remember lib_y compatible_with_server_x true -c prod -s ci-pipeline -t 0.85 -d server_x.python_version@prod --at 2026-01-06
  run --agent ops-bot remember server_x python_version 3.11 -c prod -s monitoring -t 0.95 --at 2026-01-07
  run --agent rumor remember server_x python_version 2.7 -c prod -s rumor-bot -t 0.2 --at 2026-02-01
  run --agent ops-bot remember server_x python_version 3.13 -c prod -s ops-team --at 2026-03-01
  run --agent ops-bot remember server_x python_version 3.12 -c staging -s ops-team --at 2026-03-02
  run --agent hr remember user_ravi diet vegetarian -c weekdays -s hr-system -t 0.9
  run --agent chat remember user_ravi diet "eats chicken" -c weekends -s chat -t 0.8
  echo "## Questions"
  echo
  run recall server_x python_version -c prod
  run recall server_x python_version -c prod --as-of 2026-02-15
  run recall server_x python_version
  run recall user_ravi diet
  run conflicts
  run why 4
  run why 2
  run search python
  run facts --all
  run log
  run stats
} > "$OUT/cli-session.txt"
export MEMORYMESH_DB="$WORK/mesh.db"

echo "· mcp transcript"
{
  stamp
  echo "Raw JSON-RPC 2.0 over stdio: each request sent to \`mm mcp --agent evidence-agent\`, then the server's response."
  echo
  REQS=(
    '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"evidence","version":"1"}}}'
    '{"jsonrpc":"2.0","method":"notifications/initialized"}'
    '{"jsonrpc":"2.0","id":2,"method":"tools/list"}'
    '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"remember","arguments":{"subject":"deploy","attribute":"region","value":"ap-south-1","context":"prod","source":"ops-team","trust":0.9}}}'
    '{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"remember","arguments":{"subject":"deploy","attribute":"region","value":"us-east-1","context":"prod","source":"rumor-bot","trust":0.2}}}'
    '{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"recall","arguments":{"subject":"deploy","attribute":"region","context":"prod"}}}'
    '{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"conflicts","arguments":{}}}'
    '{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"search","arguments":{"query":"deploy"}}}'
    '[{"jsonrpc":"2.0","id":8,"method":"ping"},{"jsonrpc":"2.0","id":9,"method":"no/such/method"}]'
    'this is not json'
  )
  for r in "${REQS[@]}"; do
    echo "→ $r"
    resp=$(printf '%s\n' "$r" | "$MM" mcp --agent evidence-agent 2>/dev/null)
    if [ -n "$resp" ]; then echo "← $resp"; else echo "← (notification: no response, as the spec requires)"; fi
    echo
  done
} | clean > "$OUT/mcp-transcript.txt"

echo "· privacy"
{
  stamp
  if "$MM" stats | grep -q '"privacy": "on'; then
    echo "Parda is on. Each value below was stored through \`mm remember\` (the same path MCP uses)."
    echo "Stored locally = what stays in ~/.memorymesh/mesh.db. Agent receives = the \`recall\` text an MCP agent gets."
    echo
    echo "| attribute | input value | PII kinds | stored locally | agent receives |"
    echo "|---|---|---|---|---|"
    while IFS='|' read -r attr val; do
      "$MM" --agent crm remember customer_demo "$attr" "$val" -s crm-import >/dev/null 2>&1
      row=$(sqlite3 -separator '|' "$MEMORYMESH_DB" "SELECT COALESCE(pii,'—'), value FROM facts WHERE subject='customer_demo' AND attribute='$attr' AND status='current' LIMIT 1")
      got=$("$MM" recall customer_demo "$attr" --redact 2>&1 | clean | sed -n 2p | sed -E 's/^ *=> //; s/  \[current\].*//')
      echo "| $attr | \`$val\` | ${row%%|*} | \`${row#*|}\` | \`$got\` |"
    done <<'EOF'
email|priya.sharma@example.com
phone|+91 98765 43210
pan_number|ABCDE1234F
aadhaar|2345 6789 0123
card|4111 1111 1111 1111
note|Call Ravi Kumar at ravi.kumar@gmail.com before 5pm
python_version|3.12.4
region|ap-south-1
EOF
    echo
    echo "Bare-value control (why MemoryMesh scans with the attribute as context):"
    echo
    for v in "ABCDE1234F" "pan: ABCDE1234F"; do
      printf '%s' "- \`parda redact\` on \`$v\` → "; printf '%s' "$v" | parda redact 2>/dev/null | head -1
    done
  else
    echo "Parda is not installed on this machine: the privacy shield is off, values are stored and shared as is."
  fi
} > "$OUT/privacy.md"

echo "· security"
{
  stamp
  PORT=7791
  "$MM" serve --port $PORT >/dev/null 2>&1 & SERVER=$!
  sleep 1
  U="http://127.0.0.1:$PORT"
  TOKEN=$(curl -s "$U/" | grep -o 'name="mm-token" content="[^"]*"' | sed 's/.*content="//;s/"//')
  code() { curl -s -o /dev/null -w '%{http_code}' "$@"; }
  "$MM" --agent crm remember customer_demo email priya.sharma@example.com >/dev/null 2>&1
  echo "| check | expected | got |"
  echo "|---|---|---|"
  echo "| console page from 127.0.0.1 | 200 | $(code "$U/") |"
  echo "| DNS-rebinding Host header (evil.example) | 403 | $(code -H 'Host: evil.example' "$U/api/state") |"
  echo "| cross-origin POST (Origin: https://evil.example) | 403 | $(code -X POST -H 'Content-Type: application/json' -H 'Origin: https://evil.example' -d '{"subject":"a","attribute":"b","value":"c"}' "$U/api/remember") |"
  echo "| simple-request POST (text/plain, CSRF shape) | 415 | $(code -X POST -H 'Content-Type: text/plain' -d '{"subject":"a","attribute":"b","value":"c"}' "$U/api/remember") |"
  echo "| admin endpoint without console token | 403 | $(code -X POST -H 'Content-Type: application/json' -d '{"name":"crm","blocked":true}' "$U/api/agents/block") |"
  echo "| admin endpoint with console token | 200 | $(code -X POST -H 'Content-Type: application/json' -H "X-MM-Token: $TOKEN" -d '{"name":"crm","blocked":false}' "$U/api/agents/block") |"
  echo "| oversized body (2 MB) | 400 | $(head -c 2000000 /dev/zero | tr '\0' a | code -X POST -H 'Content-Type: application/json' --data-binary @- "$U/api/remember") |"
  if "$MM" stats | grep -q '"privacy": "on'; then
    raw=$(curl -s "$U/api/state" | grep -c 'priya.sharma@example.com')
    con=$(curl -s -H "X-MM-Token: $TOKEN" "$U/api/state" | grep -c 'priya.sharma@example.com')
    echo "| raw email in /api/state for an HTTP agent | 0 | $raw |"
    echo "| raw email in /api/state for the console | 1 | $con |"
  fi
  echo
  echo "Response headers of the console page:"
  echo
  curl -s -D - -o /dev/null "$U/" | grep -iE 'content-security|x-frame|nosniff|referrer|cache-control' | sed 's/^/    /'
  kill $SERVER 2>/dev/null; SERVER=
} > "$OUT/security.md"

echo "· agent integrations"
{ stamp; run doctor; run setup --dry-run; } > "$OUT/agents.txt"

echo "· tui screens"
"$MM" demo --fresh >/dev/null 2>&1
"$ROOT/target/release/examples/tui_snapshots" "$WORK/tui" >/dev/null 2>&1 \
  || cargo run --release --quiet --example tui_snapshots -- "$WORK/tui" >/dev/null
cp "$WORK"/tui/*.txt "$OUT/tui/"

echo "done → $OUT"
