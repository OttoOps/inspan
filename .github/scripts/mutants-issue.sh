#!/usr/bin/env bash
set -euo pipefail

title=$1
intro=$2
entry=$3
key=$4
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
  body=$(printf '%s\n\n%s\n\n%s\n' "$intro" "$entry" \
    "See \"Nightly mutation grading\" in \`docs/src/contributing.md\` for how to read a run.")
  url=$(gh issue create -R "$REPO" --title "$title" --body "$body")
  echo "Filed $url." | tee -a "$GITHUB_STEP_SUMMARY"
fi
