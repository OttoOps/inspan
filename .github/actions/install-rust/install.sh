#!/usr/bin/env bash
set -euo pipefail

install=(rustup toolchain install stable --profile minimal --no-self-update)
IFS=', ' read -ra targets <<< "${TARGETS:-}"
for target in ${targets[@]+"${targets[@]}"}; do install+=(--target "$target"); done
IFS=', ' read -ra components <<< "${COMPONENTS:-}"
for component in ${components[@]+"${components[@]}"}; do install+=(--component "$component"); done

for wait in 5 20 45 60 last; do
  "${install[@]}" && break
  status=$?
  if [ "$wait" = last ]; then exit "$status"; fi
  echo "::warning::rustup exited with $status, trying again in $wait s"
  sleep "$wait"
done

rustup default stable
rustc +stable --version --verbose
{
  echo "CARGO_HOME=${CARGO_HOME:-$HOME/.cargo}"
  echo "CARGO_INCREMENTAL=${CARGO_INCREMENTAL-0}"
  echo "CARGO_TERM_COLOR=${CARGO_TERM_COLOR-always}"
} >> "$GITHUB_ENV"
