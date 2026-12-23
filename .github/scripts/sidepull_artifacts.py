"""Verify a Sidepull release before proposing it as Inspan's Local runtime."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import tarfile
import tempfile
import urllib.request
from pathlib import Path, PurePosixPath
from typing import IO, Any

REPO = "OttoOps/sidepull"
RELEASES = f"https://github.com/{REPO}/releases/download"
API = f"https://api.github.com/repos/{REPO}"
FLAVORS = (
    ("linux-x64", "cpu"),
    ("linux-x64", "cuda12"),
    ("linux-x64", "cuda13"),
    ("macos-arm64", "metal"),
)
MACOS = "14.0"
CUDA_ARCHS = ((8, 0), (8, 6), (8, 9), (9, 0), (12, 0))
STABLE = re.compile(r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)")
HASH = re.compile("[0-9a-f]{64}")
WORKER_NAMES = ("sidepull-worker", "unridden-worker")


def worker_name(assets: dict[str, str], version: str) -> str:
    for name in WORKER_NAMES:
        if any(file.startswith(f"{name}-{version}-") for file in assets):
            return name
    return WORKER_NAMES[0]


def require(ok: object, reason: str) -> None:
    if not ok:
        raise ValueError(reason)


def digest(stream: IO[bytes]) -> str:
    result = hashlib.sha256()
    while chunk := stream.read(1024 * 1024):
        result.update(chunk)
    return result.hexdigest()


def sha(path: Path) -> str:
    with path.open("rb") as src:
        return digest(src)


def download(url: str, path: Path) -> None:
    if path.is_file():
        return
    with tempfile.TemporaryDirectory(dir=path.parent) as tmp:
        partial = Path(tmp) / "download"
        with (
            urllib.request.urlopen(url, timeout=120) as source,
            partial.open("xb") as dest,
        ):
            shutil.copyfileobj(source, dest)
        partial.replace(path)


def attest(
    path: Path, expected: str, version: str, commit: str, builder: str = REPO
) -> None:
    options = [
        "gh",
        "attestation",
        "verify",
        str(path),
        "--repo",
        builder,
        "--source-ref",
        f"refs/tags/v{version}",
        "--source-digest",
        commit,
        "--signer-workflow",
        f"{builder}/.github/workflows/release.yml",
        "--format",
        "json",
    ]
    with tempfile.TemporaryDirectory() as temp:
        if not os.getenv("GH_TOKEN"):
            response = Path(temp) / "response.json"
            download(f"{API}/attestations/sha256:{expected}", response)
            records = json.loads(response.read_bytes())["attestations"]
            require(records, f"{path.name} has no GitHub provenance")
            bundle = Path(temp) / "bundle.jsonl"
            bundle.write_text("".join(json.dumps(r["bundle"]) + "\n" for r in records))
            options.extend(["--bundle", str(bundle)])
        proof = subprocess.run(options, check=True, stdout=subprocess.PIPE, timeout=150)
        require(json.loads(proof.stdout), f"no verified build for {path.name}")
    print(
        f"Verified release workflow, tag and source commit for {path.name}", flush=True
    )


def worker(path: Path, platform: str, flavor: str, binary: str) -> str:
    require(binary in WORKER_NAMES, "invalid Sidepull worker name")
    executable = f"build/{binary}"
    with tarfile.open(path, "r|gz") as tar:
        metadata: dict[str, Any] | None = None
        manifest = ""
        hashes: dict[str, str] = {}
        names: set[str] = set()
        for entry in tar:
            name = entry.name.removeprefix("./")
            member = PurePosixPath(name)
            require(
                not member.is_absolute() and ".." not in member.parts,
                "invalid archive path",
            )
            require(name not in names, f"duplicate file in {path.name}")
            names.add(name)
            if not entry.isfile():
                require(
                    entry.isdir()
                    or (
                        entry.issym()
                        and member.parent == PurePosixPath("runtime")
                        and entry.linkname not in ("", ".", "..")
                        and "/" not in entry.linkname
                    ),
                    "unexpected archive entry",
                )
                continue
            if name == executable:
                require(entry.mode & 0o111, "worker lacks executable permissions")
            content = tar.extractfile(entry)
            if content is None:
                raise ValueError(f"cannot read {name}")
            if name == "build.json":
                require(entry.size <= 1024 * 1024, "oversized worker manifest")
                raw = content.read()
                metadata = json.loads(raw)
                manifest = hashlib.sha256(raw).hexdigest()
                hashes[name] = manifest
            else:
                hashes[name] = digest(content)
    if metadata is None:
        raise ValueError(f"missing build.json in {path.name}")
    expected = {
        "schema_version": 2,
        "platform": platform,
        "backend": "cuda" if flavor.startswith("cuda") else flavor,
        "prepared_capability": "rubric-prefix-v1",
        "execution_mode": "full",
        "generated_tokens": 0,
        "callbacks_enabled": False,
        "executable": executable,
        "runtime_dir": "runtime",
    }
    for field, value in expected.items():
        require(metadata.get(field) == value, f"{path.name} changed {field}")
    require(
        executable in hashes and hashes[executable] == metadata["executable_sha256"],
        "worker executable changed",
    )
    if flavor.startswith("cuda"):
        archs = set(str(metadata["cuda_architectures"]).split(";"))
        require(
            {f"{major}{minor}" for major, minor in CUDA_ARCHS} <= archs,
            "CUDA architecture support changed",
        )
    if platform == "macos-arm64":
        require(
            metadata["macos_deployment_target"] == MACOS,
            "macOS deployment target changed",
        )
    libraries = metadata["runtime_sha256"]
    require(isinstance(libraries, dict) and libraries, "missing worker libraries")
    require(
        {n.removeprefix("runtime/") for n in hashes if n.startswith("runtime/")}
        == set(libraries),
        "unlisted or missing runtime library",
    )
    for name, value in libraries.items():
        require(
            HASH.fullmatch(value) and hashes.get("runtime/" + name) == value,
            f"{path.name} failed library verification for {name}",
        )
    return manifest


def sums(path: Path) -> dict[str, str]:
    result: dict[str, str] = {}
    for line in path.read_text().splitlines():
        sha256, name = line.split("  ", 1)
        require(
            HASH.fullmatch(sha256) and name not in result,
            "malformed or duplicate checksum",
        )
        result[name] = sha256
    return result


def checksums_for(directory: Path, version: str, checksums: str) -> dict[str, str]:
    table = directory / "SHA256SUMS"
    download(f"{RELEASES}/v{version}/SHA256SUMS", table)
    require(sha(table) == checksums, "the published SHA256SUMS digest changed")
    return sums(table)


def verify(
    directory: Path, version: str, commit: str, checksums: str, builder: str = REPO
) -> dict[str, Any]:
    require(STABLE.fullmatch(version), "expected a stable release")
    require(re.fullmatch("[0-9a-f]{40}", commit), "expected an exact Git commit")
    require(HASH.fullmatch(checksums), "release lacks the SHA256SUMS digest")
    directory.mkdir(parents=True, exist_ok=True)
    base = f"{RELEASES}/v{version}"
    listed = checksums_for(directory, version, checksums)

    def artifact(name: str) -> tuple[Path, dict[str, Any]]:
        require(name in listed, f"release lacks {name}")
        archive = directory / name
        download(f"{base}/{name}", archive)
        require(sha(archive) == listed[name], f"checksum failed for {name}")
        attest(archive, listed[name], version, commit, builder)
        return archive, {"size": archive.stat().st_size, "sha256": listed[name]}

    binary = worker_name(listed, version)
    workers: list[dict[str, Any]] = []
    for platform, flavor in FLAVORS:
        archive, pin = artifact(f"{binary}-{version}-{platform}-{flavor}.tar.gz")
        manifest = worker(archive, platform, flavor, binary)
        workers.append(
            {"platform": platform, "flavor": flavor, **pin, "manifest_sha256": manifest}
        )
    return {
        "version": version,
        "commit": commit,
        "checksums_sha256": checksums,
        "worker_name": binary,
        "workers": workers,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", required=True)
    parser.add_argument("--commit", required=True)
    parser.add_argument("--checksums", required=True)
    parser.add_argument("--cache", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    pins = verify(args.cache, args.version, args.commit, args.checksums)
    args.out.write_text(json.dumps(pins, indent=2) + "\n")


if __name__ == "__main__":
    main()
