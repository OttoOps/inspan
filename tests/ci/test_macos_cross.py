from __future__ import annotations

import contextlib
import importlib.util
import io
import json
import os
import struct
import sys
import tempfile
import unittest
from pathlib import Path
from types import ModuleType
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
PROBE_LOOP = [0xD14007FF, 0xEB3363FF]
ONE_FRAME_OVER_A_PAGE = [0xD14007FF, 0xD103C3FF]


def load(name: str) -> ModuleType:
    spec = importlib.util.spec_from_file_location(name, ROOT / ".github" / "scripts" / f"{name}.py")
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


check_macho = load("check_macho")
built_tests = load("built_tests")


def macho(
    *,
    text: list[int] | None = None,
    undefined: tuple[str, ...] = (),
    defined: tuple[str, ...] = (),
    dylibs: tuple[str, ...] = (),
    oldest: tuple[int, int] = (11, 0),
) -> bytes:
    code = b"".join(struct.pack("<I", word) for word in text or [0xD65F03C0])
    names, table = b"\0", b""
    for symbol, kind in [*((name, 0x01) for name in undefined), *((name, 0x0F) for name in defined)]:
        table += struct.pack("<IBBHQ", len(names), kind, 0, 0, 0)
        names += symbol.encode() + b"\0"
    commands = [struct.pack("<6I", 0x32, 24, 1, oldest[0] << 16 | oldest[1] << 8, 0, 0)]
    for dylib in dylibs:
        path = dylib.encode() + b"\0" * (8 - len(dylib) % 8)
        commands.append(struct.pack("<6I", 0xC, 24 + len(path), 24, 0, 0, 0) + path)
    body = 32 + sum(map(len, commands)) + 72 + 80 + 24
    section = struct.pack("<16s16sQQ8I", b"__text", b"__TEXT", 0, len(code), body, 0, 0, 0, 0, 0, 0, 0)
    commands.append(struct.pack("<2I16s4Q4I", 0x19, 152, b"__TEXT", 0, 0, 0, 0, 0, 0, 1, 0) + section)
    symbols = body + len(code)
    count = len(undefined) + len(defined)
    commands.append(struct.pack("<6I", 0x2, 24, symbols, count, symbols + len(table), len(names)))
    header = struct.pack("<8I", 0xFEEDFACF, 0x0100000C, 0, 1, len(commands), sum(map(len, commands)), 0, 0)
    return header + b"".join(commands) + code + table + names


class TestCheckMacho(unittest.TestCase):
    def setUp(self) -> None:
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)

    def check(self, *argv: str) -> tuple[int, str]:
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            code = check_macho.main(list(argv))
        return code, out.getvalue()

    def objects(self, quickjs: bytes, sqlite: bytes) -> tuple[int, str]:
        for name, data in [("ab12-quickjs.o", quickjs), ("cd34-sqlite3.o", sqlite)]:
            path = self.root / "debug" / "build" / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
        return self.check("objects", str(self.root))

    def binary(self, data: bytes) -> tuple[int, str]:
        path = self.root / "inspan"
        path.write_bytes(data)
        return self.check("binary", str(path))

    def test_protected_objects_pass(self) -> None:
        quickjs = macho(text=PROBE_LOOP, undefined=("___assert_rtn", "___stack_chk_fail"))
        self.assertEqual(self.objects(quickjs, macho(undefined=("___stack_chk_fail",))), (0, ""))

    def test_each_missing_protection_fails(self) -> None:
        both = ("___assert_rtn", "___stack_chk_fail")
        sqlite = macho(undefined=("___stack_chk_fail",))
        for quickjs, reason in [
            (macho(text=PROBE_LOOP, undefined=both[1:]), "never calls ___assert_rtn"),
            (macho(text=PROBE_LOOP, undefined=both[:1]), "never calls ___stack_chk_fail"),
            (macho(text=PROBE_LOOP, undefined=both[:1], defined=both[1:]), "never calls ___stack_chk_fail"),
            (macho(text=ONE_FRAME_OVER_A_PAGE, undefined=both), "never probes the stack"),
        ]:
            with self.subTest(reason=reason):
                code, out = self.objects(quickjs, sqlite)
                self.assertEqual((code, len(out.splitlines())), (1, 1), out)
                self.assertIn(f"ab12-quickjs.o {reason}\n", out)
        self.assertEqual(self.objects(macho(text=PROBE_LOOP, undefined=both), macho())[0], 1)

    def test_a_library_that_moved_fails(self) -> None:
        code, out = self.check("objects", str(self.root))
        self.assertEqual(code, 1)
        self.assertIn("no quickjs.o under", out)
        self.assertIn("no sqlite3.o under", out)

    def test_a_binary_for_every_supported_mac(self) -> None:
        system = "/usr/lib/libSystem.B.dylib"
        self.assertEqual(self.binary(macho(dylibs=(system, "/usr/lib/libiconv.2.dylib"))), (0, ""))
        code, out = self.binary(macho(dylibs=(system, "/opt/homebrew/lib/libzstd.1.dylib")))
        self.assertEqual(code, 1)
        self.assertIn("loads /opt/homebrew/lib/libzstd.1.dylib", out)
        code, out = self.binary(macho(dylibs=(system,), oldest=(13, 0)))
        self.assertEqual(code, 1)
        self.assertIn("needs macOS (13, 0)", out)

    def test_an_elf_file_is_refused(self) -> None:
        with self.assertRaisesRegex(ValueError, "not an arm64 Mach-O"):
            self.binary(b"\x7fELF" + b"\0" * 60)


class TestBuiltTests(unittest.TestCase):
    def setUp(self) -> None:
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        (self.root / "target").mkdir()
        self.addCleanup(os.chdir, Path.cwd())
        os.chdir(self.root)

    def artifact(self, path: str | None, test: bool) -> str:
        executable = None if path is None else str(self.root / path)
        return json.dumps({"reason": "compiler-artifact", "executable": executable, "profile": {"test": test}})

    def script(self, name: str, body: str) -> str:
        path = self.root / "target" / name
        path.write_text(f"#!/bin/sh\n{body}\n", encoding="utf-8")
        path.chmod(0o755)
        return f"target/{name}"

    def list(self, *messages: str) -> tuple[int, str]:
        out = io.StringIO()
        with mock.patch("sys.stdin", messages), contextlib.redirect_stdout(out):
            return built_tests.list_files(), out.getvalue()

    def test_tests_are_recorded_and_their_helpers_packed(self) -> None:
        code, out = self.list(
            self.artifact(None, False),
            self.artifact("target/debug/inspan", False),
            self.artifact("target/debug/deps/all-1", True),
            json.dumps({"reason": "build-finished", "success": True}),
        )
        self.assertEqual(code, 0)
        self.assertEqual(out.split(), ["target/built-tests.txt", "target/debug/deps/all-1", "target/debug/inspan"])
        self.assertEqual(built_tests.LIST.read_text(encoding="utf-8"), "target/debug/deps/all-1\n")

    def test_a_build_without_tests_fails(self) -> None:
        self.assertEqual(self.list(self.artifact("target/debug/inspan", False)), (1, ""))

    def test_every_binary_runs_and_one_failure_fails_the_run(self) -> None:
        paths = [
            self.script("fails", "exit 101"),
            self.script("passes", 'test "$CARGO_MANIFEST_DIR" = "$PWD" && touch target/ran'),
        ]
        built_tests.LIST.write_text("".join(f"{path}\n" for path in paths), encoding="utf-8")
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            self.assertEqual(built_tests.run(), 1)
        self.assertTrue((self.root / "target" / "ran").exists())
        self.assertIn("::error::target/fails exited 101", out.getvalue())
        self.assertNotIn("target/passes exited", out.getvalue())


if __name__ == "__main__":
    unittest.main()
