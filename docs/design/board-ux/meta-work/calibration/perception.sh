#!/usr/bin/env bash
set -euo pipefail

usage() {
  echo "usage: perception.sh <out-dir> <landing-url> <g1-dispatch-url> <g1-workspace-url>" >&2
  exit 2
}

[ $# -eq 4 ] || usage
out=$1
landing=$2
g1d=$3
g1w=$4
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out"
out=$(cd "$out" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

run() {
  local name=$1 url=$2 now=$3 views
  views=$(printf %s "$4" | tr -d '\n')
  sed "s|__BOARD_URL__|$url|; s|__CAPTURE_DIR__|$out|; s|__NOW__|$now|; s|__VIEWS__|$views|" \
    "$here/perception.js" >"$work/$name.js"
  playwright-cli -s=perception open about:blank >/dev/null
  playwright-cli -s=perception --raw run-code --filename="$work/$name.js" >"$work/$name.json" || true
  playwright-cli -s=perception close >/dev/null || true
}

run landing "$landing" 2026-11-25T18:00:00Z '[
 {"name":"dispatch-landing-1920-dark","fixture":"landing","layout":"dispatch","theme":"dark","w":1920,"h":1080,"hash":"#dispatch"},
 {"name":"dispatch-landing-1440-light","fixture":"landing","layout":"dispatch","theme":"light","w":1440,"h":900,"hash":"#dispatch"},
 {"name":"dispatch-landing-1440-dark","fixture":"landing","layout":"dispatch","theme":"dark","w":1440,"h":900,"hash":"#dispatch"},
 {"name":"workspace-landing-1920-dark","fixture":"landing","layout":"workspace","theme":"dark","w":1920,"h":1080,"hash":"#dispatch"},
 {"name":"workspace-landing-1440-light","fixture":"landing","layout":"workspace","theme":"light","w":1440,"h":900,"hash":"#dispatch"},
 {"name":"workspace-landing-1440-dark","fixture":"landing","layout":"workspace","theme":"dark","w":1440,"h":900,"hash":"#dispatch"}]'
run g1-dispatch "$g1d" 2026-11-19T00:26:30Z \
  '[{"name":"dispatch-g1-1920-dark","fixture":"g1","layout":"dispatch","theme":"dark","w":1920,"h":1080}]'
run g1-workspace "$g1w" 2026-11-19T00:26:30Z \
  '[{"name":"workspace-g1-1920-dark","fixture":"g1","layout":"workspace","theme":"dark","w":1920,"h":1080}]'

python3 - "$work" "$out/report.json" <<'EOF'
import json, sys
from pathlib import Path
work, dest = Path(sys.argv[1]), Path(sys.argv[2])
views = {}
for name in ("landing", "g1-dispatch", "g1-workspace"):
    raw = json.loads((work / f"{name}.json").read_text() or "null")
    if isinstance(raw, str):
        raw = json.loads(raw)
    if not isinstance(raw, dict) or "views" not in raw:
        sys.exit(f"perception.js failed on {name}: {raw!r}"[:400])
    views.update(raw["views"])
dest.write_text(json.dumps({"views": views}, indent=1) + "\n")
print(f"{dest}: {len(views)} views")
EOF
