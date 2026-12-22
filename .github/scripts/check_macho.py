"""Check what a Linux runner compiled for macOS: the binary and its C libraries.

`binary` checks that a Mach-O file runs on the oldest macOS inspan supports and
loads nothing beyond the libraries every Mac has.

`objects` checks for the protections Apple's compiler turns on by default and
Zig's leaves out: assertions, stack canaries and stack probes in QuickJS, and
stack canaries in SQLite, which turns its own assertions off. QuickJS sizes some
frames at run time, and with probes on it grows those one 4 KiB page at a time,
in a loop that compares the stack pointer to its goal.
"""

from __future__ import annotations

import struct
import sys
from dataclasses import dataclass, field
from itertools import pairwise
from pathlib import Path

MAGIC_64 = 0xFEEDFACF
CPU_ARM64 = 0x0100000C
LC_SYMTAB = 0x2
LC_SEGMENT_64 = 0x19
LC_BUILD_VERSION = 0x32
LC_REQ_DYLD = 0x80000000
DYLIB_COMMANDS = {0xC, 0x18, 0x1F, 0x20, 0x23}
N_STAB = 0xE0
N_TYPE = 0x0E

OLDEST_MACOS = (11, 0)
EVERY_MAC_HAS = {"/usr/lib/libSystem.B.dylib", "/usr/lib/libiconv.2.dylib"}
GROW_ONE_PAGE = 0xD14007FF
COMPARE_SP = 0xEB2063FF
ANY_REGISTER = 0x001F0000
ASSERTS = "___assert_rtn"
CANARY = "___stack_chk_fail"
C_LIBRARIES = {"quickjs.o": {ASSERTS, CANARY}, "sqlite3.o": {CANARY}}
PROBED = {"quickjs.o"}


@dataclass
class MachO:
    dylibs: set[str] = field(default_factory=set)
    oldest: tuple[int, int] | None = None
    undefined: set[str] = field(default_factory=set)
    text: bytes = b""


def cstring(data: bytes, at: int) -> str:
    return data[at : data.index(b"\0", at)].decode()


def parse(data: bytes) -> MachO:
    magic, cpu, _, _, commands = struct.unpack_from("<5I", data)
    if (magic, cpu) != (MAGIC_64, CPU_ARM64):
        raise ValueError("not an arm64 Mach-O file")
    out = MachO()
    at = 32
    for _ in range(commands):
        command, size = struct.unpack_from("<2I", data, at)
        if command & ~LC_REQ_DYLD in DYLIB_COMMANDS:
            out.dylibs.add(cstring(data, at + struct.unpack_from("<I", data, at + 8)[0]))
        elif command == LC_BUILD_VERSION:
            oldest = struct.unpack_from("<I", data, at + 12)[0]
            out.oldest = (oldest >> 16, oldest >> 8 & 0xFF)
        elif command == LC_SYMTAB:
            symbols, count, strings, _ = struct.unpack_from("<4I", data, at + 8)
            for entry in range(symbols, symbols + 16 * count, 16):
                name, kind = struct.unpack_from("<IB", data, entry)
                if not kind & (N_STAB | N_TYPE):
                    out.undefined.add(cstring(data, strings + name))
        elif command == LC_SEGMENT_64:
            for section in range(at + 72, at + size, 80):
                if data[section : section + 16].rstrip(b"\0") == b"__text":
                    length, start = struct.unpack_from("<QI", data, section + 40)
                    out.text += data[start : start + length]
        at += size
    return out


def binary_problems(macho: MachO) -> list[str]:
    problems = []
    if macho.oldest != OLDEST_MACOS:
        problems.append(f"needs macOS {macho.oldest}, not {OLDEST_MACOS}")
    if extra := sorted(macho.dylibs - EVERY_MAC_HAS):
        problems.append(f"loads {', '.join(extra)}")
    return problems


def probes_the_stack(text: bytes) -> bool:
    words = struct.unpack(f"<{len(text) // 4}I", text[: len(text) // 4 * 4])
    return any(
        word == GROW_ONE_PAGE and following & ~ANY_REGISTER == COMPARE_SP for word, following in pairwise(words)
    )


def object_problems(name: str, macho: MachO) -> list[str]:
    problems = [f"never calls {symbol}" for symbol in sorted(C_LIBRARIES[name] - macho.undefined)]
    if name in PROBED and not probes_the_stack(macho.text):
        problems.append("never probes the stack")
    return problems


def check_objects(root: Path) -> list[str]:
    problems = []
    for name in C_LIBRARIES:
        found = sorted(root.rglob(f"*-{name}"))
        if not found:
            problems.append(f"no {name} under {root}")
        for path in found:
            problems += [f"{path} {problem}" for problem in object_problems(name, parse(path.read_bytes()))]
    return problems


def main(argv: list[str]) -> int:
    match argv:
        case ["binary", path]:
            problems = [f"{path} {problem}" for problem in binary_problems(parse(Path(path).read_bytes()))]
        case ["objects", root]:
            problems = check_objects(Path(root))
        case _:
            print("usage: check_macho.py binary <file> | objects <target-dir>", file=sys.stderr)
            return 2
    for problem in problems:
        print(f"::error::{problem}")
    return int(bool(problems))


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
