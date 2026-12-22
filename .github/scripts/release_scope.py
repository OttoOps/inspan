"""Print what a release run builds and installs, as GitHub job outputs.

A tag builds every target. A pull request builds the one the Linux install
test needs, and adds the rest only when its diff can change them. Linux compiles
the macOS build, and a Mac installs it.
"""

from __future__ import annotations

import json
import os
import re
import sys
from pathlib import Path

from ci_scope import pr_base
from is_release_bump import check_release_bump
from macos_scope import git, needs_macos

INSTALLED = {"target": "x86_64-unknown-linux-musl", "os": "ubuntu-latest"}
OTHER_LINUX = [
    {"target": "x86_64-unknown-linux-gnu", "os": "ubuntu-latest"},
    {"target": "aarch64-unknown-linux-gnu", "os": "ubuntu-24.04-arm"},
    {"target": "aarch64-unknown-linux-musl", "os": "ubuntu-24.04-arm"},
]
MAC = {"target": "aarch64-apple-darwin", "os": "ubuntu-24.04-arm"}
RELEASED = [INSTALLED, *OTHER_LINUX, MAC]
INSTALLED_ON = {INSTALLED["target"]: INSTALLED["os"], MAC["target"]: "macos-15"}

BUILD_PATHS = {
    ".github/actions/install-rust/action.yml",
    ".github/actions/install-rust/install.sh",
    ".github/workflows/release-build.yml",
    ".github/workflows/release.yml",
    ".github/scripts/release_scope.py",
    "Cargo.lock",
    "Cargo.toml",
    "build.rs",
}
TARGET_CODE_RE = re.compile(rb"target_arch|target_env|target_feature|target_pointer_width|consts::ARCH")


def needs_every_linux(base: str, head: str = "HEAD", repo: Path | None = None) -> bool:
    cwd = repo if repo is not None else Path.cwd()
    raw = git(["diff", "--name-only", "--no-renames", "-z", base, head], cwd)
    if raw is None:
        return True
    for path in map(os.fsdecode, raw.split(b"\0")[:-1]):
        if path in BUILD_PATHS:
            return True
        for rev in (base, head):
            blob = git(["show", f"{rev}:{path}"], cwd)
            if blob is not None and TARGET_CODE_RE.search(blob):
                return True
    return False


def release_bump(base: str) -> bool:
    try:
        return check_release_bump(base)[0]
    except Exception as error:
        print(f"not a pure release bump: {error}", file=sys.stderr)
        return False


def scope(event: str) -> tuple[bool, list[dict[str, str]]]:
    if event != "pull_request":
        return True, RELEASED
    base = pr_base()
    targets = [INSTALLED]
    if needs_every_linux(base):
        targets += OTHER_LINUX
    mac, reasons = needs_macos(base)
    for reason in reasons:
        print(reason, file=sys.stderr)
    if mac:
        targets.append(MAC)
    return not release_bump(base), targets


if __name__ == "__main__":
    build, targets = scope(os.environ["GITHUB_EVENT_NAME"])
    installs = [
        {"target": t["target"], "os": INSTALLED_ON[t["target"]], "ext": "tar.gz"}
        for t in targets
        if t["target"] in INSTALLED_ON
    ]
    print(f"build={json.dumps(build)}")
    print(f"targets={json.dumps(targets)}")
    print(f"installs={json.dumps(installs)}")
