#!/usr/bin/env bash
set -euo pipefail

version="$1" target="$2"
shift 2
base="https://github.com/OttoOps/t3-codemode/releases/download/v$version"
name="t3cm-$version-$target.tar.gz"
dir="$(mktemp -d)"
trap 'rm -rf "$dir"' EXIT

curl -fsSL -o "$dir/$name" "$base/$name"
curl -fsSL -o "$dir/SHA256SUMS" "$base/SHA256SUMS"
curl -fsSL -o "$dir/install.sh" "https://raw.githubusercontent.com/OttoOps/t3-codemode/v$version/deploy/install.sh"
bash "$dir/install.sh" --archive "$dir/$name" --sums "$dir/SHA256SUMS" "$@"

got="$("$HOME/.local/bin/t3cm" --version)"
if [ "$got" != "t3cm $version" ]; then
  echo "::error::the legacy install reports '$got', not t3cm $version"
  exit 1
fi
for _ in $(seq 30); do
  if "$HOME/.local/bin/t3cm" status >/dev/null 2>&1; then
    exit 0
  fi
  sleep 1
done
echo "::error::the t3cm $version service never answered t3cm status"
exit 1
