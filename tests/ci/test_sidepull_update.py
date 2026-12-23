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
from dataclasses import asdict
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
EVIDENCE = "docs/adr/0111-check-a-sidepull-candidate-against-the-linked-server.md"
SUMS = "a" * 64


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

    def test_a_review_never_covers_a_release_that_changed_the_worker(self) -> None:
        for path, covered in (
            ("docs/guide.md", True),
            ("rust/src/lib.rs", False),
            ("unridden/api/native/worker.cpp", False),
            ("native/worker.cpp", False),
            ("native/snapshots/snapshot-worker.cpp", False),
        ):
            with self.subTest(path):
                repo = self.root / path.replace("/", "-")
                repo.mkdir()
                repository(
                    repo,
                    {
                        "1.0.0": ("sidepull", set(), "prompt"),
                        "1.0.1": ("sidepull", {path}, "prompt"),
                    },
                )
                before, after = (
                    releases.commit_for(repo, version) for version in ("1.0.0", "1.0.1")
                )
                reviews = self.root / "reviews.json"
                entry = {
                    "previous": before,
                    "previous_sums": SUMS,
                    "commit": after,
                    "sums": SUMS,
                    "reason": "Docs only",
                }
                reviews.write_text(json.dumps([entry]))
                last = releases.Release("1.0.0", before, SUMS, "sidepull", None, [])
                with patch.object(releases, "REVIEWS", reviews):
                    skip = releases.unchanged(repo, last, after, SUMS)
                self.assertEqual(skip is not None, covered)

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


def listed(version: str, binary: str = "sidepull-worker") -> dict[str, Any]:
    release = published(version)
    release["assets"] += [
        {
            "name": f"{binary}-{version}-{platform}-{flavor}.tar.gz",
            "digest": "sha256:" + "b" * 64,
        }
        for platform, flavor in artifacts.FLAVORS
    ]
    return release


class SidepullAcceptance(unittest.TestCase):
    def setUp(self) -> None:
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.repo = self.root / "repo"
        self.repo.mkdir()
        repository(
            self.repo,
            {
                "0.6.1": ("unridden", set(), "prompt"),
                "0.9.0": ("sidepull", set(), "prompt"),
                "0.11.1": ("sidepull", set(), "changed prompt"),
                "0.11.2": ("sidepull", set(), "changed prompt"),
                "0.12.0": ("sidepull", set(), "another prompt"),
            },
        )
        self.pins = {
            "version": "0.6.1",
            "commit": releases.commit_for(self.repo, "0.6.1"),
            "checksums_sha256": SUMS,
        }
        self.exact = {
            "version": "0.11.1",
            "commit": releases.commit_for(self.repo, "0.11.1"),
            "sums": SUMS,
            "compiler": hashlib.sha256(b"changed prompt").hexdigest(),
            "evidence": EVIDENCE,
        }
        self.file = self.root / "sidepull_accepted.json"
        accepted = patch.object(releases, "ACCEPTED", self.file)
        accepted.start()
        self.addCleanup(accepted.stop)
        self.write(self.exact)

    def write(self, record: object) -> None:
        self.file.write_text(json.dumps(record))

    def scan(self, *feed: dict[str, Any]) -> list[releases.Release]:
        return releases.scan(
            self.repo, list(feed) or [listed("0.9.0"), listed("0.11.1")], self.pins
        )

    def held(self, *feed: dict[str, Any]) -> str:
        newest = releases.newest(self.scan(*feed))
        assert newest is not None
        self.assertIsNone(newest.accepted)
        self.assertTrue(newest.blockers)
        self.assertTrue(newest.blockers[-1].startswith(GLIMMER), newest.blockers)
        return newest.blockers[-1]

    def test_only_the_recorded_release_passes_with_a_changed_compiler(self) -> None:
        unchanged, accepted = self.scan()
        self.assertEqual((unchanged.blockers, unchanged.accepted), ([], None))
        self.assertEqual((accepted.blockers, accepted.accepted), ([], EVIDENCE))
        page = releases.describe([unchanged, accepted])
        self.assertIn(
            f"Accepted with its changed prompt compiler, see `{EVIDENCE}`", page
        )
        self.assertNotIn("Blocked", page)
        data = self.root / "releases.json"
        releases.record([unchanged, accepted], data)
        self.assertEqual(updates.select(data), accepted)

        self.assertEqual(self.held(listed("0.11.1"), listed("0.11.2")), GLIMMER)
        self.assertEqual(self.held(listed("0.11.1"), listed("0.12.0")), GLIMMER)
        self.write(None)
        self.assertEqual(self.held(), GLIMMER)

    def test_a_profile_that_differs_in_one_field_is_held(self) -> None:
        for field, value in {
            "commit": releases.commit_for(self.repo, "0.11.2"),
            "sums": "c" * 64,
            "compiler": hashlib.sha256(b"prompt").hexdigest(),
        }.items():
            with self.subTest(field):
                self.write({**self.exact, field: value})
                self.assertTrue(self.held().endswith(f"with a different {field}"))
        for version in ("0.11.2", "0.6.1", "0.9.0"):
            with self.subTest(version):
                self.write({**self.exact, "version": version})
                self.assertEqual(self.held(), GLIMMER)

    def test_a_release_that_changes_after_acceptance_is_held(self) -> None:
        reuploaded = listed("0.11.1")
        reuploaded["assets"][0]["digest"] = "sha256:" + "d" * 64
        self.assertIn("different sums", self.held(reuploaded))
        undigested = listed("0.11.1")
        undigested["assets"][0]["digest"] = None
        self.assertIn("different sums", self.held(undigested))
        subprocess.run(
            ["git", "tag", "-f", "v0.11.1", "v0.11.2"],
            cwd=self.repo,
            check=True,
            capture_output=True,
        )
        with patch.object(releases, "package_at", return_value="sidepull"):
            self.assertIn("different commit", self.held())

    def test_acceptance_covers_only_the_prompt_compiler(self) -> None:
        incomplete = listed("0.11.1")
        incomplete["assets"].pop()
        (release,) = self.scan(incomplete)
        self.assertTrue(releases.incomplete(release))
        self.assertEqual(len(release.blockers), 1)
        with patch.object(releases, "COMPILER", "rust/src/renamed.rs"):
            self.write({**self.exact, "compiler": hashlib.sha256(b"").hexdigest()})
            self.assertEqual(self.held(), GLIMMER)

    def test_a_malformed_record_accepts_nothing(self) -> None:
        exact = self.exact
        text = json.dumps(exact)
        repeated = text[:-1] + f', "commit": "{exact["commit"]}"}}'
        cases: dict[str, str | bytes] = {
            "empty file": "",
            "not JSON": text[:-1],
            "not UTF-8": b"\xff",
            "a byte order mark": b"\xef\xbb\xbf" + text.encode(),
            "a list of records": json.dumps([exact]),
            "a wildcard": '"*"',
            "true": "true",
            "an empty object": "{}",
            "a repeated field": repeated,
            "an extra field": json.dumps({**exact, "any": "true"}),
            "several commits": json.dumps({**exact, "commit": [exact["commit"]]}),
            "a null field": json.dumps({**exact, "sums": None}),
            "a short commit": json.dumps({**exact, "commit": exact["commit"][:10]}),
            "an uppercase digest": json.dumps({**exact, "sums": SUMS.upper()}),
            "a trailing newline": json.dumps({**exact, "sums": SUMS + "\n"}),
            "an empty digest": json.dumps({**exact, "compiler": ""}),
            "a version pattern": json.dumps({**exact, "version": "0.11.*"}),
            "a tag": json.dumps({**exact, "version": "v0.11.1"}),
            "no evidence": json.dumps({**exact, "evidence": ""}),
            "missing evidence": json.dumps({**exact, "evidence": "docs/none.md"}),
            "outside evidence": json.dumps({**exact, "evidence": str(self.file)}),
            "a parent path": json.dumps({**exact, "evidence": "../../etc/hosts"}),
            "a detour": json.dumps({**exact, "evidence": "docs/src/../../" + EVIDENCE}),
            "an absolute path": json.dumps({**exact, "evidence": str(ROOT / EVIDENCE)}),
            "itself": json.dumps(
                {**exact, "evidence": ".github/scripts/sidepull_accepted.json"}
            ),
        }
        for field in exact:
            rest = {key: value for key, value in exact.items() if key != field}
            cases["without " + field] = json.dumps(rest)
        for name, content in cases.items():
            with self.subTest(name):
                raw = content if isinstance(content, bytes) else content.encode()
                self.file.write_bytes(raw)
                self.assertIn("sidepull_accepted.json accepts nothing", self.held())
                self.assertEqual(self.scan(listed("0.9.0"))[0].blockers, [])
        self.file.unlink()
        self.assertIn("accepts nothing", self.held())

    def checkout(self) -> Path:
        root = self.root / "checkout"
        pinned = json.loads((ROOT / updates.PINS).read_bytes())
        for file in updates.FILES:
            (root / file).parent.mkdir(parents=True, exist_ok=True)
            text = (ROOT / file).read_text()
            text = text.replace(pinned["commit"], self.pins["commit"])
            (root / file).write_text(text.replace(pinned["version"], "0.6.1"))
        updates.check_links(root, json.loads((root / updates.PINS).read_bytes()))
        return root

    def propose(self, root: Path, release: releases.Release) -> tuple[Path, Any]:
        proposal = self.root / "proposal"
        current = json.loads((root / updates.PINS).read_bytes())
        pins = {
            **current,
            "version": release.version,
            "commit": release.commit,
            "checksums_sha256": release.sums,
            "worker_name": "sidepull-worker",
        }
        source = f"git+{updates.URL}?tag=v{release.version}#{release.commit}"
        lock = (
            f'[[package]]\nname = "sidepull"\nversion = "{release.version}"\n'
            f'source = "{source}"\n'
        )
        contents = {
            updates.PINS: json.dumps(pins),
            updates.CARGO: updates.manifest_for(root, pins, "sidepull"),
            **dict.fromkeys(updates.LOCKS, lock),
        }
        for path, text in contents.items():
            (proposal / path).parent.mkdir(parents=True, exist_ok=True)
            (proposal / path).write_text(text)
        names = {
            f"sidepull-worker-{release.version}-{w['platform']}-{w['flavor']}.tar.gz": w[
                "sha256"
            ]
            for w in pins["workers"]
        }
        return proposal, names

    def test_publishing_decides_acceptance_again_from_the_checkout(self) -> None:
        root = self.checkout()
        release = self.scan()[-1]
        proposal, names = self.propose(root, release)
        (proposal / ".github/scripts").mkdir(parents=True)
        (proposal / ".github/scripts/sidepull_accepted.json").write_text(
            json.dumps(self.exact)
        )
        with patch.object(updates, "checksums_for", return_value=names):
            for record, reason in (
                (None, "Review changed prompt compiler"),
                ({**self.exact, "sums": "c" * 64}, "different sums"),
                ([self.exact], "accepts nothing"),
            ):
                self.write(record)
                with self.assertRaisesRegex(ValueError, reason):
                    updates.restore(root, proposal, release, self.repo)
            self.write(self.exact)
            moved = releases.Release(
                **{**asdict(release), "commit": self.pins["commit"]}
            )
            with self.assertRaisesRegex(ValueError, "tag moved"):
                updates.restore(root, proposal, moved, self.repo)
            renamed = releases.Release(**{**asdict(release), "package": "unridden"})
            with self.assertRaisesRegex(ValueError, "crate was renamed"):
                updates.restore(root, proposal, renamed, self.repo)
            for blocked in (
                releases.Release(**{**asdict(release), "blockers": ["incompatible"]}),
                releases.Release(**{**asdict(release), "skip": "packaging"}),
            ):
                with self.assertRaisesRegex(ValueError, "blocked"):
                    updates.restore(root, proposal, blocked, self.repo)
            self.assertFalse((root / ".github").exists())
            updates.restore(root, proposal, release, self.repo)
        updates.check_links(root, json.loads((proposal / updates.PINS).read_bytes()))
        self.assertFalse((root / ".github").exists(), "the record is never copied")

    def test_publishing_rechecks_the_alias_locks_manifest_and_workers(self) -> None:
        root = self.checkout()
        release = self.scan()[-1]
        proposal, names = self.propose(root, release)
        manifest = (proposal / updates.CARGO).read_text()
        fuzz = proposal / updates.LOCKS[1]
        lock = fuzz.read_text()
        with patch.object(updates, "checksums_for", return_value=names):
            (proposal / updates.CARGO).write_text(manifest + "\n[workspace]\n")
            with self.assertRaisesRegex(ValueError, "unexpected changes"):
                updates.restore(root, proposal, release, self.repo)
            (proposal / updates.CARGO).write_text(manifest)
            shutil.copyfile(root / updates.LOCKS[1], fuzz)
            with self.assertRaisesRegex(ValueError, "fuzz"):
                updates.restore(root, proposal, release, self.repo)
            fuzz.write_text(lock)
        for name in names:
            changed = {**names, name: "0" * 64}
            missing = {key: value for key, value in names.items() if key != name}
            for table in (changed, missing):
                with (
                    self.subTest(name),
                    patch.object(updates, "checksums_for", return_value=table),
                    self.assertRaisesRegex(ValueError, "the proposal changed " + name),
                ):
                    updates.restore(root, proposal, release, self.repo)
        both = {
            name.replace("sidepull", "unridden"): sha for name, sha in names.items()
        }
        pins = json.loads((proposal / updates.PINS).read_bytes())
        (proposal / updates.PINS).write_text(
            json.dumps({**pins, "worker_name": "unridden-worker"})
        )
        with (
            patch.object(updates, "checksums_for", return_value={**names, **both}),
            self.assertRaisesRegex(ValueError, "unexpected worker name"),
        ):
            updates.restore(root, proposal, release, self.repo)
        (proposal / updates.PINS).write_text(json.dumps(pins))
        with patch.object(updates, "checksums_for", return_value=names) as table:
            updates.restore(root, proposal, release, self.repo)
            self.assertEqual(table.call_args.args[1:], ("0.11.1", SUMS))
            with self.assertRaisesRegex(ValueError, "must advance"):
                updates.restore(root, proposal, release, self.repo)

    def test_the_checked_in_record_is_valid_and_stays_out_of_the_proposal(self) -> None:
        record = ROOT / ".github/scripts/sidepull_accepted.json"
        with patch.object(releases, "ACCEPTED", record):
            releases.accepted()
        files = " ".join(map(str, updates.FILES))
        self.assertNotIn("sidepull_accepted", files)
        workflow = (ROOT / ".github/workflows/sidepull.yml").read_text()
        self.assertEqual(re.findall(r"git add (.+)", workflow), ["-- " + files])
        _, propose = workflow.split("\n  propose:\n")
        for text in ("ref:", "sidepull_accepted", "inputs."):
            self.assertNotIn(text, propose)
        self.assertIn('restore --repo "$RUNNER_TEMP/source"', propose)
        owners = (ROOT / ".github/CODEOWNERS").read_text().splitlines()
        self.assertTrue(owners[-1].startswith("/.github/ @"), "the last match wins")
