#!/usr/bin/env bash
set -euo pipefail

entry=$1
key=$2
title="mutants-nightly: a scheduled run needs attention"
number=$(gh issue list -R "$REPO" --state open --limit 200 --json number,title,author \
  --jq "[.[] | select(.title == \"$title\" and .author.login == \"app/github-actions\")][0].number // empty")
if [[ -n $number ]]; then
  seen=$(gh issue view "$number" -R "$REPO" --json body,comments \
    --jq "[.body, .comments[].body | split(\"\\n\")[]] | any(startswith(\"$key\"))")
  if [[ $seen == true ]]; then
    echo "#$number already has $key." | tee -a "$GITHUB_STEP_SUMMARY"
    exit 0
  fi
  gh issue comment "$number" -R "$REPO" --body "$entry"
  echo "Updated #$number." | tee -a "$GITHUB_STEP_SUMMARY"
else
  body=$(printf '%s\n\n%s\n\n%s\n' \
    "A scheduled \`mutants-nightly.yml\` run failed or was cancelled, or shards did not finish on two scheduled runs in a row. Each later run that does the same adds a comment here. Close this issue once the cause is fixed." \
    "$entry" \
    "See \"Nightly mutation grading\" in \`docs/src/contributing.md\` for how to read a run.")
  url=$(gh issue create -R "$REPO" --title "$title" --body "$body")
  echo "Filed $url." | tee -a "$GITHUB_STEP_SUMMARY"
fi
