#!/usr/bin/env bash
set -uo pipefail

label=$1
plan=$2
shard=$3
limit=$4
mode=$5
diff=${6:-}

script_dir=$(dirname "$0")
args=()
[[ $mode == diff ]] && args=(--in-diff "$diff")
list=$(python3 "$script_dir/mutants_nightly.py" regexes "$plan" "$shard") || exit 1
if [[ -z $list ]]; then
  echo "::error::Shard $label has no mutants in $plan, so it grades nothing rather than the whole crate."
  exit 1
fi
mapfile -t regexes <<<"$list"
for re in "${regexes[@]}"; do
  args+=(--re "$re")
done
cargo mutants --version
selected="$RUNNER_TEMP/selected-$label.json"
cargo mutants --workspace --list --json "${args[@]}" >"$selected" || exit 1
python3 "$script_dir/mutants_nightly.py" check-selection "$plan" "$shard" "$selected" "$label" || exit 1
echo "Shard $label grades ${#regexes[@]} mutants, stopping after $((limit / 60)) minutes."

out="mutants-$label/mutants.out"
stop="$RUNNER_TEMP/stop-saver-$label"
(while sleep 10 && [[ ! -e $stop ]]; do python3 "$script_dir/mutants_nightly.py" checkpoint "$out"; done) &
saver=$!
sudo systemd-run --scope --quiet --unit="mutants-$label" -p MemoryMax=10G -p MemorySwapMax=0 -p OOMPolicy=continue -p "RuntimeMaxSec=$limit" -- \
  sudo -u "$USER" env -u CARGO_INCREMENTAL "PATH=$PATH" "CARGO_TERM_COLOR=${CARGO_TERM_COLOR:-always}" \
  cargo mutants --workspace --in-place "${args[@]}" --output "mutants-$label"
code=$?
result=$(systemctl show "mutants-$label.scope" -p Result --value 2>/dev/null)
sudo systemctl stop "mutants-$label.scope" 2>/dev/null
sudo systemctl reset-failed "mutants-$label.scope" 2>/dev/null
touch "$stop"
wait "$saver"
echo "cargo-mutants exited $code; scope result: ${result:-none}"
if [[ -n $(python3 "$script_dir/mutants_nightly.py" restore "$out") ]]; then
  echo "::warning::Shard $label's outcomes.json was cut short; restored the last readable copy."
fi
case $code in
  0 | 2 | 3) ;;
  *)
    if [[ $result == timeout ]]; then
      next="the finish job grades the mutants it left"
      [[ $label == finish-* ]] && next="the report names the mutants it left ungraded"
      echo "::warning::Shard $label ran out of its $((limit / 60)) minutes; $next."
    else
      exit "$code"
    fi
    ;;
esac
