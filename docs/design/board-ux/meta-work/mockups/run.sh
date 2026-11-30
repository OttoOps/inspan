#!/usr/bin/env bash
set -euo pipefail

# Build Iteration 1 mockup, serve under production strict CSP on an ephemeral port,
# capture all desktop/mobile dark/light stills + Z1/graph/phone probes, verify all
# 12 Iteration 1 Automated Gates + non-regression checks, and emit bundle.json.

here=$(cd "$(dirname "$0")" && pwd)
out="${1:-$here/captures}"
port="${2:-47797}"
mkdir -p "$out"
out=$(cd "$out" && pwd)
work=$(mktemp -d /tmp/iter1-mockup.XXXXXX)
server=""

cleanup() {
  if [ -n "$server" ] && kill -0 "$server" 2>/dev/null; then
    kill "$server"
    wait "$server" 2>/dev/null || true
  fi
  rm -rf "$work"
}
trap cleanup EXIT

if ss -ltn 2>/dev/null | grep -q "127.0.0.1:$port "; then
  echo "port $port is in use; pass another port as arg 2" >&2
  exit 1
fi

PYTHONDONTWRITEBYTECODE=1 python3 "$here/build_mockup.py"

# Minimal strict-CSP HTTP server mirroring src/web.rs CSP header
PYTHONDONTWRITEBYTECODE=1 python3 - "$here" "$port" >"$work/http.log" 2>&1 <<'PY' &
import http.server, os, sys

root = sys.argv[1]
port = int(sys.argv[2])
CSP = (
    "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; "
    "connect-src 'self'; img-src 'self' data:; manifest-src 'self'; "
    "base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
)

class Handler(http.server.SimpleHTTPRequestHandler):
    def __init__(self, *args, **kwargs):
        super().__init__(*args, directory=root, **kwargs)
    def end_headers(self):
        self.send_header("Content-Security-Policy", CSP)
        self.send_header("Cache-Control", "no-store")
        super().end_headers()
    def log_message(self, fmt, *args):
        pass

srv = http.server.ThreadingHTTPServer(("127.0.0.1", port), Handler)
print("MOCKUP_READY", flush=True)
srv.serve_forever()
PY
server=$!

for _ in $(seq 1 40); do
  grep -q MOCKUP_READY "$work/http.log" && break
  sleep 0.1
done
grep -q MOCKUP_READY "$work/http.log" || { cat "$work/http.log" >&2; exit 1; }

url="http://127.0.0.1:$port/board.html"
run_js="$work/capture.run.js"
sed "s|__MOCKUP_URL__|$url|; s|__CAPTURE_DIR__|$work|" "$here/capture.js" >"$run_js"

TMPDIR=/tmp XDG_RUNTIME_DIR=/tmp playwright-cli -s=iter1-mockup open about:blank >/dev/null
TMPDIR=/tmp XDG_RUNTIME_DIR=/tmp playwright-cli -s=iter1-mockup --raw run-code --filename="$run_js" >"$work/raw.json" || true
TMPDIR=/tmp XDG_RUNTIME_DIR=/tmp playwright-cli -s=iter1-mockup close >/dev/null || true

PYTHONDONTWRITEBYTECODE=1 python3 "$here/../fixture/unwrap.py" "$work/raw.json" || {
  cat "$work/raw.json" >&2
  echo "mockup capture failed" >&2
  exit 1
}
sed "s|$work|<capture-dir>|g" "$work/raw.json" >"$out/report.json"

for png in "$work"/*.png; do
  name=$(basename "$png" .png)
  convert "$png" -resize '1440x>' -quality 82 "$out/$name.webp"
done

# Audit all 12 Automated Gates + non-regression gates and emit metrics.json, gates.json, bundle.json
PYTHONDONTWRITEBYTECODE=1 python3 "$here/audit_gates.py" "$out"
echo "Mockup captures and gate audit written to $out"
