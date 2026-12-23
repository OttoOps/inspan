from __future__ import annotations

import hashlib
import io
import json
import os
import re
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
import sidepull_python as python
import sidepull_releases as releases
import sidepull_update as updates

sys.path.pop(0)

GLIMMER = "Review changed prompt compiler and Glimmer calibration before adoption"


def published(version: str, **extra: object) -> dict[str, Any]:
    return {
        "tag_name": "v" + version,
        "draft": False,
        "prerelease": False,
        "assets": [{"name": "SHA256SUMS", "digest": "sha256:" + "a" * 64}],
        **extra,
    }


def worker(path: Path, binary: str = "sidepull-worker", /, **fields: object) -> str:
    data = {
        f"build/{binary}": b"worker",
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
        "executable": f"build/{binary}",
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

    def test_moved_tag_missing_workers_and_prompt_changes_block_even_a_compiling_crate(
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
            for expected in ("macos-arm64-metal", "Glimmer calibration"):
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
            for repo, version in (
                (artifacts.REPO, "0.9.0"),
                (python.BUILDER, "0.6.1"),
            ):
                artifacts.attest(Path("worker"), "c" * 64, version, "a" * 40, repo)
                args = run.call_args.args[0]
                for key, value in [
                    ("--repo", repo),
                    ("--source-ref", "refs/tags/v" + version),
                    ("--source-digest", "a" * 40),
                    ("--signer-workflow", repo + "/.github/workflows/release.yml"),
                ]:
                    self.assertEqual(args[args.index(key) + 1], value)
                self.assertTrue(run.call_args.kwargs["check"])
            run.return_value = subprocess.CompletedProcess([], 0, b"[]")
            with self.assertRaisesRegex(ValueError, "no verified build"):
                artifacts.attest(Path("worker"), "c" * 64, "0.9.0", "a" * 40)

    def test_worker_filenames_match_the_archive_and_manifest(self) -> None:
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / "worker.tar.gz"
            for binary, other in [
                ("unridden-worker", "sidepull-worker"),
                ("sidepull-worker", "unridden-worker"),
            ]:
                manifest = worker(path, binary)
                self.assertEqual(
                    artifacts.worker(path, "linux-x64", "cpu", binary), manifest
                )
                with self.assertRaisesRegex(ValueError, "changed executable"):
                    artifacts.worker(path, "linux-x64", "cpu", other)
                worker(path, binary, executable=f"build/{other}")
                with self.assertRaisesRegex(ValueError, "changed executable"):
                    artifacts.worker(path, "linux-x64", "cpu", binary)

    def test_an_incomplete_rename_cannot_fall_back_to_legacy_assets(self) -> None:
        assets = {
            f"unridden-worker-1.0.2-{os}-{flavor}.tar.gz": "a" * 64
            for os, flavor in artifacts.FLAVORS
        }
        self.assertEqual(artifacts.worker_name(assets, "1.0.2"), "unridden-worker")
        assets["sidepull-worker-1.0.2-linux-x64-cpu.tar.gz"] = ""
        self.assertEqual(artifacts.worker_name(assets, "1.0.2"), "sidepull-worker")
        current = json.loads((ROOT / updates.PINS).read_bytes())
        updates.validate(current)
        updates.validate({**current, "worker_name": "sidepull-worker"})
        with self.assertRaisesRegex(ValueError, "invalid Sidepull worker"):
            updates.validate({**current, "worker_name": "unknown"})

    def test_artifact_integrity_and_worker_behavior_are_independent_gates(self) -> None:
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / "worker.tar.gz"
            manifest = worker(path)
            self.assertEqual(
                artifacts.worker(path, "linux-x64", "cpu", "sidepull-worker"), manifest
            )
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
                    artifacts.worker(path, "linux-x64", "cpu", "sidepull-worker")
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


def digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def archive(path: Path, files: set[str]) -> None:
    with tarfile.open(path, "w:gz") as tar:
        for name in sorted(files):
            tar.addfile(tarfile.TarInfo("unridden-commit/" + name))


def repository(root: Path, versions: dict[str, tuple[str, set[str], str]]) -> None:
    def git(*args: str) -> None:
        identity = ["-c", "user.name=Test", "-c", "user.email=test@example.test"]
        unsigned = ["-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"]
        subprocess.run(
            ["git", *identity, *unsigned, *args],
            cwd=root,
            check=True,
            capture_output=True,
        )

    git("init")
    for version, (package, files, prompt) in versions.items():
        git("rm", "-r", "--ignore-unmatch", ".")
        manifest = f'[package]\nname = "{package}"\nversion = "{version}"\n'
        contents = {"Cargo.toml": manifest, releases.COMPILER: prompt}
        for name, text in {**contents, **dict.fromkeys(files, "")}.items():
            (root / name).parent.mkdir(parents=True, exist_ok=True)
            (root / name).write_text(text)
        git("add", ".")
        git("commit", "-m", version)
        git("tag", "v" + version)


def bundles(directory: Path, version: str) -> str:
    names = []
    for platform, flavor in artifacts.FLAVORS:
        name = f"unridden-worker-{version}-{platform}-{flavor}.tar.gz"
        cuda = flavor.startswith("cuda")
        worker(
            directory / name,
            "unridden-worker",
            platform=platform,
            backend="cuda" if cuda else flavor,
            cuda_architectures="80;86;89;90;100;120" if cuda else None,
            macos_deployment_target="14.0" if flavor == "metal" else None,
        )
        names.append(name)
    table = directory / "SHA256SUMS"
    table.write_text("".join(f"{digest(directory / n)}  {n}\n" for n in names))
    return digest(table)


class SidepullContracts(unittest.TestCase):
    def setUp(self) -> None:
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        attest = patch.object(artifacts, "attest")
        self.attest = attest.start()
        self.addCleanup(attest.stop)

    def test_each_release_needs_only_what_the_linked_server_uses(self) -> None:
        repo = self.root / "repo"
        repo.mkdir()
        repository(
            repo,
            {
                "0.6.1": ("unridden", python.SERVER, "prompt"),
                "0.9.0": ("sidepull", python.SERVER, "prompt"),
                "0.10.3": ("sidepull", set(), "changed prompt"),
            },
        )
        pins = {
            "version": "0.6.1",
            "commit": releases.commit_for(repo, "0.6.1"),
            "checksums_sha256": "a" * 64,
        }
        feed = [published(version) for version in ("0.6.1", "0.9.0", "0.10.3")]
        for release in feed:
            release["assets"] += [
                {
                    "name": f"unridden-worker-{release['tag_name'][1:]}-{platform}-{flavor}.tar.gz",
                    "digest": "sha256:" + "b" * 64,
                }
                for platform, flavor in artifacts.FLAVORS
            ]
        self.assertEqual(releases.scan(repo, feed[:1], pins), [])
        found = releases.scan(repo, feed, pins)
        self.assertEqual(
            [(r.version, r.blockers) for r in found],
            [("0.9.0", []), ("0.10.3", [GLIMMER])],
        )
        self.assertEqual(releases.newest(found[:1]), found[0])
        self.assertEqual(releases.newest(found), found[1])

    def test_a_candidate_is_verified_without_a_source_archive(self) -> None:
        for version in ("0.6.1", "0.9.0", "0.10.3"):
            with self.subTest(version):
                self.attest.reset_mock()
                directory = self.root / version
                directory.mkdir()
                checksums = bundles(directory, version)
                pins = artifacts.verify(directory, version, "c" * 40, checksums)
                updates.validate(pins)
                self.assertNotIn("source", pins)
                self.assertEqual(
                    [call.args[-1] for call in self.attest.call_args_list],
                    ["OttoOps/sidepull"] * len(artifacts.FLAVORS),
                )

    def frozen(
        self, name: str, files: set[str] = python.SERVER
    ) -> tuple[Path, dict[str, Any], dict[str, Any]]:
        pins = json.loads((ROOT / python.PINS).read_bytes())
        version = pins["version"]
        directory = self.root / name
        directory.mkdir()
        pins["checksums_sha256"] = bundles(directory, version)
        found = artifacts.verify(
            directory, version, pins["commit"], pins["checksums_sha256"]
        )
        pins["workers"] = found["workers"]
        source = directory / f"sidepull-source-{version}.tar.gz"
        archive(source, files)
        pins["source"] = {"size": source.stat().st_size, "sha256": digest(source)}
        release = published(version)
        release["assets"].append(
            {"name": source.name, "digest": "sha256:" + pins["source"]["sha256"]}
        )
        self.attest.reset_mock()
        return directory, pins, release

    def test_the_python_set_matches_a_release_that_does_not_attest_its_source(
        self,
    ) -> None:
        directory, pins, release = self.frozen("whole")
        python.check(directory, pins, release)
        self.assertEqual(
            [call.args for call in self.attest.call_args_list],
            [
                (
                    directory
                    / f"unridden-worker-0.6.1-{w['platform']}-{w['flavor']}.tar.gz",
                    w["sha256"],
                    "0.6.1",
                    pins["commit"],
                    "OttoOps/unridden",
                )
                for w in pins["workers"]
            ],
        )

    def test_a_broken_python_set_fails(self) -> None:
        def pinned(*path: str | int, value: object) -> Any:
            def change(_directory: Path, pins: Any, _release: Any) -> None:
                for key in path[:-1]:
                    pins = pins[key]
                pins[path[-1]] = value

            return change

        def undigested(_directory: Path, _pins: Any, release: Any) -> None:
            release["assets"][-1]["digest"] = None

        def replaced(directory: Path, pins: Any, _release: Any) -> None:
            archive(directory / "sidepull-source-0.6.1.tar.gz", {"other"})

        def dropped(_directory: Path, pins: Any, _release: Any) -> None:
            pins["workers"].pop()

        cases = {
            "source digest": (pinned("source", "sha256", value="0" * 64), "GitHub's"),
            "GitHub digest": (undigested, "GitHub's"),
            "source size": (pinned("source", "size", value=1), "differs from its pin"),
            "source bytes": (replaced, "differs from its pin"),
            "checksums": (pinned("checksums_sha256", value="0" * 64), "digest changed"),
            "worker digest": (
                pinned("workers", 0, "sha256", value="0" * 64),
                "linux-x64 cpu worker differs",
            ),
            "worker manifest": (
                pinned("workers", 3, "manifest_sha256", value="0" * 64),
                "macos-arm64 metal worker differs",
            ),
            "worker coverage": (dropped, "coverage"),
            "version": (pinned("version", value="0.9.0"), "pinned release"),
            "macOS": (pinned("macos", value=[13, 0]), "pinned hosts"),
            "CUDA": (pinned("cuda_archs", value=[[8, 0]]), "pinned hosts"),
            "CUDA pair": (pinned("cuda_archs", 4, value=[1, 20]), "pinned hosts"),
        }
        for name, (change, reason) in cases.items():
            with self.subTest(name):
                directory, pins, release = self.frozen(name)
                change(directory, pins, release)
                with self.assertRaisesRegex(ValueError, reason):
                    python.check(directory, pins, release)
        for missing in python.SERVER:
            with self.subTest(missing):
                files = python.SERVER - {missing}
                fixture = self.frozen(missing.replace("/", "-"), files)
                with self.assertRaisesRegex(ValueError, "requires " + missing):
                    python.check(*fixture)
        fixture = self.frozen("unattested")
        self.attest.side_effect = subprocess.CalledProcessError(1, "gh")
        with self.assertRaises(subprocess.CalledProcessError):
            python.check(*fixture)

    def test_the_workflow_runs_real_tests_and_rechecks_a_changed_python_set(
        self,
    ) -> None:
        workflow = (ROOT / ".github/workflows/sidepull.yml").read_text()
        names = re.findall(r"--ignored (.+)", workflow)
        self.assertEqual(len(names), 2)
        ignored = re.findall(
            r"#\[ignore[^\n]*\n\s*async fn (\w+)",
            (ROOT / "src/unridden.rs").read_text(),
        )
        run = {name for line in names for name in line.split()}
        self.assertLessEqual(run, set(ignored))
        self.assertIn(
            "the_python_servers_source_and_uv_download_and_match_their_digests", run
        )
        self.assertIn("the_python_servers_workers_match_their_release_checksums", run)
        keys = re.findall(r"hashFiles\((.+?)\)", workflow)
        self.assertEqual(len(keys), 2)
        for key in keys:
            self.assertIn(str(python.PINS), key)
        self.assertIn("sidepull-python-${{ steps.release.outputs.key }}-", workflow)
