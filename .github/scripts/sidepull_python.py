"""Check the Python server's frozen Sidepull set against the release it came from."""

from __future__ import annotations

import argparse
import json
import tarfile
from pathlib import Path
from typing import Any

from sidepull_artifacts import (
    CUDA_ARCHS,
    MACOS,
    RELEASES,
    download,
    require,
    sha,
    verify,
)
from sidepull_releases import digests

PINS = Path("src/sidepull_python.json")
BUILDER = "OttoOps/unridden"
SERVER = {"pyproject.toml", "unridden/api/app.py", "uv.lock"}


def check_source(directory: Path, pins: dict[str, Any], assets: dict[str, str]) -> None:
    name = f"sidepull-source-{pins['version']}.tar.gz"
    pin = pins["source"]
    require(assets.get(name) == pin["sha256"], f"GitHub's digest for {name} differs")
    archive = directory / name
    download(f"{RELEASES}/v{pins['version']}/{name}", archive)
    require(
        archive.stat().st_size == pin["size"] and sha(archive) == pin["sha256"],
        f"{name} differs from its pin",
    )
    with tarfile.open(archive) as tar:
        files = {entry.name.partition("/")[2] for entry in tar if entry.isfile()}
    missing = ", ".join(sorted(SERVER - files))
    require(not missing, f"the Python server requires {missing}")


def check(directory: Path, pins: dict[str, Any], release: dict[str, Any]) -> None:
    version = pins["version"]
    require(release["tag_name"] == "v" + version, "expected the pinned release")
    require(
        ".".join(map(str, pins["macos"])) == MACOS
        and pins["cuda_archs"] == [list(arch) for arch in CUDA_ARCHS],
        "the pinned hosts differ from the ones the workers support",
    )
    directory.mkdir(parents=True, exist_ok=True)
    check_source(directory, pins, digests(release))
    found = verify(
        directory, version, pins["commit"], pins["checksums_sha256"], BUILDER
    )
    require(len(pins["workers"]) == len(found["workers"]), "worker coverage changed")
    for pinned, worker in zip(pins["workers"], found["workers"]):
        require(
            pinned == worker,
            f"the pinned {worker['platform']} {worker['flavor']} worker differs from Sidepull {version}",
        )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--release", type=Path, required=True)
    parser.add_argument("--cache", type=Path, required=True)
    args = parser.parse_args()
    pins = json.loads(PINS.read_bytes())
    check(args.cache, pins, json.loads(args.release.read_bytes()))
    print(f"The Python server's files match Sidepull {pins['version']}")


if __name__ == "__main__":
    main()
