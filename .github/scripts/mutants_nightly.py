from __future__ import annotations

import json
import math
import re
import subprocess
import sys
from collections import Counter
from collections.abc import Callable, Iterable
from pathlib import Path

FIXED_SECONDS = 680
SECONDS_PER_MUTANT = 205
SHARD_SECONDS = 45 * 60
PER_SHARD = (SHARD_SECONDS - FIXED_SECONDS) // SECONDS_PER_MUTANT
MAX_SHARDS = 256
WIDTH = {"full": 55, "diff": 40, "pr": 20}
DISPATCH_WIDTHS = (20, 55)
TOTAL = 55
GRADED_CONTEXT = "mutants/full"
GRADED_BATCH = 100
SWITCH_OFF = "MUTANTS_NIGHTLY=off skipped this scheduled run."
SCHEDULED_BUSY = (
    "A scheduled mutants-nightly run is in progress, so this run skipped to keep "
    "five of OttoOps' 60 job slots free."
)
RETRY = {
    "full": "Dispatch a full run once the other mutants runs finish, or the next weekly sweep grades the crate.",
    "diff": "The next nightly diff run grades these lines too, since it diffs from the same fully graded commit.",
    "workflow_dispatch": "Dispatch again once the other mutants runs finish.",
    "pr": "Push again or relabel the pull request once the other mutants runs finish.",
}
TITLE_WIDTH = re.compile(r"\b(\d+) wide\b")


class PlanError(Exception):
    pass


def dispatch_width(width: str) -> int:
    if not width.strip():
        return DISPATCH_WIDTHS[0]
    if not width.strip().isdigit() or int(width) not in DISPATCH_WIDTHS:
        raise PlanError(f"width must be one of {', '.join(map(str, DISPATCH_WIDTHS))}, got {width!r}")
    return int(width)


def title_width(title: str) -> int:
    m = TITLE_WIDTH.search(title or "")
    return int(m[1]) if m else DISPATCH_WIDTHS[0]


def held_slots(nightly: Iterable[dict], prs: int) -> tuple[bool, list[tuple[str, int]]]:
    nightly = list(nightly)
    scheduled = any(run.get("event") == "schedule" for run in nightly)
    held = [
        ("mutants-nightly dispatch", title_width(run.get("displayTitle", "")))
        for run in nightly
        if run.get("event") != "schedule"
    ]
    held += [("mutants-diff run", WIDTH["pr"])] * prs
    return scheduled, held


def describe(held: list[tuple[str, int]]) -> str:
    return ", ".join(
        f"{width} for a {what}" if n == 1 else f"{width * n} for {n} {what}s"
        for (what, width), n in Counter(held).items()
    )


def fit(want: int, held: list[tuple[str, int]], retry: str) -> dict[str, str]:
    taken = sum(width for _, width in held)
    width = min(want, TOTAL - taken)
    hold = f"hold {taken} of the {TOTAL} job slots mutants runs share ({describe(held)})"
    if width <= 0:
        return {
            "run": "false",
            "reason": f"Other mutants runs {hold}, so this run skipped to keep five of OttoOps' 60 free. {retry}",
        }
    out = {"run": "true", "width": str(width)}
    if width < want:
        out["note"] = f"Narrowed from {want} to {width} wide: other mutants runs {hold}."
    return out


def run_type(
    event: str,
    schedule: str,
    mode: str,
    switch: str,
    width: str = "",
    nightly: Iterable[dict] = (),
    prs: int = 0,
) -> dict[str, str]:
    scheduled, held = held_slots(nightly, prs)
    if event == "schedule":
        if switch.strip().lower() == "off":
            return {"run": "false", "reason": SWITCH_OFF}
        fields = schedule.split()
        if len(fields) != 5:
            raise PlanError(f"cannot read the cron {schedule!r}")
        kind = "diff" if fields[4] == "*" else "full"
        plan = fit(WIDTH[kind], held, RETRY[kind])
        return {**plan, "mode": kind} if plan["run"] == "true" else plan
    if event == "workflow_dispatch":
        if mode not in ("full", "diff"):
            raise PlanError(f"mode must be full or diff, got {mode!r}")
        want = dispatch_width(width)
        if scheduled:
            return {"run": "false", "reason": f"{SCHEDULED_BUSY} {RETRY[event]}"}
        plan = fit(want, held, RETRY[event])
        return {**plan, "mode": mode} if plan["run"] == "true" else plan
    raise PlanError(f"mutants-nightly does not run on {event!r}")


def pr_width(nightly: Iterable[dict], prs: int) -> dict[str, str]:
    scheduled, held = held_slots(nightly, prs)
    if scheduled:
        return {"run": "false", "reason": f"{SCHEDULED_BUSY} {RETRY['pr']}"}
    return fit(WIDTH["pr"], held, RETRY["pr"])


def shards(count: int, run_number: int = 0) -> dict[str, str]:
    n = min(min(math.ceil(count / PER_SHARD), MAX_SHARDS - 2) + run_number % 3, count)
    return {"count": str(n), "shards": json.dumps(list(range(n)))}


def graded_query(shas: list[str]) -> str:
    fields = "".join(
        f'c{i}: object(oid: "{sha}") {{ ... on Commit {{ status {{ context(name: "{GRADED_CONTEXT}") {{ state }} }} }} }} '
        for i, sha in enumerate(shas)
    )
    return f"query($owner: String!, $name: String!) {{ repository(owner: $owner, name: $name) {{ {fields}}} }}"


def gh_graphql(repo: str, query: str) -> dict:
    owner, name = repo.split("/", 1)
    out = subprocess.run(
        ["gh", "api", "graphql", "-f", f"query={query}", "-f", f"owner={owner}", "-f", f"name={name}"],
        capture_output=True,
        text=True,
        check=True,
    ).stdout
    return json.loads(out)["data"]["repository"]


def newest_graded(
    shas: Iterable[str], fetch: Callable[[str], dict]
) -> str | None:
    shas = [s for s in shas if s]
    for start in range(0, len(shas), GRADED_BATCH):
        batch = shas[start : start + GRADED_BATCH]
        repo = fetch(graded_query(batch))
        for i, sha in enumerate(batch):
            commit = repo.get(f"c{i}") or {}
            context = (commit.get("status") or {}).get("context") or {}
            if context.get("state") == "SUCCESS":
                return sha
    return None


def missing(root: Path, count: int) -> list[int]:
    done = {p.name.removeprefix("complete-") for p in root.rglob("complete-*") if p.is_file()}
    return [k for k in range(count) if str(k) not in done]


def readable(path: Path) -> bool:
    try:
        json.loads(path.read_text())
    except (OSError, UnicodeDecodeError, json.JSONDecodeError):
        return False
    return True


def checkpoint(out_dir: Path) -> None:
    tmp = out_dir / "outcomes.checkpoint.tmp"
    try:
        tmp.write_bytes((out_dir / "outcomes.json").read_bytes())
    except OSError:
        return
    if readable(tmp):
        tmp.replace(out_dir / "outcomes.checkpoint.json")
    else:
        tmp.unlink()


def restore(out_dir: Path) -> bool:
    saved = out_dir / "outcomes.checkpoint.json"
    if readable(out_dir / "outcomes.json") or not saved.is_file():
        saved.unlink(missing_ok=True)
        return False
    saved.replace(out_dir / "outcomes.json")
    return True


def merge_outcomes(root: Path, out: Path) -> dict[str, int]:
    merged: dict = {"outcomes": []}
    totals = {"total_mutants": 0, "caught": 0, "missed": 0, "timeout": 0, "unviable": 0}
    for path in sorted(root.rglob("outcomes.json")):
        try:
            data = json.loads(path.read_text())
        except (UnicodeDecodeError, json.JSONDecodeError):
            continue
        if not isinstance(data, dict):
            continue
        merged["outcomes"].extend(data.get("outcomes", []))
        for key in totals:
            totals[key] += int(data.get(key, 0))
    merged.update(totals)
    out.write_text(json.dumps(merged, indent=1) + "\n")
    graded = sum(1 for o in merged["outcomes"] if isinstance(o, dict) and o.get("scenario") != "Baseline")
    return {**totals, "graded": graded}


def alert_reasons(results: dict[str, dict], lost: str, prev_lost: str, prev_url: str) -> list[str]:
    reasons = []
    failed = sorted(job for job, r in results.items() if r.get("result") == "failure")
    cancelled = sorted(job for job, r in results.items() if r.get("result") == "cancelled")
    if failed:
        reasons.append("Jobs failed: " + ", ".join(f"`{j}`" for j in failed) + ".")
    if cancelled:
        reasons.append("Jobs were cancelled: " + ", ".join(f"`{j}`" for j in cancelled) + ".")
    if lost.split() and prev_lost.split():
        reasons.append(
            f"Shards did not finish on two runs in a row: shards {', '.join(lost.split())} on this run, "
            f"and shards {', '.join(prev_lost.split())} on the previous run ({prev_url})."
        )
    return reasons


def survivor_key(line: str) -> str:
    m = re.match(r"^(.+?):\d+:\d+: (.+)$", line.strip())
    return f"{m[1]}: {m[2]}" if m else line.strip()


def new_survivors(known: list[str] | None, missed: list[str]) -> list[str]:
    if known is None:
        return []
    left = Counter(known)
    new = []
    for line in missed:
        key = survivor_key(line)
        if left[key] > 0:
            left[key] -= 1
        else:
            new.append(line)
    return new


def next_known(known: list[str] | None, missed: list[str], reset: bool) -> list[str]:
    seen = Counter(survivor_key(line) for line in missed)
    if not reset and known is not None:
        seen |= Counter(known)
    return sorted(seen.elements())


def lines(path: str) -> list[str] | None:
    if not path:
        return None
    return [line for line in Path(path).read_text().splitlines() if line.strip()]


def emit(values: dict[str, str]) -> None:
    for key, value in values.items():
        print(f"{key}={value}")


def main(argv: list[str]) -> int:
    cmd, args = argv[0], argv[1:]
    if cmd == "run-type":
        event, schedule, mode, switch, width, nightly, prs = (args + [""] * 7)[:7]
        emit(run_type(event, schedule, mode, switch, width, json.loads(nightly or "[]"), int(prs or 0)))
    elif cmd == "pr-width":
        nightly, prs = (args + ["", ""])[:2]
        emit(pr_width(json.loads(nightly or "[]"), int(prs or 0)))
    elif cmd == "shards":
        emit(shards(int(args[0]), int(args[1]) if len(args) > 1 else 0))
    elif cmd == "graded":
        repo = args[0]
        found = newest_graded(sys.stdin.read().split(), lambda q: gh_graphql(repo, q))
        print(found or "")
    elif cmd == "missing":
        print(" ".join(str(k) for k in missing(Path(args[0]), int(args[1]))))
    elif cmd == "checkpoint":
        checkpoint(Path(args[0]))
    elif cmd == "restore":
        print("restored" if restore(Path(args[0])) else "")
    elif cmd == "merge":
        emit({k: str(v) for k, v in merge_outcomes(Path(args[0]), Path(args[1])).items()})
    elif cmd == "alert":
        results = json.loads(args[0])
        lost, prev_lost, prev_url = (args[1:] + ["", "", ""])[:3]
        for reason in alert_reasons(results, lost, prev_lost, prev_url):
            print(f"- {reason}")
    elif cmd == "survivors":
        missed_path, known_path, reset, out = args
        missed = lines(missed_path) or []
        known = lines(known_path)
        Path(out).write_text("".join(f"{key}\n" for key in next_known(known, missed, reset == "1")))
        for line in new_survivors(known, missed):
            print(line)
    else:
        raise PlanError(f"unknown command {cmd!r}")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except PlanError as err:
        print(f"::error::{err}", file=sys.stderr)
        sys.exit(1)
