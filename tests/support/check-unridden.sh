#!/usr/bin/env bash
set -euo pipefail
umask 022
source_repo=${1:?pass the Unridden checkout containing the Rust library}
revision=54e39af64847ff893ffe1952ba422fcf348023f1
root=$(git rev-parse --show-toplevel)
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
mkdir "$stage/inspan" "$stage/unridden"
git -C "$source_repo" archive "$revision" rust | tar -xf - -C "$stage/unridden"
git -C "$root" archive HEAD | tar -xf - -C "$stage/inspan"
if [[ -d "$root/web/dist" ]]; then
    cp -R "$root/web/dist" "$stage/inspan/web/dist"
fi
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target/linked-unridden}"
manifest="$stage/inspan/Cargo.toml"
cargo add --manifest-path "$manifest" --target 'cfg(unix)' --optional --features server --path "$stage/unridden/rust"
if [[ -n ${INSPAN_SMOKE_BIN:-} ]]; then
    binary=$(cargo test --manifest-path "$manifest" --locked --features unridden --lib --no-run --message-format=json-render-diagnostics |
        jq -r 'select(.reason == "compiler-artifact" and .target.name == "inspan" and .executable != null) | .executable')
    cp "$binary" "$INSPAN_SMOKE_BIN"
fi
cargo test --manifest-path "$manifest" --locked --features unridden --lib --test all -- unridden
