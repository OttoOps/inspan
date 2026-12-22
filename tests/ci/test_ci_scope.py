from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
import textwrap
import unittest
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
SCOPE = ROOT / ".github" / "scripts" / "ci_scope.py"
RELEASE_SCOPE = ROOT / ".github" / "scripts" / "release_scope.py"
CI = ROOT / ".github" / "workflows" / "ci.yml"


class RepoCase(unittest.TestCase):
    def setUp(self) -> None:
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.repo = Path(tmp.name)
        self.git("init", "-q")
        self.git("config", "user.name", "CI test")
        self.git("config", "user.email", "ci@example.invalid")
        self.write("web/board.ts")
        self.version("1.0.0")
        self.commit()
        self.base = self.git("rev-parse", "HEAD")

    def git(self, *args: str) -> str:
        return subprocess.check_output(["git", *args], cwd=self.repo, text=True).strip()

    def write(self, path: str, content: str = "changed\n") -> None:
        target = self.repo / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(content, encoding="utf-8")
        self.git("add", "--", path)

    def version(self, version: str) -> None:
        package = f'name = "inspan"\nversion = "{version}"\n'
        self.write("Cargo.toml", "[package]\n" + package)
        self.write("Cargo.lock", "[[package]]\n" + package)

    def commit(self) -> None:
        self.git("commit", "--no-gpg-sign", "-qm", "fixture")

    def scope(self, event: str = "pull_request", *, base: str | None = None) -> Any:
        head = self.git("rev-parse", "HEAD")
        if event == "pull_request" and head != self.base:
            self.git("checkout", "--detach", "-q", self.base)
            self.git("merge", "--no-gpg-sign", "--no-ff", "--no-edit", "-q", head)
        try:
            return self.run_scope(event, self.base if base is None else base, head)
        finally:
            self.git("checkout", "--detach", "-q", head)

    def run_scope(self, event: str, base: str, head: str) -> Any:
        raise NotImplementedError


class TestScope(RepoCase):
    def run_scope(self, event: str, base: str, head: str) -> tuple[bool, bool, bool]:
        text = subprocess.check_output(
            [sys.executable, SCOPE, base],
            cwd=self.repo,
            env={**os.environ, "GITHUB_EVENT_NAME": event, "PR_HEAD": head},
            text=True,
            stderr=subprocess.PIPE,
        )
        out = dict(line.split("=", 1) for line in text.splitlines())
        code, macos = json.loads(out["code"]), json.loads(out["macos"])
        self.assertEqual(json.loads(out["macos_build"]), macos or (code and event == "push"))
        return code, json.loads(out["web"]), macos

    def test_backend_pr_keeps_native_checks_and_queue_checks_the_board(self) -> None:
        self.version("1.1.0")
        for path in [
            "src/store.rs",
            "tests/all.rs",
            "docs/guide.md",
            "fuzz/Cargo.lock",
            "skills/review/SKILL.md",
            ".cargo/config.toml",
            "rustfmt.toml",
        ]:
            self.write(path)
        self.commit()
        self.assertEqual(self.scope(), (True, False, False))
        self.assertEqual(self.scope("merge_group"), (True, True, False))
        self.write("src/port.rs", '#[cfg(target_os = "macos")]\n')
        self.commit()
        self.assertEqual(self.scope(), (True, False, True))

    def test_every_board_input_and_unknown_paths_require_both(self) -> None:
        for path in [
            "web/e2e/board.spec.ts",
            "web/odd\nname.ts",
            "web/package-lock.json",
            "src/pcm-worklet.js",
            "src/pair.html",
            "new/input",
            "new/input.md",
            "build.rs",
            ".github/scripts/ci_scope.py",
            ".github/actions/macos-cross/requirements.txt",
            ".github/actions/install-rust/install.sh",
            ".github/workflows/ci.yml",
        ]:
            with self.subTest(path=path):
                self.write(path)
                self.write("src/lib.rs", path)
                self.commit()
                mac = path == "build.rs" or path.startswith(".github/")
                self.assertEqual(self.scope(), (True, True, mac))
                self.base = self.git("rev-parse", "HEAD")

    def test_native_inputs_outside_the_rust_tree(self) -> None:
        for path, mac in [
            ("deploy/inspan.service", False),
            ("deploy/com.ottoops.inspan.plist", True),
            ("deploy/install.sh", True),
            ("docs/evals/t3-routing/variants/W.json", False),
        ]:
            with self.subTest(path=path):
                self.write(path)
                self.commit()
                self.assertEqual(self.scope(), (True, False, mac))
                self.base = self.git("rev-parse", "HEAD")

    def test_moving_a_board_file_out_still_runs_the_board(self) -> None:
        self.git("mv", "web/board.ts", "README.md")
        self.commit()
        self.assertEqual(self.scope(), (True, True, False))

    def test_docs_and_release_only(self) -> None:
        for path in [
            "docs/guide.md",
            "docs/evals/t3-routing/README.md",
            "deploy/install.ps1",
            ".github/scripts/install_legacy.sh",
            "README.md",
            "LICENSE",
            "NOTICE",
            ".coderabbit.yaml",
            ".gitignore",
        ]:
            self.write(path)
        self.commit()
        self.assertEqual(self.scope(), (False, False, False))
        self.assertEqual(self.scope("push"), (False, False, False))
        self.base = self.git("rev-parse", "HEAD")
        self.version("1.1.0")
        self.write("CHANGELOG.md")
        self.commit()
        self.assertEqual(self.scope(), (False, False, False))
        self.write("web/index.html")
        self.commit()
        self.assertEqual(self.scope(), (True, True, False))

    def test_only_the_local_release_version_may_drift_in_the_fuzz_lock(self) -> None:
        def check(local: str, dep: str) -> int:
            self.write(
                "fuzz/Cargo.lock",
                f'[[package]]\nname = "inspan"\nversion = "{local}"\n'
                f'[[package]]\nname = "arbitrary"\nversion = "{dep}"\n',
            )
            return subprocess.run(
                [sys.executable, SCOPE.with_name("check_fuzz_lock.py")],
                cwd=self.repo,
                capture_output=True,
                check=False,
            ).returncode

        self.assertNotEqual(check("0.9.0", "1.0.0"), 0)
        self.commit()
        self.assertEqual(check("0.9.0", "1.0.0"), 0)
        self.assertEqual(check("1.0.0", "1.0.0"), 0)
        self.assertNotEqual(check("1.0.0", "1.1.0"), 0)

    def test_a_stale_event_base_does_not_count_other_merged_changes(self) -> None:
        old = self.base
        self.write("web/elsewhere.ts")
        self.commit()
        self.base = self.git("rev-parse", "HEAD")
        self.write("src/store.rs")
        self.commit()
        self.assertEqual(self.scope(base=old), (True, False, False))

    def test_release_and_ci_require_the_same_merge_parents(self) -> None:
        self.write("src/port\nname.rs", '#[cfg(target_os = "macos")]\n')
        self.commit()
        head = self.git("rev-parse", "HEAD")
        self.git("checkout", "--detach", "-q", self.base)
        self.git("merge", "--no-gpg-sign", "--no-ff", "--no-edit", "-q", head)
        self.assertEqual(self.run_scope("pull_request", "", head), (True, False, True))
        base = subprocess.check_output(
            [sys.executable, SCOPE, "--pr-base"], cwd=self.repo, env={**os.environ, "PR_HEAD": head}, text=True
        )
        self.assertEqual(base.strip(), self.base)
        with self.assertRaises(subprocess.CalledProcessError):
            self.run_scope("pull_request", "", self.base)

    def test_push_missing_base_empty_diff_and_bad_diff(self) -> None:
        with self.assertRaises(subprocess.CalledProcessError):
            self.run_scope("pull_request", self.base, self.base)
        self.assertEqual(self.scope("merge_group"), (True, True, True))
        self.base = ""
        self.assertEqual(self.scope("push"), (True, True, False))
        self.assertEqual(self.scope("merge_group"), (True, True, True))
        self.base = "missing"
        with self.assertRaises(subprocess.CalledProcessError):
            self.scope("merge_group")


class TestReleaseScope(RepoCase):
    MUSL = "x86_64-unknown-linux-musl"
    MAC = "aarch64-apple-darwin"
    EVERY_LINUX = [
        MUSL,
        "x86_64-unknown-linux-gnu",
        "aarch64-unknown-linux-gnu",
        "aarch64-unknown-linux-musl",
    ]

    def run_scope(self, event: str, base: str, head: str) -> tuple[bool, list[str], list[str]]:
        text = subprocess.check_output(
            [sys.executable, RELEASE_SCOPE],
            cwd=self.repo,
            env={**os.environ, "GITHUB_EVENT_NAME": event, "PR_HEAD": head},
            text=True,
            stderr=subprocess.PIPE,
        )
        out = {key: json.loads(value) for key, value in (line.split("=", 1) for line in text.splitlines())}
        return out["build"], [t["target"] for t in out["targets"]], [t["target"] for t in out["installs"]]

    def test_a_tag_builds_every_target_and_installs_on_both_systems(self) -> None:
        self.version("1.1.0")
        self.commit()
        self.assertEqual(self.scope("push"), (True, [*self.EVERY_LINUX, self.MAC], [self.MUSL, self.MAC]))

    def test_an_ordinary_pull_request_builds_what_the_install_test_needs(self) -> None:
        self.write("src/store.rs")
        self.write("web/board.ts", "wider\n")
        self.commit()
        self.assertEqual(self.scope(), (True, [self.MUSL], [self.MUSL]))

    def test_a_change_that_can_break_one_target_builds_them_all(self) -> None:
        for path, content, mac in [
            ("Cargo.toml", '[package]\nname = "inspan"\nversion = "1.0.0"\nedition = "2024"\n', False),
            ("Cargo.lock", '[[package]]\nname = "inspan"\nversion = "1.0.0"\n\n[[package]]\nname = "a"\n', False),
            ("build.rs", "fn main() {}\n", True),
            (".github/workflows/release.yml", "name: release\n", True),
            (".github/scripts/release_scope.py", "changed\n", True),
            ("src/arch.rs", '#[cfg(target_arch = "aarch64")]\n', False),
            ("src/env.rs", '#[cfg(target_env = "musl")]\n', False),
            ("src/feature.rs", '#[cfg(target_feature = "crt-static")]\n', False),
            ("src/width.rs", '#[cfg(target_pointer_width = "64")]\n', False),
            ("src/consts.rs", "std::env::consts::ARCH\n", False),
        ]:
            with self.subTest(path=path):
                self.write(path, content)
                self.commit()
                targets = [*self.EVERY_LINUX, *([self.MAC] if mac else [])]
                installs = [self.MUSL, *([self.MAC] if mac else [])]
                self.assertEqual(self.scope(), (True, targets, installs))
                self.base = self.git("rev-parse", "HEAD")

    def test_removing_target_code_builds_them_all(self) -> None:
        self.write("src/arch.rs", '#[cfg(target_arch = "aarch64")]\n')
        self.commit()
        self.base = self.git("rev-parse", "HEAD")
        self.write("src/arch.rs", "gone\n")
        self.commit()
        self.assertEqual(self.scope(), (True, self.EVERY_LINUX, [self.MUSL]))

    def test_a_broken_manifest_still_reaches_cargo(self) -> None:
        self.write("Cargo.toml", "[package\n")
        self.write("Cargo.lock", "changed\n")
        self.commit()
        self.assertEqual(self.scope(), (True, self.EVERY_LINUX, [self.MUSL]))

    def test_macos_code_adds_only_the_mac(self) -> None:
        self.write("src/port.rs", '#[cfg(target_os = "macos")]\n')
        self.commit()
        self.assertEqual(self.scope(), (True, [self.MUSL, self.MAC], [self.MUSL, self.MAC]))

    def test_a_release_pull_request_builds_nothing(self) -> None:
        self.version("1.1.0")
        self.commit()
        self.assertFalse(self.scope()[0])


class TestRequiredCheck(unittest.TestCase):
    def test_gate_accepts_only_the_selected_jobs(self) -> None:
        job = CI.read_text(encoding="utf-8").split("\n  check:\n", 1)[1]
        script = textwrap.dedent(job.split("        run: |\n", 1)[1])

        def passes(**env: str) -> bool:
            return (
                subprocess.run(
                    ["bash", "-e", "-c", script], env=env, capture_output=True, check=False
                ).returncode
                == 0
            )

        def selected(native: bool, board: bool, compiled: bool, mac: bool) -> dict[str, str]:
            env = {"CHANGES": "success", "CODE": json.dumps(native), "WEB_CHANGED": json.dumps(board)}
            env |= {"MACOS_BUILD_NEEDED": json.dumps(compiled), "MACOS_NEEDED": json.dumps(mac)}
            for needed, names in [
                (native, ("BUNDLE", "LINT", "PLATFORM", "SENTINEL")),
                (board, ("WEB", "E2E")),
                (compiled, ("MACOS_LINT", "MACOS_BUILD")),
                (mac, ("MACOS",)),
            ]:
                env |= dict.fromkeys(names, "success" if needed else "skipped")
            return env

        for selection in [
            (False, False, False, False),
            (True, False, False, False),
            (True, True, False, False),
            (True, True, True, False),
            (True, False, True, True),
            (True, True, True, True),
        ]:
            env = selected(*selection)
            self.assertTrue(passes(**env), env)
            for key, value in env.items():
                for wrong in {"", "cancelled", "failure", "skipped", "success"} - {value}:
                    self.assertFalse(passes(**{**env, key: wrong}), (env, key, wrong))
        for impossible in [
            (False, True, False, False),
            (True, True, False, True),
            (False, False, True, False),
            (False, False, True, True),
        ]:
            self.assertFalse(passes(**selected(*impossible)), impossible)
