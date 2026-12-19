#!/usr/bin/env bash
set -euo pipefail
umask 022
source_repo=${1:?pass the Unridden checkout containing the Rust library}
revision=fc7636d1c0284e49ce114534a6c92cb621419492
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
cargo test --manifest-path "$manifest" --locked --features unridden --lib --test all -- unridden
