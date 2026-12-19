#!/usr/bin/env bash
set -euo pipefail

if [[ $(uname -sm) != "Linux x86_64" ]]; then
  echo "The pinned Kani bundle requires x86-64 Linux." >&2
  exit 1
fi

proof=$(realpath "$(dirname "$0")/vsix.rs")
work=$(mktemp -d -p "$(realpath "${TMPDIR:-/var/tmp}")" inspan-kani.XXXXXXXX)
trap 'rm -rf -- "$work"' EXIT
cd "$work"
export RUSTUP_HOME="$work/rustup" CARGO_HOME="$work/cargo" KANI_HOME="$work/kani" TMPDIR="$work"
unset RUSTUP_TOOLCHAIN

release=kani-0.68.0
sha256=32e2b484d73ede0bbf64a2cf0879c4259422497d8aec4ee67d448de9ae7843d3
curl -fsSL --retry 3 -o kani.tar.gz \
  "https://github.com/model-checking/kani/releases/download/$release/$release-x86_64-unknown-linux-gnu.tar.gz"
echo "$sha256  kani.tar.gz" | sha256sum --check
tar -xzf kani.tar.gz --strip-components=1
toolchain=$(<rust-toolchain-version)
rustup toolchain install "$toolchain" --profile minimal --no-self-update
ln -s "$RUSTUP_HOME/toolchains/$toolchain" toolchain
export PATH="$work/bin:$PATH"

rustup run "$toolchain" kani-driver --exact --harness vsix_entry_limits --output-format terse \
  --target-dir "$work/out" -Z unstable-options --export-json results.json "$proof"
jq -e '.property_details[0].property_details |
  .satisfied >= 6 and .passed + .satisfied == .total_properties' results.json >/dev/null || {
  echo "Expected all VSIX checks to pass and all six boundary cases to be reachable." >&2
  jq -r '.verification_results.results[].checks[] |
    select(.status != "Success" and .status != "Satisfied") | "\(.status) - \(.description)"' results.json >&2
  exit 1
}
