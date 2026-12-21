"""Select native and static board checks from the pull request's complete diff."""

from __future__ import annotations

import json
import os
import subprocess
import sys

from is_release_bump import check_release_bump
from macos_scope import needs_macos

LINUX = ["ubuntu-latest", "ubuntu-24.04-arm"]
EVERY = [*LINUX, "macos-15"]
NATIVE_FILES = {
    "deploy/inspan.service",
    "deploy/com.ottoops.inspan.plist",
    "deploy/install.sh",
    "docs/evals/t3-routing/variants/W.json",
}


def build_input(path: str) -> bool:
    if path == ".github/workflows/ci.yml" or path in NATIVE_FILES:
        return True
    if path.startswith(".github/scripts/") and path.endswith(".py"):
        return True
    if path.startswith(("docs/", "deploy/", ".github/")):
        return False
    if "/" in path:
        return True
    return not path.endswith(".md") and path not in {"LICENSE", "NOTICE", ".coderabbit.yaml", ".gitignore"}


def native_only(path: str) -> bool:
    return (
        (path.startswith(("src/", "crates/")) and path.endswith((".rs", "/Cargo.toml")))
        or path.startswith(("tests/", "skills/", "fuzz/", ".cargo/"))
        or path in {"Cargo.toml", "Cargo.lock", "rustfmt.toml"}
        or path in NATIVE_FILES
    )


def pr_base() -> str:
    parents = subprocess.check_output(["git", "show", "-s", "--format=%P", "HEAD"], text=True).split()
    if len(parents) != 2 or parents[1] != os.environ.get("PR_HEAD"):
        raise SystemExit("The checked-out merge must include the pull request head as its second parent")
    return parents[0]


def scope(base: str, event: str) -> tuple[bool, bool, list[str]]:
    if event == "pull_request":
        base = pr_base()
    if not base:
        return True, True, LINUX if event == "push" else EVERY
    diff = subprocess.check_output(["git", "diff", "--name-only", "--no-renames", "-z", base, "HEAD"])
    if not diff:
        return True, True, EVERY
    paths = [os.fsdecode(p) for p in diff.split(b"\0") if p]
    inputs = [p for p in paths if build_input(p)]
    if not inputs or check_release_bump(base)[0]:
        return False, False, LINUX
    web = event != "pull_request" or any(not native_only(path) for path in inputs)
    mac, reasons = needs_macos(base)
    for reason in reasons:
        print(reason, file=sys.stderr)
    return True, web, EVERY if mac else LINUX


if __name__ == "__main__":
    if sys.argv[1:] == ["--pr-base"]:
        print(pr_base())
        raise SystemExit(0)
    code, web, runners = scope(sys.argv[1], os.environ["GITHUB_EVENT_NAME"])
    print(f"code={json.dumps(code)}")
    print(f"web={json.dumps(web)}")
    print(f"os={json.dumps(runners)}")
