from __future__ import annotations

import io
import os
import re
import subprocess
import sys
import tempfile
import unittest
from contextlib import redirect_stderr
from datetime import UTC, datetime, timedelta
from pathlib import Path
from typing import Any
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / ".github" / "scripts"))

import release_ahead  # noqa: E402

WORKFLOWS = ROOT / ".github" / "workflows"


class RepoCase(unittest.TestCase):
    def setUp(self) -> None:
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.origin = Path(tmp.name) / "origin"
        self.origin.mkdir()
        self.git("init", "-q", "-b", "main")
        self.git("config", "user.name", "CI test")
        self.git("config", "user.email", "ci@example.invalid")
        self.git("config", "uploadpack.allowAnySHA1InWant", "true")
        self.push = self.commit("1.0.0")
        self.clone = Path(tmp.name) / "clone"
        self.addCleanup(os.chdir, os.getcwd())
        err = io.StringIO()
        quiet = redirect_stderr(err)
        quiet.__enter__()
        self.addCleanup(quiet.__exit__, None, None, None)

    def git(self, *args: str, cwd: Path | None = None) -> str:
        return subprocess.check_output(
            ["git", *args], cwd=cwd or self.origin, text=True, stderr=subprocess.DEVNULL
        ).strip()

    def commit(self, version: str, **files: str) -> str:
        package = f'name = "inspan"\nversion = "{version}"\n'
        for name, text in {
            "Cargo.toml": f"[package]\n{package}",
            "Cargo.lock": f"[[package]]\n{package}",
            "CHANGELOG.md": version,
            **files,
        }.items():
            (self.origin / name).write_text(text, encoding="utf-8")
            self.git("add", name)
        self.git("commit", "--no-gpg-sign", "-qm", version)
        return self.git("rev-parse", "HEAD")

    def checkout(self, commit: str, depth: int) -> None:
        self.clone.mkdir()
        self.git("init", "-q", cwd=self.clone)
        self.git("remote", "add", "origin", f"file://{self.origin}", cwd=self.clone)
        self.git("fetch", "-q", f"--depth={depth}", "origin", commit, cwd=self.clone)
        self.git("checkout", "-q", "FETCH_HEAD", cwd=self.clone)
        os.chdir(self.clone)


class TestPlan(RepoCase):
    def release(self, version: str = "1.1.0", **files: str) -> str:
        self.git("checkout", "-q", "-b", "release-plz-2026-01-01", "main")
        commit = self.commit(version, **files)
        self.git("checkout", "-q", "main")
        return commit

    def test_the_release_commit_on_this_push_is_built(self) -> None:
        commit = self.release()
        self.checkout(self.push, 1)
        out = release_ahead.plan()
        self.assertEqual(out["ref"], commit)
        self.assertEqual(out["version"], "1.1.0")
        self.assertEqual(out["tree"], self.git("rev-parse", f"{commit}^{{tree}}"))
        self.assertIn("aarch64-apple-darwin", out["targets"])

    def test_a_release_commit_on_an_older_push_is_not(self) -> None:
        self.release()
        newer = self.commit("1.0.0", **{"code.rs": "new"})
        self.checkout(newer, 1)
        self.assertEqual(release_ahead.plan(), {})

    def test_a_branch_that_changes_code_is_not(self) -> None:
        self.release(**{"code.rs": "not reviewed"})
        self.checkout(self.push, 1)
        self.assertEqual(release_ahead.plan(), {})

    def test_code_hidden_under_a_version_bump_is_not(self) -> None:
        self.git("checkout", "-q", "-b", "release-plz-2026-01-01", "main")
        self.commit("1.0.0", **{"code.rs": "not reviewed"})
        self.commit("1.1.0")
        self.git("checkout", "-q", "main")
        self.checkout(self.push, 1)
        self.assertEqual(release_ahead.plan(), {})

    def test_a_branch_replaced_before_the_fetch_is_not(self) -> None:
        self.checkout(self.push, 1)
        gone = f"{'1' * 40}\trefs/heads/release-plz-2026-01-01"
        real = release_ahead.git
        with mock.patch.object(release_ahead, "git", lambda *a: gone if a[0] == "ls-remote" else real(*a)):
            self.assertEqual(release_ahead.plan(), {})

    def test_no_release_branch(self) -> None:
        self.checkout(self.push, 1)
        self.assertEqual(release_ahead.plan(), {})

    def test_newest_release_branch_is_checked_first(self) -> None:
        self.git("checkout", "-q", "-b", "release-plz-2026-01-01", "main")
        self.commit("1.0.1", **{"code.rs": "old"})
        self.git("checkout", "-q", "main")
        newest = self.commit("1.0.0", **{"code.rs": "newer"})
        self.git("checkout", "-q", "-b", "release-plz-2026-02-01", "main")
        commit = self.commit("1.1.0")
        self.git("checkout", "-q", "main")
        self.checkout(newest, 1)
        fetches: list[str] = []
        real = release_ahead.git

        def spy(*args: str) -> str:
            if args[0] == "fetch":
                fetches.append(args[-1])
            return real(*args)

        with mock.patch.object(release_ahead, "git", spy):
            out = release_ahead.plan()
        self.assertEqual(out["ref"], commit)
        self.assertEqual(fetches, [commit])

    def test_explicit_push_sha_works_even_if_head_moved(self) -> None:
        commit = self.release()
        self.checkout(self.push, 1)
        self.git("fetch", "-q", "--depth=2", "origin", commit, cwd=self.clone)
        self.git("checkout", "-q", commit, cwd=self.clone)
        with mock.patch.dict(os.environ, {"RELEASE_AHEAD_PUSH": self.push}):
            out = release_ahead.plan()
        self.assertEqual(out["ref"], commit)
        self.assertEqual(out["version"], "1.1.0")


class TestFind(RepoCase):
    def setUp(self) -> None:
        super().setUp()
        tag = self.commit("1.1.0")
        self.checkout(tag, 2)
        self.tree = self.git("rev-parse", f"{tag}^{{tree}}")
        self.asked: list[str] = []
        self.runs: list[dict[str, Any]] = [{"id": 7, "status": "in_progress", "html_url": "run 7"}]
        self.jobs: list[dict[str, Any]] = [{"name": "build", "conclusion": None}]
        self.artifacts: list[dict[str, Any]] = []
        self.sleeps = 0
        for patch in (
            mock.patch.dict(os.environ, {"GITHUB_REPOSITORY": "acme/widgets"}),
            mock.patch.object(release_ahead, "api", self.api),
            mock.patch.object(release_ahead.time, "sleep", self.sleep),
            mock.patch.object(release_ahead.time, "monotonic", lambda: float(self.sleeps * 15)),
        ):
            patch.start()
            self.addCleanup(patch.stop)

    def api(self, path: str) -> dict[str, Any]:
        self.asked.append(path)
        if "/workflows/" in path:
            return {"workflow_runs": self.runs}
        return {"jobs": self.jobs} if "/jobs" in path else {"artifacts": self.artifacts}

    def sleep(self, _: float) -> None:
        self.sleeps += 1

    def built(self, **changed: dict[str, Any]) -> list[dict[str, Any]]:
        week = (datetime.now(UTC) + timedelta(days=7)).isoformat()
        names = [f"release-tree-{self.tree}", *(f"inspan-1.1.0-{r['target']}" for r in release_ahead.RELEASED)]
        return [{"name": n, "expired": False, "expires_at": week, **changed.get(n, {})} for n in names]

    def test_a_finished_build_of_the_tagged_tree_is_used(self) -> None:
        self.artifacts = self.built()
        self.assertEqual(release_ahead.find(), {"run": "7"})
        self.assertEqual(
            self.asked,
            [
                "repos/acme/widgets/actions/workflows/release-plz.yml/runs"
                f"?branch=main&event=push&head_sha={self.push}&per_page=1",
                "repos/acme/widgets/actions/runs/7/artifacts?per_page=100",
            ],
        )

    def test_a_running_build_is_waited_for(self) -> None:
        self.jobs.append({"name": "release", "conclusion": "failure"})

        def sleep(_: float) -> None:
            self.sleeps += 1
            if self.sleeps == 3:
                self.artifacts = self.built()

        with mock.patch.object(release_ahead.time, "sleep", sleep):
            self.assertEqual(release_ahead.find(), {"run": "7"})
        self.assertEqual(self.sleeps, 3)

    def test_a_running_build_with_early_marker_is_waited_for(self) -> None:
        self.artifacts = [self.built()[0]]
        self.jobs = [
            {"name": "release", "conclusion": "failure"},
            {"name": "release build / build (aarch64-apple-darwin)", "status": "in_progress", "conclusion": None},
        ]

        def sleep(_: float) -> None:
            self.sleeps += 1
            if self.sleeps == 2:
                self.artifacts = self.built()

        with mock.patch.object(release_ahead.time, "sleep", sleep):
            self.assertEqual(release_ahead.find(), {"run": "7"})
        self.assertEqual(self.sleeps, 2)

    def test_an_upload_finishing_between_artifacts_and_jobs_checks_is_used(self) -> None:
        self.artifacts = [self.built()[0]]
        self.runs = [{"id": 7, "status": "completed", "html_url": "run 7"}]
        self.jobs = [
            {"name": f"release build / build ({r['target']})", "status": "completed", "conclusion": "success"}
            for r in release_ahead.RELEASED
        ]
        artifact_calls = 0

        def racing_api(path: str) -> dict[str, Any]:
            nonlocal artifact_calls
            self.asked.append(path)
            if "/workflows/" in path:
                return {"workflow_runs": self.runs}
            if "/jobs" in path:
                return {"jobs": self.jobs}
            artifact_calls += 1
            return {"artifacts": self.artifacts if artifact_calls == 1 else self.built()}

        with mock.patch.object(release_ahead, "api", racing_api):
            self.assertEqual(release_ahead.find(), {"run": "7"})
        self.assertEqual(self.sleeps, 0)

    def test_one_target_upload_racing_while_other_targets_still_run_keeps_waiting(self) -> None:
        all_built = self.built()
        marker = all_built[0]
        mac = next(a for a in all_built if a["name"].endswith("-aarch64-apple-darwin"))
        self.jobs = [
            {"name": "release build / build (aarch64-apple-darwin)", "status": "completed", "conclusion": "success"},
            {"name": "release build / build (x86_64-unknown-linux-gnu)", "status": "in_progress", "conclusion": None},
        ]
        artifact_calls = 0

        def racing_api(path: str) -> dict[str, Any]:
            nonlocal artifact_calls
            if "/workflows/" in path:
                return {"workflow_runs": self.runs}
            if "/jobs" in path:
                return {"jobs": self.jobs}
            artifact_calls += 1
            if artifact_calls == 1:
                return {"artifacts": [marker]}
            if artifact_calls == 2:
                return {"artifacts": [marker, mac]}
            return {"artifacts": all_built}

        with mock.patch.object(release_ahead, "api", racing_api):
            self.assertEqual(release_ahead.find(), {"run": "7"})
        self.assertEqual(self.sleeps, 1)

    def test_the_release_builds_itself_without_a_usable_build(self) -> None:
        marker, archive = f"release-tree-{self.tree}", "inspan-1.1.0-aarch64-apple-darwin"
        soon = (datetime.now(UTC) + timedelta(minutes=30)).isoformat()
        week = (datetime.now(UTC) + timedelta(days=7)).isoformat()
        for name, change in {
            "no run": {"runs": []},
            "another tree completed": {"runs": [{**self.runs[0], "status": "completed"}]},
            "another tree still building": {
                "artifacts": [{"name": "release-tree-0000000", "expired": False, "expires_at": week}],
            },
            "expired": {
                "runs": [{**self.runs[0], "status": "completed"}],
                "artifacts": self.built(**{marker: {"expired": True}}),
            },
            "one archive expired": {"artifacts": self.built(**{archive: {"expired": True}})},
            "one archive about to expire": {"artifacts": self.built(**{archive: {"expires_at": soon}})},
            "one archive deleted after run completed": {
                "runs": [{**self.runs[0], "status": "completed"}],
                "artifacts": [a for a in self.built() if a["name"] != archive],
            },
            "one archive deleted after target completed": {
                "artifacts": [a for a in self.built() if a["name"] != archive],
                "jobs": [
                    {
                        "name": "release build / build (aarch64-apple-darwin)",
                        "status": "completed",
                        "conclusion": "success",
                    }
                ],
            },
            "one target failed": {"jobs": [{"name": "build", "conclusion": "failure"}]},
            "superseded": {"jobs": [{"name": "build", "conclusion": "cancelled"}]},
            "nothing to build": {
                "jobs": [{"name": "release", "conclusion": None}, {"name": "release build", "conclusion": "skipped"}]
            },
        }.items():
            with self.subTest(name), mock.patch.multiple(self, **change):
                self.assertEqual(release_ahead.find(), {})
                self.assertEqual(self.sleeps, 0)

    def test_waiting_ends(self) -> None:
        self.assertEqual(release_ahead.find(), {})
        self.assertEqual(self.sleeps * 15, release_ahead.WAIT_SECONDS)


class TestApi(RepoCase):
    def test_an_api_that_never_answers_is_an_outage(self) -> None:
        stuck = subprocess.TimeoutExpired("gh", release_ahead.API_SECONDS)
        with (
            mock.patch.object(release_ahead.subprocess, "run", side_effect=stuck) as run,
            mock.patch.object(release_ahead.time, "sleep"),
            self.assertRaises(RuntimeError),
        ):
            release_ahead.api("path")
        self.assertEqual(run.call_count, release_ahead.API_TRIES)
        self.assertEqual(run.call_args.kwargs["timeout"], release_ahead.API_SECONDS)

    def test_an_api_outage_falls_back_to_building(self) -> None:
        self.checkout(self.commit("1.1.0"), 2)
        with tempfile.TemporaryDirectory() as tmp:
            gh = Path(tmp) / "gh"
            gh.write_text('#!/bin/sh\necho x >> "$0.log"\nexit 1\n', encoding="utf-8")
            gh.chmod(0o755)
            code = "import release_ahead as r, runpy, sys, time; time.sleep = lambda _: None; sys.argv[1:] = ['find']; "
            code += "runpy.run_path(r.__file__, run_name='__main__')"
            proc = subprocess.run(
                [sys.executable, "-c", code],
                cwd=self.clone,
                env={
                    **os.environ,
                    "GITHUB_REPOSITORY": "acme/widgets",
                    "PATH": f"{tmp}:{os.environ['PATH']}",
                    "PYTHONPATH": str(ROOT / ".github" / "scripts"),
                },
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual((proc.returncode, proc.stdout), (0, ""), proc.stderr)
            self.assertIn("building this release here", proc.stderr)
            self.assertEqual(len(Path(f"{gh}.log").read_text(encoding="utf-8").splitlines()), release_ahead.API_TRIES)


class TestReleaseGraph(unittest.TestCase):
    def test_the_unrelated_job_is_the_one_the_build_does_not_need(self) -> None:
        text = (WORKFLOWS / "release-plz.yml").read_text(encoding="utf-8")
        self.assertIn(f"  release:\n    name: {release_ahead.UNRELATED_JOB}\n", text)
        self.assertIn("RELEASE_AHEAD_PUSH: ${{ github.sha }}", text)
        self.assertIn("name: release-tree-${{ steps.plan.outputs.tree }}", text)
        self.assertNotIn("plan-release-build:", text)
        self.assertNotIn("release-build-ready:", text)

    def test_release_build_caches_after_rustflags_and_skips_musl_apt_on_hit(self) -> None:
        text = (WORKFLOWS / "release-build.yml").read_text(encoding="utf-8")
        self.assertIn("rui314/setup-mold@", text)
        self.assertLess(text.index("RUSTFLAGS=-C link-arg=-fuse-ld=mold"), text.index("Swatinem/rust-cache@v2"))
        self.assertLess(
            text.index("Swatinem/rust-cache@v2"),
            text.index("steps.rust-cache.outputs.cache-hit != 'true'"),
        )

    def test_jobs_after_a_skipped_build_say_when_they_run(self) -> None:
        text = (WORKFLOWS / "release.yml").read_text(encoding="utf-8")
        jobs = dict(re.findall(r"^  ([\w-]+):\n((?:    .*\n|\n)+)", text.split("\njobs:\n", 1)[1], re.MULTILINE))
        self.assertEqual(
            set(jobs),
            {"version", "build", "promote", "sign-macos", "checksums", "install", "attest", "publish", "notify"},
        )
        for name in set(jobs) - {"version", "build", "promote"}:
            condition = re.search(r"^    if: (.*\n(?:      .*\n)*)", jobs[name], re.MULTILINE)
            assert condition is not None, name
            self.assertIn("!cancelled()", condition[1], name)
            self.assertIn(".result == 'success'", condition[1], name)
        search = jobs["version"].split("- name: Find the archives main already built", 1)[1]
        self.assertIn("continue-on-error: true", search)


if __name__ == "__main__":
    unittest.main()
