"""Inspect published Sidepull tags against the client and Local profiles Inspan ships."""

from __future__ import annotations

import hashlib
import json
import re
import subprocess
import tomllib
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import Any

from sidepull_artifacts import FLAVORS, HASH, STABLE, require

REVIEWS = Path(__file__).with_name("sidepull_reviews.json")
COMPILER = "rust/src/compiler.rs"


def version_tuple(version: str) -> tuple[int, ...]:
    require(STABLE.fullmatch(version), "expected a stable version")
    return tuple(int(x) for x in version.split("."))


def git(repo: Path, *args: str) -> bytes:
    return subprocess.check_output(["git", *args], cwd=repo, timeout=60)


def commit_for(repo: Path, version: str) -> str:
    version_tuple(version)
    commit = (
        git(repo, "rev-parse", "--verify", f"refs/tags/v{version}^{{commit}}")
        .decode()
        .strip()
    )
    require(re.fullmatch("[0-9a-f]{40}", commit), "invalid Sidepull commit")
    return commit


@dataclass(frozen=True)
class Release:
    version: str
    commit: str
    sums: str
    package: str
    skip: str | None
    blockers: list[str]


def package_at(repo: Path, commit: str, version: str) -> str:
    package = tomllib.loads(git(repo, "show", commit + ":Cargo.toml").decode())[
        "package"
    ]
    require(
        package["name"] in ("unridden", "sidepull") and package["version"] == version,
        "the crate identity differs from the published tag",
    )
    return str(package["name"])


def unchanged(repo: Path, previous: Release, commit: str, checksums: str) -> str | None:
    for review in json.loads(REVIEWS.read_bytes()):
        if (previous.commit, previous.sums, commit, checksums) != (
            review["previous"],
            review["previous_sums"],
            review["commit"],
            review["sums"],
        ):
            continue
        changed = git(
            repo,
            "diff",
            "--name-only",
            previous.commit,
            commit,
            "--",
            "rust/src",
            "unridden/api/native",
        )
        if not changed:
            return (
                str(review["reason"])
                + ". All four verified builds retain the same worker executable, inputs and library names."
            )
    return None


def published(
    catalog: list[dict[str, Any]], current: str
) -> list[tuple[str, dict[str, str]]]:
    releases: dict[str, dict[str, str]] = {}
    for release in catalog:
        tag = release["tag_name"]
        if (
            release["draft"]
            or release["prerelease"]
            or not tag.startswith("v")
            or not STABLE.fullmatch(tag[1:])
        ):
            continue
        version = tag[1:]
        if version_tuple(version) <= version_tuple(current):
            continue
        require(version not in releases, f"duplicate release {tag}")
        assets: dict[str, str] = {}
        for asset in release["assets"]:
            name = asset["name"]
            require(name not in assets, "duplicate release asset")
            raw = asset.get("digest") or ""
            assets[name] = raw[7:] if raw.startswith("sha256:") else ""
        releases[version] = assets
    return sorted(releases.items(), key=lambda item: version_tuple(item[0]))


def scan(
    repo: Path, catalog: list[dict[str, Any]], pins: dict[str, Any]
) -> list[Release]:
    current = pins["version"]
    baseline = commit_for(repo, current)
    require(baseline == pins["commit"], "the current Sidepull tag moved")
    last = Release(
        current,
        baseline,
        pins["checksums_sha256"],
        package_at(repo, baseline, current),
        None,
        [],
    )
    result: list[Release] = []
    compiler = git(repo, "show", baseline + ":" + COMPILER)
    for tag, assets in published(catalog, current):
        commit = commit_for(repo, tag)
        package = package_at(repo, commit, tag)
        checksums = assets.get("SHA256SUMS", "")
        problems = []
        if not HASH.fullmatch(checksums):
            problems.append("Missing published SHA256SUMS digest")
        required = [
            f"sidepull-source-{tag}.tar.gz",
            *(f"unridden-worker-{tag}-{os}-{flavor}.tar.gz" for os, flavor in FLAVORS),
        ]
        for name in required:
            if not HASH.fullmatch(assets.get(name, "")):
                problems.append("Missing release asset or digest for " + name)
        skip = None if problems else unchanged(repo, last, commit, checksums)
        files = set(
            git(repo, "ls-tree", "-r", "--name-only", commit).decode().splitlines()
        )
        for path in ("pyproject.toml", "unridden/api/app.py", "uv.lock"):
            if path not in files:
                problems.append("Python server requires " + path)
        if (
            COMPILER not in files
            or git(repo, "show", commit + ":" + COMPILER) != compiler
        ):
            problems.append(
                "Review changed prompt compiler and Glimmer calibration before adoption"
            )
        last = Release(tag, commit, checksums, package, skip, problems)
        result.append(last)
    return result


def newest(releases: list[Release]) -> Release | None:
    return next((r for r in reversed(releases) if not r.skip), None)


def incomplete(release: Release) -> bool:
    return any(reason.startswith("Missing ") for reason in release.blockers)


def describe(releases: list[Release]) -> str:
    lines = ["## Sidepull review", ""]
    for r in releases:
        reason = (
            "Skip. " + r.skip if r.skip else "Check linked crate and published workers."
        )
        if r.blockers and not r.skip:
            reason = "Blocked. " + ". ".join(r.blockers) + "."
        lines.append(f"- **{r.version}** ({r.commit[:10]}) {reason}")
    candidate = newest(releases)
    if candidate:
        lines.extend(
            ["", f"Evaluate **{candidate.version}** as the newest relevant release."]
        )
    else:
        lines.extend(["", "No new runtime changes."])
    return "\n".join(lines) + "\n"


def record(releases: list[Release], path: Path) -> str:
    data = json.dumps([asdict(r) for r in releases], sort_keys=True, indent=2) + "\n"
    path.write_text(data)
    return hashlib.sha256(data.encode()).hexdigest()
