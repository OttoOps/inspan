from __future__ import annotations

import argparse
import json
import re
import sys
from dataclasses import dataclass
from pathlib import Path

MARKER = "<!-- mutants-diff:pr-comment "
LISTED = 100
BUDGET = 60_000
HUNK = re.compile(r"^@@ -\d+(?:,(\d+))? \+(\d+)(?:,(\d+))? @@")
MUTANT = re.compile(r"^(?P<file>[^:]+):(?P<line>\d+):(?P<col>\d+): (?P<what>.+)$")


@dataclass(frozen=True)
class Mutant:
    file: str
    line: int
    what: str


def added_lines(diff: str) -> dict[str, set[int]]:
    added: dict[str, set[int]] = {}
    path: str | None = None
    old_left = new_left = 0
    line = 0
    for text in diff.split("\n"):
        if old_left > 0 or new_left > 0:
            if text.startswith("+"):
                if path is not None:
                    added.setdefault(path, set()).add(line)
                line += 1
                new_left -= 1
            elif text.startswith("-"):
                old_left -= 1
            elif text.startswith(" ") or text == "":
                line += 1
                old_left -= 1
                new_left -= 1
            continue
        if text.startswith("diff --git "):
            path = None
        elif text.startswith("+++ "):
            target = text[4:]
            path = target[2:] if target.startswith("b/") else None
        elif m := HUNK.match(text):
            old_left = int(m[1]) if m[1] is not None else 1
            line = int(m[2])
            new_left = int(m[3]) if m[3] is not None else 1
    return added


def parse_mutants(text: str) -> list[Mutant]:
    mutants = []
    for raw in text.split("\n"):
        if m := MUTANT.match(raw.strip()):
            mutants.append(Mutant(m["file"], int(m["line"]), m["what"]))
    return mutants


def split_added(mutants: list[Mutant], added: dict[str, set[int]]) -> tuple[list[Mutant], list[Mutant]]:
    inside = [m for m in mutants if m.line in added.get(m.file, set())]
    outside = [m for m in mutants if m.line not in added.get(m.file, set())]
    return inside, outside


def marker_state(body: str) -> dict:
    for raw in body.split("\n"):
        if raw.startswith(MARKER) and raw.endswith(" -->"):
            try:
                state = json.loads(raw[len(MARKER) : -len(" -->")])
            except json.JSONDecodeError:
                return {}
            return state if isinstance(state, dict) else {}
    return {}


def superseded(existing: str, created: str, run_id: int, head: str, pr_head: str, behind: bool) -> bool:
    state = marker_state(existing)
    if not state:
        return False
    shown = str(state.get("head", ""))
    newer = (str(state.get("created", "")), int(state.get("run", 0) or 0)) > (created, run_id)
    if head == pr_head:
        return shown == pr_head and newer
    return shown == pr_head or behind or newer


def code(text: str) -> str:
    fence = "``" if "`" in text else "`"
    pad = " " if text.startswith("`") or text.endswith("`") else ""
    return f"{fence}{pad}{text}{pad}{fence}"


def plural(n: int, one: str, many: str) -> str:
    return f"{n} {one if n == 1 else many}"


def render(
    meta: dict,
    missed: list[Mutant],
    added: dict[str, set[int]],
    *,
    repo: str,
    run_id: int,
    run_url: str,
    created: str,
    pr_head: str,
) -> str:
    head = str(meta["head"])
    state = {"created": created, "run": run_id, "head": head}
    lines = [f"{MARKER}{json.dumps(state, separators=(',', ':'))} -->", "### Mutation grading", ""]
    run = f"[run {run_id}]({run_url})"
    if meta.get("skipped"):
        lines += [f"{run} did not grade `{head[:7]}`: {meta['skipped']}", ""]
    else:
        base = str(meta["base"])
        counts = ", ".join(f"{int(meta.get(k, 0))} {k}" for k in ("caught", "missed", "timeout", "unviable"))
        lines += [f"{run} graded the lines `{base[:7]}..{head[:7]}` changes: {counts}.", ""]
        lost = [str(s) for s in meta.get("lost", [])]
        if lost:
            lines += [
                f"**{len(lost)} of {int(meta['shards'])} shards did not finish** (shards {', '.join(lost)}), "
                "so these counts are partial and the mutants those shards did not grade are not listed.",
                "",
            ]
        inside, outside = split_added(missed, added)
        if inside:
            lines += [f"**{plural(len(inside), 'mutant', 'mutants')} survived in lines this PR adds:**", ""]
            used = sum(len(line) + 1 for line in lines)
            shown = 0
            for m in inside[:LISTED]:
                entry = f"- [`{m.file}:{m.line}`](https://github.com/{repo}/blob/{head}/{m.file}#L{m.line}): {code(m.what)}"
                if used + len(entry) + 1 > BUDGET:
                    break
                lines.append(entry)
                used += len(entry) + 1
                shown += 1
            if shown < len(inside):
                lines.append(f"- and {len(inside) - shown} more, listed in the run summary.")
            lines.append("")
        elif not lost:
            lines += ["No mutant survived in the lines this PR adds.", ""]
        if outside:
            lines += [
                f"{plural(len(outside), 'other survivor sits', 'other survivors sit')} on lines this PR did not add, "
                "such as the first line of a function whose body it changed. The run summary lists them.",
                "",
            ]
    if pr_head and pr_head != head:
        lines += [
            f"This PR's head is now `{pr_head[:7]}`, so these results are for an earlier commit. "
            "The label grades each push, and this comment changes when the newer run finishes.",
            "",
        ]
    lines.append(
        "Advisory: a survivor does not block the merge. "
        "See \"Grading a pull request\" in `docs/src/contributing.md` for how to read this."
    )
    return "\n".join(lines) + "\n"


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser()
    sub = parser.add_subparsers(dest="cmd", required=True)
    h = sub.add_parser("shown-head")
    h.add_argument("existing", type=Path)
    c = sub.add_parser("comment")
    c.add_argument("--meta", type=Path, required=True)
    c.add_argument("--missed", type=Path, required=True)
    c.add_argument("--diff", type=Path, required=True)
    c.add_argument("--existing", type=Path, required=True)
    c.add_argument("--repo", required=True)
    c.add_argument("--run-id", type=int, required=True)
    c.add_argument("--run-url", required=True)
    c.add_argument("--created", required=True)
    c.add_argument("--pr-head", default="")
    c.add_argument("--behind", action="store_true")
    c.add_argument("--out", type=Path, required=True)
    args = parser.parse_args(argv)

    if args.cmd == "shown-head":
        print(marker_state(args.existing.read_text() if args.existing.is_file() else "").get("head", ""))
        return 0
    meta = json.loads(args.meta.read_text())
    existing = args.existing.read_text() if args.existing.is_file() else ""
    if superseded(existing, args.created, args.run_id, str(meta["head"]), args.pr_head, args.behind):
        print("superseded")
        return 0
    missed = parse_mutants(args.missed.read_text()) if args.missed.is_file() else []
    added = added_lines(args.diff.read_bytes().decode("utf-8", "replace")) if args.diff.is_file() else {}
    args.out.write_text(
        render(
            meta,
            missed,
            added,
            repo=args.repo,
            run_id=args.run_id,
            run_url=args.run_url,
            created=args.created,
            pr_head=args.pr_head,
        )
    )
    print("post")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
