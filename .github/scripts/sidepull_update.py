"""Select and prepare one reviewed Sidepull dependency proposal."""

from __future__ import annotations

import argparse
import json
import re
import shutil
import subprocess
import tempfile
import tomllib
from pathlib import Path
from typing import Any

from sidepull_artifacts import (
    FLAVORS,
    HASH,
    REPO,
    WORKER_NAMES,
    checksums_for,
    require,
    verify,
    worker_name,
)
from sidepull_releases import (
    Release,
    commit_for,
    describe,
    incomplete,
    newest,
    package_at,
    record,
    review,
    scan,
    version_tuple,
)

PINS = Path("src/sidepull_release.json")
CARGO = Path("Cargo.toml")
LOCKS = (Path("Cargo.lock"), Path("fuzz/Cargo.lock"))
URL = f"https://github.com/{REPO}"


def validate(pins: dict[str, Any]) -> None:
    version_tuple(pins["version"])
    require(re.fullmatch("[a-f0-9]{40}", pins["commit"]), "invalid commit")
    require(HASH.fullmatch(pins["checksums_sha256"]), "invalid release digest")
    require(
        pins.get("worker_name", "unridden-worker") in WORKER_NAMES,
        "invalid Sidepull worker name",
    )
    workers = pins["workers"]
    require(
        [(w["platform"], w["flavor"]) for w in workers] == list(FLAVORS),
        "worker coverage changed",
    )
    for w in workers:
        require(isinstance(w["size"], int) and w["size"] > 0, "missing asset size")
        require(HASH.fullmatch(w["sha256"]), "invalid asset digest")
        require(HASH.fullmatch(w["manifest_sha256"]), "invalid worker manifest digest")


def check_links(root: Path, pins: dict[str, Any]) -> None:
    validate(pins)
    tag, commit = "v" + pins["version"], pins["commit"]
    manifest = tomllib.loads((root / CARGO).read_text())
    linked = manifest["target"]["cfg(unix)"]["dependencies"]["unridden"]
    require(
        linked["git"] == URL
        and linked["tag"] == tag
        and linked["features"] == ["server"],
        "the linked provider does not match the worker release",
    )
    for file in LOCKS:
        packages = tomllib.loads((root / file).read_text())["package"]
        selected = [p for p in packages if p["name"] in ("unridden", "sidepull")]
        require(
            len(selected) == 1
            and selected[0]["source"] == f"git+{URL}?tag={tag}#{commit}"
            and selected[0]["name"] == linked.get("package", "unridden")
            and selected[0]["version"] == pins["version"],
            f"{file} is not locked to the verified worker commit",
        )


def check_workers(pins: dict[str, Any]) -> None:
    validate(pins)
    version, binary = pins["version"], pins.get("worker_name", "unridden-worker")
    with tempfile.TemporaryDirectory() as temp:
        listed = checksums_for(Path(temp), version, pins["checksums_sha256"])
    require(binary == worker_name(listed, version), "unexpected worker name")
    for w in pins["workers"]:
        name = f"{binary}-{version}-{w['platform']}-{w['flavor']}.tar.gz"
        require(listed.get(name) == w["sha256"], f"the proposal changed {name}")


def manifest_for(root: Path, pins: dict[str, Any], package: str) -> str:
    validate(pins)
    require(package in ("unridden", "sidepull"), "unexpected crate")
    current = json.loads((root / PINS).read_bytes())
    require(
        version_tuple(current["version"]) < version_tuple(pins["version"]),
        "pin must advance",
    )
    check_links(root, current)
    cargo_file = root / CARGO
    before = cargo_file.read_text()
    alias = 'package = "sidepull", ' if package == "sidepull" else ""
    dependency = (
        "unridden = { " + alias + f'git = "{URL}", tag = "v{pins["version"]}", '
        'optional = true, features = ["server"] }'
    )
    after, count = re.subn(
        r"^unridden = \{[^\n]+\}$", dependency, before, flags=re.MULTILINE
    )
    require(count == 1, "cannot identify the Sidepull alias")
    return after


def write_pins(root: Path, pins: dict[str, Any], package: str) -> None:
    (root / CARGO).write_text(manifest_for(root, pins, package))
    (root / PINS).write_text(json.dumps(pins, indent=2) + "\n")
    for lock in LOCKS:
        subprocess.run(
            [
                "cargo",
                "tree",
                "--manifest-path",
                str(lock.with_name("Cargo.toml")),
                "--depth",
                "0",
            ],
            check=True,
            cwd=root,
            timeout=600,
        )
    check_links(root, pins)


FILES = (CARGO, *LOCKS, PINS)


def select(data: Path) -> Release:
    items = [Release(**entry) for entry in json.loads(data.read_bytes())]
    candidate = newest(items)
    if candidate is None:
        raise ValueError("no relevant Sidepull release")
    version_tuple(candidate.version)
    return candidate


def prepare(root: Path, candidate: Release, cache: Path, out: Path) -> list[str]:
    out.mkdir(parents=True, exist_ok=True)
    if incomplete(candidate):
        return candidate.blockers
    pins = verify(
        cache / candidate.version, candidate.version, candidate.commit, candidate.sums
    )
    write_pins(root, pins, candidate.package)
    for path in FILES:
        target = out / path
        target.parent.mkdir(exist_ok=True, parents=True)
        shutil.copyfile(root / path, target)
    return candidate.blockers


def restore(root: Path, proposal: Path, candidate: Release, repo: Path) -> None:
    require(
        not candidate.blockers and not candidate.skip,
        "cannot publish a blocked release",
    )
    require(
        commit_for(repo, candidate.version) == candidate.commit,
        "the release tag moved after the scan",
    )
    require(
        package_at(repo, candidate.commit, candidate.version) == candidate.package,
        "the crate was renamed after the scan",
    )
    baseline = json.loads((root / PINS).read_bytes())["commit"]
    _, held = review(
        repo, baseline, candidate.version, candidate.commit, candidate.sums
    )
    require(not held, str(held))
    for path in FILES:
        file = proposal / path
        require(
            file.is_file()
            and not file.is_symlink()
            and file.resolve().is_relative_to(proposal.resolve()),
            "invalid file",
        )
    pins = json.loads((proposal / PINS).read_bytes())
    require(
        (pins["version"], pins["commit"], pins["checksums_sha256"])
        == (candidate.version, candidate.commit, candidate.sums),
        "release changed after review",
    )
    check_workers(pins)
    expected = manifest_for(root, pins, candidate.package)
    require(
        (proposal / CARGO).read_text() == expected, "unexpected changes to Cargo.toml"
    )
    check_links(proposal, pins)
    for path in FILES:
        shutil.copyfile(proposal / path, root / path)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    inspect = commands.add_parser("scan")
    inspect.add_argument("--catalog", type=Path, required=True)
    inspect.add_argument("--summary", type=Path, required=True)
    build = commands.add_parser("prepare")
    build.add_argument("--cache", type=Path, required=True)
    build.add_argument("--summary", type=Path, required=True)
    publish = commands.add_parser("restore")
    for cmd in (build, publish):
        cmd.add_argument("--proposal", type=Path, required=True)
    for cmd in (inspect, publish):
        cmd.add_argument("--repo", type=Path, required=True)
    for cmd in (inspect, build, publish):
        cmd.add_argument("--releases", type=Path, required=True)
        cmd.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    root = Path.cwd()
    current = json.loads((root / PINS).read_bytes())
    check_links(root, current)
    if args.command == "scan":
        catalog = json.loads(args.catalog.read_bytes())
        releases = scan(args.repo, catalog, current)
        key = record(releases, args.releases)
        candidate = newest(releases)
        with args.summary.open("a") as page:
            page.write(describe(releases))
        with args.output.open("a") as output:
            print("key=" + key, file=output)
            print("version=" + (candidate.version if candidate else ""), file=output)
    elif args.command == "prepare":
        candidate = select(args.releases)
        reasons = prepare(root, candidate, args.cache, args.proposal)
        with args.summary.open("a") as page:
            print(
                "\nThe release is incomplete, so its provenance was not checked.\n"
                if incomplete(candidate)
                else "\nVerified release provenance, archive digests and four worker manifests.\n",
                file=page,
            )
            for reason in reasons:
                print("- Blocked. " + reason, file=page)
        with args.output.open("a") as output:
            print("eligible=" + str(not reasons).lower(), file=output)
    else:
        candidate = select(args.releases)
        restore(root, args.proposal, candidate, args.repo)
        with args.output.open("a") as output:
            print("version=" + candidate.version, file=output)


if __name__ == "__main__":
    main()
