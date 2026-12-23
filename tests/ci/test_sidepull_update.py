from __future__ import annotations

import hashlib
import io
import json
import os
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path
from typing import Any
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / ".github/scripts"))
import sidepull_artifacts as artifacts
import sidepull_releases as releases
import sidepull_update as updates

sys.path.pop(0)


def published(version: str, **extra: object) -> dict[str, Any]:
    return {
        "tag_name": "v" + version,
        "draft": False,
        "prerelease": False,
        "assets": [{"name": "SHA256SUMS", "digest": "sha256:" + "a" * 64}],
        **extra,
    }


def worker(path: Path, **fields: object) -> str:
    data = {
        "build/unridden-worker": b"worker",
        "runtime/libworker": b"library",
    }
    metadata = {
        "schema_version": 2,
        "platform": "linux-x64",
        "backend": "cpu",
        "prepared_capability": "rubric-prefix-v1",
        "execution_mode": "full",
        "generated_tokens": 0,
        "callbacks_enabled": False,
        "executable": "build/unridden-worker",
        "executable_sha256": hashlib.sha256(b"worker").hexdigest(),
        "runtime_dir": "runtime",
        "runtime_sha256": {"libworker": hashlib.sha256(b"library").hexdigest()},
        **fields,
    }
    data["build.json"] = json.dumps(metadata).encode()
    with tarfile.open(path, "w:gz") as tar:
        for name, raw in data.items():
            entry = tarfile.TarInfo(name)
            entry.size = len(raw)
            entry.mode = 0o755
            tar.addfile(entry, io.BytesIO(raw))
    return hashlib.sha256(data["build.json"]).hexdigest()


class SidepullReleases(unittest.TestCase):
    def test_newest_is_numeric_and_never_falls_back_around_a_blocker(self) -> None:
        feed = [
            published("0.10.0"),
            published("0.9.0"),
            published("1.0.0", draft=True),
            published("0.8.0"),
            published("0.11.0", prerelease=True),
            published("2.0.0-rc.1"),
        ]
        self.assertEqual(
            [x for x, _ in releases.published(feed, "0.8.0")], ["0.9.0", "0.10.0"]
        )
        eligible = releases.Release("0.9.0", "a" * 40, "b" * 64, "sidepull", None, [])
        blocked = releases.Release(
            "0.10.0", "c" * 40, "d" * 64, "sidepull", None, ["Python removed"]
        )
        packaging = releases.Release(
            "0.10.1", "e" * 40, "f" * 64, "sidepull", "packaging", []
        )
        self.assertEqual(releases.newest([eligible, blocked, packaging]), blocked)
        self.assertIsNone(releases.newest([packaging]))
        self.assertIn("Python removed", releases.describe([eligible, blocked]))
        with self.assertRaises(ValueError):
            releases.published([published("1.1.2")] * 2, "1.1.0")

    def test_reviews_only_cover_the_reviewed_commits_and_artifacts(self) -> None:
        for review in json.loads(releases.REVIEWS.read_bytes()):
            last = releases.Release(
                "0.0.1",
                review["previous"],
                review["previous_sums"],
                "sidepull",
                None,
                [],
            )
            with patch.object(releases, "git", return_value=b""):
                self.assertTrue(
                    releases.unchanged(ROOT, last, review["commit"], review["sums"])
                )
                self.assertIsNone(
                    releases.unchanged(ROOT, last, review["commit"], "0" * 64)
                )
                self.assertIsNone(
                    releases.unchanged(ROOT, last, "1" * 40, review["sums"])
                )
            with patch.object(releases, "git", return_value=b"rust/src/compiler.rs"):
                self.assertIsNone(
                    releases.unchanged(ROOT, last, review["commit"], review["sums"])
                )

    def test_moved_tag_missing_python_and_prompt_changes_block_even_a_compiling_crate(
        self,
    ) -> None:
        pins = {"version": "0.6.1", "commit": "a" * 40, "checksums_sha256": "c" * 64}

        def read(_repo: Path, *args: str) -> bytes:
            if args[0] == "ls-tree":
                return b"rust/src/compiler.rs\n"
            return args[1].encode()

        with (
            patch.object(releases, "git", side_effect=read),
            patch.object(releases, "package_at", return_value="sidepull"),
            patch.object(releases, "commit_for", side_effect=["a" * 40, "b" * 40]),
        ):
            (selected,) = releases.scan(ROOT, [published("0.10.0")], pins)
            for expected in (
                "source-0.10.0",
                "macos-arm64-metal",
                "uv.lock",
                "Glimmer calibration",
            ):
                self.assertIn(expected, " ".join(selected.blockers))
        with (
            patch.object(releases, "commit_for", return_value="d" * 40),
            self.assertRaisesRegex(ValueError, "tag moved"),
        ):
            releases.scan(ROOT, [], pins)

    def test_attestations_match_the_release_workflow_tag_and_commit(self) -> None:
        with (
            patch.dict(os.environ, {"GH_TOKEN": "fixture"}),
            patch.object(
                subprocess,
                "run",
                return_value=subprocess.CompletedProcess([], 0, b"[{}]"),
            ) as run,
        ):
            artifacts.attest(Path("worker"), "c" * 64, "0.9.0", "a" * 40)
            args = run.call_args.args[0]
            for key, value in [
                ("--repo", "OttoOps/sidepull"),
                ("--source-ref", "refs/tags/v0.9.0"),
                ("--source-digest", "a" * 40),
                ("--signer-workflow", "OttoOps/sidepull/.github/workflows/release.yml"),
            ]:
                self.assertEqual(args[args.index(key) + 1], value)
            self.assertTrue(run.call_args.kwargs["check"])
            run.return_value = subprocess.CompletedProcess([], 0, b"[]")
            with self.assertRaisesRegex(ValueError, "no verified build"):
                artifacts.attest(Path("worker"), "c" * 64, "0.9.0", "a" * 40)

    def test_artifact_integrity_and_worker_behavior_are_independent_gates(self) -> None:
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / "worker.tar.gz"
            manifest = worker(path)
            self.assertEqual(artifacts.worker(path, "linux-x64", "cpu"), manifest)
            changes: list[dict[str, object]] = [
                {"backend": "metal"},
                {"prepared_capability": "changed"},
                {"generated_tokens": 1},
                {"runtime_sha256": {"libworker": "0" * 64}},
                {"executable_sha256": "a" * 64},
            ]
            for override in changes:
                worker(path, **override)
                with self.assertRaises(ValueError):
                    artifacts.worker(path, "linux-x64", "cpu")
            checksum = Path(d) / "SHA256SUMS"
            checksum.write_text(("0" * 64 + "  file\n") * 2)
            with self.assertRaisesRegex(ValueError, "duplicate"):
                artifacts.sums(checksum)
            with self.assertRaisesRegex(ValueError, "digest changed"):
                artifacts.verify(Path(d), "1.0.2", "0" * 40, "0" * 64)

    def test_an_incomplete_release_is_blocked_before_any_download(self) -> None:
        blockers = ["Missing published SHA256SUMS digest"]
        release = releases.Release(
            "9.0.0", "a" * 40, "", "sidepull", None, list(blockers)
        )
        with (
            tempfile.TemporaryDirectory() as d,
            patch.object(artifacts, "download") as download,
        ):
            out = Path(d) / "review/files"
            self.assertEqual(
                updates.prepare(ROOT, release, Path(d) / "assets", out), blockers
            )
            self.assertTrue(out.is_dir())
            download.assert_not_called()

    def test_promotion_rechecks_the_alias_locks_manifest_and_release(self) -> None:
        current = json.loads((ROOT / updates.PINS).read_bytes())
        next_version = str(int(current["version"].split(".")[0]) + 1) + ".0.0"
        pins = {
            **current,
            "version": next_version,
            "commit": "a" * 40,
            "checksums_sha256": "b" * 64,
        }
        release = releases.Release(
            next_version, pins["commit"], pins["checksums_sha256"], "sidepull", None, []
        )
        with tempfile.TemporaryDirectory() as d:
            target = Path(d) / "checkout"
            proposal = Path(d) / "proposal"
            for file in updates.FILES:
                (target / file).parent.mkdir(parents=True, exist_ok=True)
                (proposal / file).parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(ROOT / file, target / file)
            (proposal / updates.PINS).write_text(json.dumps(pins))
            manifest = updates.manifest_for(target, pins, "sidepull")
            self.assertIn('unridden = { package = "sidepull"', manifest)
            for lock in updates.LOCKS:
                (proposal / lock).write_text(
                    f'[[package]]\nname = "sidepull"\nversion = "{next_version}"\nsource = "git+{updates.URL}?tag=v{next_version}#{pins["commit"]}"\n'
                )
            (proposal / updates.CARGO).write_text(manifest + "\n[workspace]\n")
            with self.assertRaisesRegex(ValueError, "unexpected changes"):
                updates.restore(target, proposal, release)
            (proposal / updates.CARGO).write_text(manifest)
            fuzz = proposal / updates.LOCKS[1]
            valid = fuzz.read_bytes()
            shutil.copyfile(ROOT / updates.LOCKS[1], fuzz)
            with self.assertRaisesRegex(ValueError, "fuzz"):
                updates.restore(target, proposal, release)
            fuzz.write_bytes(valid)
            release.blockers.append("incompatible")
            with self.assertRaisesRegex(ValueError, "blocked"):
                updates.restore(target, proposal, release)
            release.blockers.clear()
            updates.check_links(target, current)
            updates.restore(target, proposal, release)
            updates.check_links(target, pins)
            with self.assertRaisesRegex(ValueError, "must advance"):
                updates.restore(target, proposal, release)
