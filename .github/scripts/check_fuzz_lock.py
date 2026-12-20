"""Allow Cargo to refresh only the local package version after a release."""

from pathlib import Path

from is_release_bump import find_local_package, git_output, parse_toml

LOCK = Path("fuzz/Cargo.lock")


def dependencies(raw: bytes) -> dict[str, object]:
    lock = parse_toml(raw, str(LOCK))
    del find_local_package(lock, "inspan", str(LOCK))["version"]
    return lock


if __name__ == "__main__":
    committed = git_output(["show", f"HEAD:{LOCK.as_posix()}"], Path.cwd())
    if dependencies(committed) != dependencies(LOCK.read_bytes()):
        raise SystemExit("Run cargo check --manifest-path fuzz/Cargo.toml --bin decode_ops and commit fuzz/Cargo.lock")
