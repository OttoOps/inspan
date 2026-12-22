"""Build a release before its tag, and find that build when the tag arrives.

`plan` runs on a push to main, after release-plz has refreshed the release pull
request. It prints the release commit to build when that commit is this push
plus a version bump and nothing else.

`find` runs on the tag. It prints the release-plz run on main that built the
tagged tree, waiting for one that is still building. It prints nothing when the
release has to build for itself.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
import time
import tomllib
from datetime import UTC, datetime, timedelta
from typing import Any

from is_release_bump import check_release_bump
from release_scope import RELEASED

WORKFLOW = "release-plz.yml"
WAIT_SECONDS = 25 * 60
POLL_SECONDS = 15
API_TRIES = 5
API_SECONDS = 60
SHELF_LIFE = timedelta(hours=1)
UNRELATED_JOB = "release"
LOST = {"action_required", "cancelled", "failure", "skipped", "startup_failure", "timed_out"}


def say(line: str) -> None:
    print(line, file=sys.stderr, flush=True)


def git(*args: str) -> str:
    return subprocess.check_output(["git", *args], text=True).strip()


def api(path: str) -> Any:
    for left in reversed(range(API_TRIES)):
        try:
            proc = subprocess.run(["gh", "api", path], capture_output=True, text=True, check=False, timeout=API_SECONDS)
            if proc.returncode == 0:
                return json.loads(proc.stdout)
            say(f"gh api {path}: {proc.stderr.strip()}")
        except subprocess.TimeoutExpired:
            say(f"gh api {path}: no answer in {API_SECONDS} s")
        if left:
            time.sleep(POLL_SECONDS)
    raise RuntimeError(f"gh api {path} failed {API_TRIES} times")


def version_at(commit: str) -> str:
    return str(tomllib.loads(git("show", f"{commit}:Cargo.toml"))["package"]["version"])


def plan() -> dict[str, str]:
    push = os.environ.get("RELEASE_AHEAD_PUSH") or git("rev-parse", "HEAD")
    for line in reversed(git("ls-remote", "origin", "refs/heads/release-plz-*").splitlines()):
        commit, ref = line.split()
        try:
            git("fetch", "--quiet", "--no-tags", "--depth=2", "origin", commit)
        except subprocess.CalledProcessError:
            say(f"{ref} moved off {commit}")
            continue
        if git("show", "-s", "--format=%P", commit) != push:
            say(f"{ref} is not one commit on top of {push}")
            continue
        bump, reason = check_release_bump(push, commit)
        if not bump:
            say(f"{ref} is more than a version bump: {reason}")
            continue
        return {
            "ref": commit,
            "tree": git("rev-parse", f"{commit}^{{tree}}"),
            "version": version_at(commit),
            "targets": json.dumps(RELEASED),
        }
    return {}


def usable_artifacts(artifacts: list[dict[str, Any]], soon: datetime) -> tuple[set[str], set[str]]:
    all_names = {a["name"] for a in artifacts}
    usable = {
        a["name"]
        for a in artifacts
        if not a["expired"] and datetime.fromisoformat(a["expires_at"]) > soon
    }
    return usable, all_names


def find() -> dict[str, str]:
    repo = f"repos/{os.environ['GITHUB_REPOSITORY']}/actions"
    parent = git("rev-parse", "HEAD^")
    marker = f"release-tree-{git('rev-parse', 'HEAD^{tree}')}"
    version = version_at("HEAD")
    archives = {f"inspan-{version}-{built['target']}" for built in RELEASED}
    deadline = time.monotonic() + WAIT_SECONDS
    while True:
        query = f"branch=main&event=push&head_sha={parent}&per_page=1"
        runs = api(f"{repo}/workflows/{WORKFLOW}/runs?{query}")["workflow_runs"]
        if not runs:
            say(f"{WORKFLOW} has no run for {parent}")
            return {}
        run = runs[0]
        artifacts = api(f"{repo}/runs/{run['id']}/artifacts?per_page=100")["artifacts"]
        soon = datetime.now(UTC) + SHELF_LIFE
        usable, all_names = usable_artifacts(artifacts, soon)
        if marker in usable and archives <= usable:
            say(f"{run['html_url']} built this tree")
            return {"run": str(run["id"])}
        if other := sorted(n for n in all_names if n.startswith("release-tree-") and n != marker):
            say(f"{run['html_url']} is building another tree ({', '.join(other)})")
            return {}
        if stale := sorted((archives | {marker}) & (all_names - usable)):
            say(f"{run['html_url']} built this tree but {', '.join(stale)} expired")
            return {}
        jobs = api(f"{repo}/runs/{run['id']}/jobs?per_page=100")["jobs"]
        lost = [job["name"] for job in jobs if job["name"] != UNRELATED_JOB and job["conclusion"] in LOST]
        if lost:
            say(f"{run['html_url']} did not build this tree {lost}")
            return {}
        missing_done = (
            [
                built["target"]
                for built in RELEASED
                if f"inspan-{version}-{built['target']}" not in usable
                and any(
                    job.get("status") == "completed" and f"({built['target']})" in job["name"]
                    for job in jobs
                )
            ]
            if marker in usable
            else []
        )
        if run["status"] == "completed" or missing_done:
            # Re-read artifacts once in case an upload finished between the
            # artifacts check and the jobs check.
            artifacts = api(f"{repo}/runs/{run['id']}/artifacts?per_page=100")["artifacts"]
            usable, _ = usable_artifacts(artifacts, datetime.now(UTC) + SHELF_LIFE)
            if marker in usable and archives <= usable:
                say(f"{run['html_url']} built this tree")
                return {"run": str(run["id"])}
            still_missing_done = [t for t in missing_done if f"inspan-{version}-{t}" not in usable]
            if run["status"] == "completed" or still_missing_done:
                say(f"{run['html_url']} did not build this tree")
                return {}
        if time.monotonic() >= deadline:
            say(f"{run['html_url']} is still building after {WAIT_SECONDS} s")
            return {}
        say(f"waiting for {run['html_url']}")
        time.sleep(POLL_SECONDS)


if __name__ == "__main__":
    if sys.argv[1:] == ["plan"]:
        out = plan()
    elif sys.argv[1:] == ["find"]:
        try:
            out = find()
        except (RuntimeError, subprocess.CalledProcessError) as error:
            say(f"{error}; building this release here")
            out = {}
    else:
        raise SystemExit("usage: release_ahead.py plan|find")
    for key, value in out.items():
        print(f"{key}={value}")
