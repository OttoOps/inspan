"""Inspect published Sidepull tags against the client and Local profiles Inspan ships."""

from __future__ import annotations

import hashlib
import json
import re
import subprocess
import tomllib
from dataclasses import asdict, dataclass, fields
from pathlib import Path
from typing import Any

from sidepull_artifacts import FLAVORS, HASH, STABLE, require, worker_name

ROOT = Path(__file__).resolve().parents[2]
REVIEWS = Path(__file__).with_name("sidepull_reviews.json")
ACCEPTED = Path(__file__).with_name("sidepull_accepted.json")
COMPILER = "rust/src/compiler.rs"
RUNTIME = ("rust/src", "unridden/api/native", "native")
EVIDENCE = re.compile(r"docs/(?:[a-z0-9-]+/)*[a-z0-9.-]+\.md")
CHANGED = "Review changed prompt compiler and Glimmer calibration before adoption"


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
    accepted: str | None = None


@dataclass(frozen=True)
class Profile:
    version: str
    commit: str
    sums: str
    compiler: str
    evidence: str


def unique(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
    require(len(dict(pairs)) == len(pairs), "a field appears twice")
    return dict(pairs)


def accepted() -> Profile | None:
    """The one release a code owner accepted despite its changed prompt compiler."""
    entry = json.loads(ACCEPTED.read_text(encoding="utf-8"), object_pairs_hook=unique)
    if entry is None:
        return None
    names = [field.name for field in fields(Profile)]
    require(
        isinstance(entry, dict)
        and sorted(entry) == sorted(names)
        and all(isinstance(value, str) for value in entry.values()),
        "expected null or one object with the text fields " + ", ".join(names),
    )
    profile = Profile(**entry)
    version_tuple(profile.version)
    require(re.fullmatch("[0-9a-f]{40}", profile.commit), "expected a full commit")
    require(HASH.fullmatch(profile.sums), "expected the SHA256SUMS digest")
    require(HASH.fullmatch(profile.compiler), "expected the compiler's SHA-256")
    evidence = (ROOT / profile.evidence).resolve()
    require(
        EVIDENCE.fullmatch(profile.evidence)
        and evidence.is_relative_to(ROOT)
        and evidence.is_file(),
        "expected evidence to name a page under docs/ in this repository",
    )
    return profile


def compiler_at(repo: Path, commit: str) -> bytes | None:
    files = git(repo, "ls-tree", "-r", "--name-only", commit).decode().splitlines()
    return git(repo, "show", f"{commit}:{COMPILER}") if COMPILER in files else None


def review(
    repo: Path, baseline: str, version: str, commit: str, checksums: str
) -> tuple[str | None, str | None]:
    """The evidence that accepts a changed prompt compiler, and why one is held."""
    prompt = compiler_at(repo, commit)
    if prompt is not None and prompt == compiler_at(repo, baseline):
        return None, None
    try:
        profile = accepted()
    except (OSError, ValueError) as error:
        return None, f"{CHANGED}. {ACCEPTED.name} accepts nothing: {error}"
    if prompt is None or profile is None or profile.version != version:
        return None, CHANGED
    digest = hashlib.sha256(prompt).hexdigest()
    found = Profile(version, commit, checksums, digest, profile.evidence)
    if found != profile:
        differs = [
            field.name
            for field in fields(Profile)
            if getattr(found, field.name) != getattr(profile, field.name)
        ]
        return None, (
            f"{CHANGED}. {ACCEPTED.name} accepts a {version} with a different "
            + " and ".join(differs)
        )
    return profile.evidence, None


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
            *RUNTIME,
        )
        if not changed:
            return (
                str(review["reason"])
                + ". All four verified builds retain the same worker executable, inputs and library names."
            )
    return None


def digests(release: dict[str, Any]) -> dict[str, str]:
    assets: dict[str, str] = {}
    for asset in release["assets"]:
        name = asset["name"]
        require(name not in assets, "duplicate release asset")
        raw = asset.get("digest") or ""
        assets[name] = raw[7:] if raw.startswith("sha256:") else ""
    return assets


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
        releases[version] = digests(release)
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
    for tag, assets in published(catalog, current):
        commit = commit_for(repo, tag)
        package = package_at(repo, commit, tag)
        checksums = assets.get("SHA256SUMS", "")
        problems = []
        if not HASH.fullmatch(checksums):
            problems.append("Missing published SHA256SUMS digest")
        binary = worker_name(assets, tag)
        for os, flavor in FLAVORS:
            name = f"{binary}-{tag}-{os}-{flavor}.tar.gz"
            if not HASH.fullmatch(assets.get(name, "")):
                problems.append("Missing release asset or digest for " + name)
        skip = None if problems else unchanged(repo, last, commit, checksums)
        evidence, held = review(repo, baseline, tag, commit, checksums)
        if held:
            problems.append(held)
        last = Release(tag, commit, checksums, package, skip, problems, evidence)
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
        if r.accepted and not r.skip:
            reason = f"Accepted with its changed prompt compiler, see `{r.accepted}`. {reason}"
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
