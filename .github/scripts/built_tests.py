"""Move compiled tests from the machine that built them to the one that runs them.

`list` reads `cargo test --no-run --message-format json` on stdin, records the
test binaries in target/built-tests.txt and prints every file the run needs.

`run` runs the recorded binaries the way `cargo test --no-fail-fast` does.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
from collections.abc import Iterable
from pathlib import Path

LIST = Path("target/built-tests.txt")


def executables(messages: Iterable[str], root: Path) -> tuple[list[str], list[str]]:
    tests: list[str] = []
    helpers: list[str] = []
    for line in messages:
        message = json.loads(line)
        if message["reason"] == "compiler-artifact" and message["executable"]:
            path = Path(message["executable"]).relative_to(root).as_posix()
            (tests if message["profile"]["test"] else helpers).append(path)
    return tests, helpers


def list_files() -> int:
    tests, helpers = executables(sys.stdin, Path.cwd())
    if not tests:
        print("cargo built no test binaries", file=sys.stderr)
        return 1
    LIST.write_text("".join(f"{path}\n" for path in tests), encoding="utf-8")
    print("\n".join([LIST.as_posix(), *tests, *helpers]))
    return 0


def run() -> int:
    root = Path.cwd()
    failed = []
    for path in LIST.read_text(encoding="utf-8").splitlines():
        print(f"     Running {path}", flush=True)
        done = subprocess.run([root / path], cwd=root, env={**os.environ, "CARGO_MANIFEST_DIR": str(root)}, check=False)
        if done.returncode:
            failed.append(f"{path} exited {done.returncode}")
    for line in failed:
        print(f"::error::{line}")
    return int(bool(failed))


if __name__ == "__main__":
    match sys.argv[1:]:
        case ["list"]:
            raise SystemExit(list_files())
        case ["run"]:
            raise SystemExit(run())
    raise SystemExit("usage: built_tests.py list|run")
