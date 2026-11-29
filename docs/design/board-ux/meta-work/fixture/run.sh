#!/usr/bin/env bash
set -euo pipefail

usage() {
  echo "usage: run.sh <out-dir> [--data-only] [--png] [--port N]" >&2
  exit 2
}

[ $# -ge 1 ] || usage
out=$1
shift
port=47795
captures=1
webp=1
while [ $# -gt 0 ]; do
  case $1 in
    --data-only) captures=0 ;;
    --png) webp=0 ;;
    --port) [ $# -ge 2 ] || usage; port=$2; shift ;;
    *) usage ;;
  esac
  shift
done

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../../../.." && pwd)
mkdir -p "$out"
out=$(cd "$out" && pwd)
test_copy="$root/tests/meta_fixture.rs"
work=$(mktemp -d)
server=""
copied=0

cleanup() {
  if [ -n "$server" ] && kill -0 "$server" 2>/dev/null; then
    kill "$server"
    wait "$server" 2>/dev/null || true
  fi
  [ "$copied" = 1 ] && rm -f "$test_copy"
  rm -rf "$work"
}
trap cleanup EXIT

if ss -ltn 2>/dev/null | grep -q "127.0.0.1:$port "; then
  echo "port $port is in use; pass --port" >&2
  exit 1
fi
if [ -e "$test_copy" ]; then
  echo "$test_copy already exists; remove it first" >&2
  exit 1
fi

cp "$here/meta_fixture.rs" "$test_copy"
copied=1
bin=$(cd "$root" && cargo test --locked --test meta_fixture --no-run --message-format=json 2>/dev/null |
  jq -r 'select(.executable != null and .target.name == "meta_fixture") | .executable' | tail -1)
[ -x "$bin" ] || { echo "could not build the fixture" >&2; exit 1; }

log="$work/server.log"
T3CM_TZ=America/Denver META_FIXTURE_PORT=$port "$bin" --ignored --exact serve_meta_fixture --nocapture >"$log" 2>&1 &
server=$!
for _ in $(seq 1 120); do
  grep -q META_FIXTURE_READY "$log" && break
  kill -0 "$server" 2>/dev/null || { cat "$log" >&2; exit 1; }
  sleep 0.5
done
grep -q META_FIXTURE_READY "$log" || { echo "fixture never became ready" >&2; exit 1; }
base="http://127.0.0.1:$port"

for api in state flow flow/runs; do
  curl -sf "$base/api/$api" |
    jq -S 'if .service then .service.modelsSession = "fixture" else . end' >"$out/$(echo "$api" | tr / -).json"
done
python3 "$here/measure_data.py" "$out" >"$out/data.json"

if [ "$captures" = 1 ]; then
  run="$work/capture.run.js"
  sed "s|__BOARD_URL__|$base/|; s|__CAPTURE_DIR__|$work|" "$here/capture.js" >"$run"
  playwright-cli -s=meta-fixture open about:blank >/dev/null
  playwright-cli -s=meta-fixture --raw run-code --filename="$run" >"$work/report.json" || true
  playwright-cli -s=meta-fixture close >/dev/null || true
  python3 "$here/unwrap.py" "$work/report.json" ||
    { cat "$work/report.json" >&2; echo "capture failed" >&2; exit 1; }
  sed "s|$work|<capture-dir>|g" "$work/report.json" >"$out/report.json"
  for png in "$work"/*.png; do
    name=$(basename "$png" .png)
    if [ "$webp" = 1 ]; then
      convert "$png" -resize '1440x>' -quality 72 "$out/$name.webp"
    else
      cp "$png" "$out/$name.png"
    fi
  done
  python3 "$here/analyze.py" "$out" >"$out/metrics.json"
fi
echo "wrote $out"
