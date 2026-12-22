from __future__ import annotations

import os
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
INSTALL = ROOT / ".github" / "actions" / "install-rust" / "install.sh"

RUSTUP = """#!/bin/sh
echo "$@" >> "$FAKE/calls"
[ "$1" = toolchain ] || exit 0
left=$(cat "$FAKE/failures")
[ "$left" -eq 0 ] && exit 0
echo $((left - 1)) > "$FAKE/failures"
echo "error: could not download file" >&2
exit 7
"""


class TestInstallRust(unittest.TestCase):
    def setUp(self) -> None:
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.fake = Path(tmp.name)
        self.tool("rustup", RUSTUP)
        self.tool("rustc", "#!/bin/sh\necho rustc 1.0.0\n")
        self.tool("sleep", '#!/bin/sh\necho "$1" >> "$FAKE/sleeps"\n')

    def tool(self, name: str, body: str) -> None:
        path = self.fake / name
        path.write_text(body)
        path.chmod(0o755)

    def lines(self, name: str) -> list[str]:
        path = self.fake / name
        return path.read_text().splitlines() if path.exists() else []

    def install(self, failures: int = 0, **env: str) -> subprocess.CompletedProcess[str]:
        (self.fake / "failures").write_text(str(failures))
        return subprocess.run(
            [str(INSTALL)],
            env={
                "PATH": f"{self.fake}:{os.environ['PATH']}",
                "HOME": "/home/ci",
                "FAKE": str(self.fake),
                "GITHUB_ENV": str(self.fake / "env"),
                **env,
            },
            capture_output=True,
            text=True,
            check=False,
        )

    def test_installs_once_when_nothing_fails(self) -> None:
        done = self.install(TARGETS="a-b-c, d-e-f", COMPONENTS="rustfmt, clippy")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual(
            self.lines("calls"),
            [
                "toolchain install stable --profile minimal --no-self-update "
                + "--target a-b-c --target d-e-f --component rustfmt --component clippy",
                "default stable",
            ],
        )
        self.assertEqual(self.lines("sleeps"), [])

    def test_sets_what_the_build_cache_key_reads(self) -> None:
        self.assertEqual(self.install().returncode, 0)
        self.assertEqual(
            self.lines("env"),
            ["CARGO_HOME=/home/ci/.cargo", "CARGO_INCREMENTAL=0", "CARGO_TERM_COLOR=always"],
        )

    def test_keeps_values_the_job_already_set(self) -> None:
        self.assertEqual(
            self.install(CARGO_HOME="/cargo", CARGO_INCREMENTAL="1", CARGO_TERM_COLOR="never").returncode, 0
        )
        self.assertEqual(self.lines("env"), ["CARGO_HOME=/cargo", "CARGO_INCREMENTAL=1", "CARGO_TERM_COLOR=never"])

    def test_a_failed_download_is_tried_again(self) -> None:
        done = self.install(failures=2)
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual(len([c for c in self.lines("calls") if c.startswith("toolchain")]), 3)
        self.assertEqual(self.lines("sleeps"), ["5", "20"])

    def test_the_last_failure_fails_the_job_with_its_own_status(self) -> None:
        done = self.install(failures=99)
        self.assertEqual(done.returncode, 7)
        self.assertIn("could not download file", done.stderr)
        self.assertEqual(len(self.lines("calls")), 5)
        self.assertEqual(self.lines("sleeps"), ["5", "20", "45", "60"])
        self.assertEqual(self.lines("env"), [])


if __name__ == "__main__":
    unittest.main()
