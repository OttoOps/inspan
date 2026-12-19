#!/usr/bin/env bash
set -euo pipefail
umask 022
args=(--manifest-path "$(dirname "$0")/../../Cargo.toml" --locked --features unridden --lib)
if [[ -n ${INSPAN_SMOKE_BIN:-} ]]; then
    binary=$(cargo test "${args[@]}" --no-run --message-format=json-render-diagnostics |
        jq -r 'select(.reason == "compiler-artifact" and .target.name == "inspan" and .executable != null) | .executable')
    cp "$binary" "$INSPAN_SMOKE_BIN"
fi
cargo test "${args[@]}" --test all -- unridden
