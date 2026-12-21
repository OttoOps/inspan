from __future__ import annotations

import importlib.util
import subprocess
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path
from types import ModuleType

REPO_ROOT = Path(__file__).resolve().parents[2]
SCRIPTS_DIR = REPO_ROOT / ".github" / "scripts"


def load_script(name: str) -> ModuleType:
    path = SCRIPTS_DIR / f"{name}.py"
    spec = importlib.util.spec_from_file_location(name, path)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


is_release_bump = load_script("is_release_bump")
changelog_notes = load_script("changelog_notes")


def git(cwd: Path, *args: str) -> str:
    proc = subprocess.run(
        ["git", *args],
        cwd=cwd,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        check=True,
    )
    return proc.stdout.strip()


class TestIsReleaseBump(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.repo = Path(self._tmp.name)
        git(self.repo, "init")
        git(self.repo, "config", "user.name", "Test")
        git(self.repo, "config", "user.email", "test@example.com")
        (self.repo / "Cargo.toml").write_text(
            '[package]\nname = "inspan"\nversion = "0.24.0"\nedition = "2024"\n',
            encoding="utf-8",
        )
        (self.repo / "Cargo.lock").write_text(
            'version = 4\n\n[[package]]\nname = "inspan"\nversion = "0.24.0"\n'
            '\n[[package]]\nname = "inspan-core"\nversion = "0.0.0"\n'
            '\n[[package]]\nname = "anyhow"\nversion = "1.0.0"\n'
            'source = "registry+https://github.com/rust-lang/crates.io-index"\n',
            encoding="utf-8",
        )
        (self.repo / "CHANGELOG.md").write_text("# Changelog\n\n## [Unreleased]\n", encoding="utf-8")
        (self.repo / "src").mkdir()
        (self.repo / "src" / "main.rs").write_text("fn main() {}\n", encoding="utf-8")
        git(self.repo, "add", ".")
        git(self.repo, "commit", "-m", "initial")
        self.base = git(self.repo, "rev-parse", "HEAD")

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def _bump(self, new_ver: str = "0.24.1", lock_ver: str | None = None, core_ver: str = "0.0.0") -> None:
        lock_v = new_ver if lock_ver is None else lock_ver
        (self.repo / "Cargo.toml").write_text(
            f'[package]\nname = "inspan"\nversion = "{new_ver}"\nedition = "2024"\n',
            encoding="utf-8",
        )
        (self.repo / "Cargo.lock").write_text(
            f'version = 4\n\n[[package]]\nname = "inspan"\nversion = "{lock_v}"\n'
            f'\n[[package]]\nname = "inspan-core"\nversion = "{core_ver}"\n'
            '\n[[package]]\nname = "anyhow"\nversion = "1.0.0"\n'
            'source = "registry+https://github.com/rust-lang/crates.io-index"\n',
            encoding="utf-8",
        )
        (self.repo / "CHANGELOG.md").write_text(
            f"# Changelog\n\n## [Unreleased]\n\n## [{new_ver}] - 2026-12-01\n\n- fix\n",
            encoding="utf-8",
        )

    def test_accepts_pure_release_bump(self) -> None:
        self._bump("0.24.1")
        git(self.repo, "add", ".")
        git(self.repo, "commit", "-m", "chore: release v0.24.1")
        ok, msg = is_release_bump.check_release_bump(self.base, "HEAD", self.repo)
        self.assertTrue(ok, msg)

    def test_rejects_extra_source_file(self) -> None:
        self._bump("0.24.1")
        (self.repo / "src" / "main.rs").write_text("fn main() { println!(\"hi\"); }\n", encoding="utf-8")
        git(self.repo, "add", ".")
        git(self.repo, "commit", "-m", "chore: release with code")
        ok, msg = is_release_bump.check_release_bump(self.base, "HEAD", self.repo)
        self.assertFalse(ok, msg)

    def test_rejects_dependency_change_in_cargo_toml(self) -> None:
        self._bump("0.24.1")
        (self.repo / "Cargo.toml").write_text(
            '[package]\nname = "inspan"\nversion = "0.24.1"\nedition = "2024"\n'
            '\n[dependencies]\nanyhow = "1"\n',
            encoding="utf-8",
        )
        git(self.repo, "add", ".")
        git(self.repo, "commit", "-m", "chore: release with dep")
        ok, msg = is_release_bump.check_release_bump(self.base, "HEAD", self.repo)
        self.assertFalse(ok, msg)

    def test_rejects_dependency_change_in_cargo_lock(self) -> None:
        self._bump("0.24.1")
        (self.repo / "Cargo.lock").write_text(
            'version = 4\n\n[[package]]\nname = "inspan"\nversion = "0.24.1"\n'
            '\n[[package]]\nname = "inspan-core"\nversion = "0.0.0"\n'
            '\n[[package]]\nname = "anyhow"\nversion = "1.0.99"\n'
            'source = "registry+https://github.com/rust-lang/crates.io-index"\n',
            encoding="utf-8",
        )
        git(self.repo, "add", ".")
        git(self.repo, "commit", "-m", "chore: lock dep bump")
        ok, msg = is_release_bump.check_release_bump(self.base, "HEAD", self.repo)
        self.assertFalse(ok, msg)

    def test_rejects_a_version_change_in_the_nested_crate(self) -> None:
        self._bump("0.24.1", core_ver="0.0.1")
        git(self.repo, "add", ".")
        git(self.repo, "commit", "-m", "chore: release with core")
        ok, msg = is_release_bump.check_release_bump(self.base, "HEAD", self.repo)
        self.assertFalse(ok, msg)

    def test_rejects_mismatched_lockfile_version(self) -> None:
        self._bump("0.24.1", lock_ver="0.24.2")
        git(self.repo, "add", ".")
        git(self.repo, "commit", "-m", "chore: lock mismatch")
        ok, msg = is_release_bump.check_release_bump(self.base, "HEAD", self.repo)
        self.assertFalse(ok, msg)

    def test_rejects_missing_lockfile_update(self) -> None:
        (self.repo / "Cargo.toml").write_text(
            '[package]\nname = "inspan"\nversion = "0.24.1"\nedition = "2024"\n',
            encoding="utf-8",
        )
        git(self.repo, "add", ".")
        git(self.repo, "commit", "-m", "chore: forgot Cargo.lock")
        ok, msg = is_release_bump.check_release_bump(self.base, "HEAD", self.repo)
        self.assertFalse(ok, msg)

    def test_rejects_invalid_semver(self) -> None:
        self._bump("not-a-version")
        git(self.repo, "add", ".")
        git(self.repo, "commit", "-m", "chore: bad version")
        ok, msg = is_release_bump.check_release_bump(self.base, "HEAD", self.repo)
        self.assertFalse(ok, msg)

    def test_rejects_empty_diff(self) -> None:
        ok, msg = is_release_bump.check_release_bump(self.base, "HEAD", self.repo)
        self.assertFalse(ok, msg)


class TestReleasePlzConfig(unittest.TestCase):
    def test_only_the_root_package_is_released_and_it_owns_every_nested_source(self) -> None:
        root = tomllib.loads((REPO_ROOT / "Cargo.toml").read_text(encoding="utf-8"))
        config = tomllib.loads((REPO_ROOT / "release-plz.toml").read_text(encoding="utf-8"))
        packages = {package["name"]: package for package in config["package"]}
        members = root["workspace"]["members"]
        self.assertEqual(members, ["crates/inspan-core"])
        for member in members:
            manifest = tomllib.loads((REPO_ROOT / member / "Cargo.toml").read_text(encoding="utf-8"))["package"]
            name = manifest["name"]
            with self.subTest(package=name):
                self.assertEqual((manifest["version"], manifest["publish"]), ("0.0.0", False))
                self.assertEqual(packages[name], {"name": name, "release": False, "git_only": False})
                link = REPO_ROOT / ".github" / "release-plz" / name
                self.assertTrue(link.is_symlink())
                self.assertEqual(link.resolve(), (REPO_ROOT / member / "src").resolve())


class TestChangelogNotes(unittest.TestCase):
    SAMPLE = """# Changelog

## [Unreleased]

## [0.24.0](https://github.com/OttoOps/inspan/compare/v0.23.0...v0.24.0) - 2026-12-01

### Added

- one thing

### Fixed

- another thing

## [0.23.0] - 2026-11-30

### Fixed

- older fix
"""

    def test_extracts_version_with_compare_link(self) -> None:
        notes = changelog_notes.extract_notes(self.SAMPLE, "v0.24.0")
        self.assertIn("### Added\n\n- one thing", notes)
        self.assertIn("### Fixed\n\n- another thing", notes)
        self.assertNotIn("older fix", notes)
        self.assertTrue(
            notes.endswith(
                "**Full Changelog**: https://github.com/OttoOps/inspan/compare/v0.23.0...v0.24.0\n"
            )
        )

    def test_extracts_version_without_compare_link(self) -> None:
        notes = changelog_notes.extract_notes(self.SAMPLE, "0.23.0")
        self.assertEqual(notes, "### Fixed\n\n- older fix\n")

    def test_raises_on_missing_version(self) -> None:
        with self.assertRaises(ValueError):
            changelog_notes.extract_notes(self.SAMPLE, "9.9.9")

    def test_raises_on_empty_section(self) -> None:
        with self.assertRaises(ValueError):
            changelog_notes.extract_notes("## [Unreleased]\n\n## [0.1.0]\n\n## [0.0.1]\n- x\n", "0.1.0")

    def test_extracts_from_real_changelog(self) -> None:
        real = (REPO_ROOT / "CHANGELOG.md").read_text(encoding="utf-8")
        notes = changelog_notes.extract_notes(real, "0.24.0")
        self.assertIn("### Added", notes)
        self.assertIn("**Full Changelog**: https://github.com/OttoOps/t3-codemode/compare/v0.23.0...v0.24.0", notes)


if __name__ == "__main__":
    unittest.main()
