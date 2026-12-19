#!/usr/bin/env bash
set -euo pipefail
export INSPAN_SMOKE_DEVICE=${1:?pass cpu or gpu}
export INSPAN_SMOKE_MANIFEST=${2:?pass worker build.json}
export INSPAN_SMOKE_MODEL=${3:?pass model path}
export INSPAN_SMOKE_SHA256=${4:?pass pinned model SHA-256}
exec "${INSPAN_SMOKE_BIN:?set the test executable saved by check-unridden.sh}" \
    --ignored --exact unridden_prepared::tests::prepared_activity_smoke --nocapture
