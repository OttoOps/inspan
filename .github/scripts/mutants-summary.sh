#!/usr/bin/env bash
set -euo pipefail

shards_dir=$1
out=$2
mode=${3:-nightly-full}
partial=${4:-0}
mkdir -p "$out"

for kind in caught missed timeout unviable; do
  find "$shards_dir" -name "$kind.txt" -exec cat {} + 2>/dev/null | sort -u >"$out/$kind.txt"
done

count() { grep -c . "$1" || true; }

{
  case $mode in
    diff)
      echo "## Diff mutation grading"
      echo
      echo "cargo-mutants over the changed lines in the files in \`.cargo/mutants.toml\`, graded by the tests \`.cargo/mutants.toml\` selects. Advisory: a missed mutant does not block the merge."
      ;;
    nightly-diff)
      echo "## Mutation grading since the last full sweep"
      echo
      echo "cargo-mutants over the lines changed since the newest commit in this commit's first-parent history with \`mutants/full\`, in the files in \`.cargo/mutants.toml\`, graded by the tests \`.cargo/mutants.toml\` selects."
      ;;
    *)
      echo "## Mutation grading"
      echo
      echo "cargo-mutants over the files in \`.cargo/mutants.toml\`, graded by the tests \`.cargo/mutants.toml\` selects."
      ;;
  esac
  echo
  echo "| file | caught | missed | timeout | unviable |"
  echo "| --- | ---: | ---: | ---: | ---: |"
  cut -d: -f1 "$out"/{caught,missed,timeout,unviable}.txt | sort -u | while read -r file; do
    [[ -n $file ]] || continue
    row="| \`$file\`"
    for kind in caught missed timeout unviable; do
      row+=" | $(grep -c "^$file:" "$out/$kind.txt" || true)"
    done
    echo "$row |"
  done
  echo "| **total** | $(count "$out/caught.txt") | $(count "$out/missed.txt") | $(count "$out/timeout.txt") | $(count "$out/unviable.txt") |"
  echo
  if [[ $mode == diff || $mode == nightly-diff ]]; then
    if [[ $partial == 0 ]] && ! grep -q . "$out"/{caught,missed,timeout,unviable}.txt; then
      echo "The changed lines hold no mutants."
      echo
    fi
    for kind in missed timeout; do
      [[ -s $out/$kind.txt ]] || continue
      echo "### ${kind^}"
      echo
      echo '```text'
      cat "$out/$kind.txt"
      echo '```'
      echo
    done
  else
    echo "Survivors are listed in \`missed.txt\` and \`timeout.txt\` in the \`mutants-nightly\` artifact."
    echo
  fi
} >"$out/summary.md"
