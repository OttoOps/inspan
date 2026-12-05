from __future__ import annotations

import heapq
import json
import math
import re
import statistics
import tomllib
import subprocess
import sys
from collections import Counter
from collections.abc import Callable, Iterable
from pathlib import Path

FIXED_SECONDS = 680
SECONDS_PER_MUTANT = 205
SHARD_SECONDS = 45 * 60
PER_SHARD = (SHARD_SECONDS - FIXED_SECONDS) // SECONDS_PER_MUTANT
MEASURED_SECONDS_PER_MUTANT = 245
UNMEASURED_PER_SHARD = (SHARD_SECONDS - FIXED_SECONDS) // MEASURED_SECONDS_PER_MUTANT
STOP_SECONDS = 80 * 60
MAX_SHARDS = 256
KINDS = {"CaughtMutant": "caught", "MissedMutant": "missed", "Timeout": "timeout", "Unviable": "unviable"}
RUST_META = frozenset("\\.+*?()|[]{}^$#&-~")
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


def shards(count: int, run_number: int = 0, per_shard: int = PER_SHARD) -> dict[str, str]:
    n = min(min(math.ceil(count / per_shard), MAX_SHARDS - 2) + run_number % 3, count)
    return {"count": str(n), "shards": json.dumps(list(range(n)))}


def full_run(title: str) -> bool:
    return title.startswith("mutants-nightly full,") and ", drill" not in title


def earlier_full_runs(runs: Iterable[dict], run_id: int) -> list[int]:
    return [
        run["databaseId"]
        for run in runs
        if run.get("databaseId") != run_id and full_run(run.get("displayTitle", ""))
    ]


def mutant_name(outcome: dict) -> str | None:
    scenario = outcome.get("scenario") if isinstance(outcome, dict) else None
    if not isinstance(scenario, dict):
        return None
    name = (scenario.get("Mutant") or {}).get("name")
    return name if isinstance(name, str) else None


def outcome_list(path: Path) -> list:
    try:
        data = json.loads(path.read_text())
    except (OSError, UnicodeDecodeError, json.JSONDecodeError):
        return []
    outcomes = data.get("outcomes") if isinstance(data, dict) else None
    return outcomes if isinstance(outcomes, list) else []


def measured_seconds(outcomes: Iterable) -> dict[str, float]:
    seconds = {}
    for outcome in outcomes:
        name = mutant_name(outcome)
        if name is not None:
            seconds[name] = sum(p.get("duration", 0.0) for p in outcome.get("phase_results") or [])
    return seconds


def estimate(names: list[str], measured: dict[str, float]) -> dict[str, float]:
    if not measured:
        return {name: float(MEASURED_SECONDS_PER_MUTANT) for name in names}
    by_key: dict[str, list[float]] = {}
    for name, secs in measured.items():
        by_key.setdefault(survivor_key(name), []).append(secs)
    mean = statistics.fmean(measured.values())
    return {
        name: measured[name]
        if name in measured
        else statistics.fmean(by_key.get(survivor_key(name)) or [mean])
        for name in names
    }


def planned(costs: dict[str, float], shard: list[str]) -> float:
    return FIXED_SECONDS + sum(costs[name] for name in shard)


def pack(costs: dict[str, float], n: int) -> list[list[str]]:
    names = list(costs)
    heap = [(0.0, k) for k in range(n)]
    shards: list[list[int]] = [[] for _ in range(n)]
    for i in sorted(range(len(names)), key=lambda i: (-costs[names[i]], i)):
        load, k = heapq.heappop(heap)
        shards[k].append(i)
        heapq.heappush(heap, (load + costs[names[i]], k))
    return [[names[i] for i in sorted(shard)] for shard in shards]


def heaviest(costs: dict[str, float], shards: list[list[str]]) -> float:
    return max((planned(costs, shard) for shard in shards), default=0.0)


def pack_to_budget(costs: dict[str, float], cap: int) -> list[list[str]]:
    cap = min(cap, len(costs))
    if cap <= 0:
        return []
    n = min(max(1, math.ceil(sum(costs.values()) / (SHARD_SECONDS - FIXED_SECONDS))), cap)
    while True:
        packed = pack(costs, n)
        if n == cap or heaviest(costs, packed) <= SHARD_SECONDS:
            return packed
        n += 1


def round_robin(names: list[str], n: int) -> list[list[str]]:
    return [names[k::n] for k in range(n)]


def plan_shards(names: list[str], measured: dict[str, float], run_number: int = 0) -> dict:
    costs = estimate(names, measured)
    if measured:
        packed = pack_to_budget(costs, MAX_SHARDS)
        rr = round_robin(names, len(packed))
        compare = heaviest(costs, rr)
    else:
        packed = round_robin(names, int(shards(len(names), run_number, UNMEASURED_PER_SHARD)["count"]))
        compare = None
    return {
        "packed": bool(measured),
        "unmeasured": sum(1 for name in names if name not in measured),
        "heaviest": heaviest(costs, packed),
        "round_robin": compare,
        "shards": [{"mutants": [{"name": n, "seconds": costs[n]} for n in shard]} for shard in packed],
    }


def shard_names(plan: dict, k: int | None = None) -> list[str]:
    picked = plan["shards"] if k is None else [plan["shards"][k]]
    return [m["name"] for shard in picked for m in shard["mutants"]]


def rust_escape(text: str) -> str:
    return "".join(f"\\{c}" if c in RUST_META else c for c in text)


def name_regex(name: str) -> str:
    return f"^{rust_escape(name)}$"


def selection_gaps(planned: list[str], selected: list[str]) -> tuple[list[str], list[str]]:
    want = set(planned)
    got = set(selected)
    return [n for n in selected if n not in want], [n for n in planned if n not in got]


def classified(root: Path) -> dict[str, tuple[dict, Path]]:
    chosen: dict[str, tuple[dict, Path]] = {}
    for path in sorted(root.rglob("outcomes.json")):
        for outcome in outcome_list(path):
            name = mutant_name(outcome)
            if name is not None and outcome.get("summary") in KINDS:
                chosen.setdefault(name, (outcome, path))
    return chosen


def graded(root: Path) -> set[str]:
    return set(classified(root))


def ungraded(plan: dict, root: Path) -> list[str]:
    done = graded(root)
    return [name for name in shard_names(plan) if name not in done]


def leftovers(plan: dict, root: Path, width: int) -> dict:
    costs = {m["name"]: m["seconds"] for shard in plan["shards"] for m in shard["mutants"]}
    left = {name: costs[name] for name in ungraded(plan, root)}
    packed = pack_to_budget(left, width)
    return {
        "packed": True,
        "unmeasured": 0,
        "heaviest": heaviest(left, packed),
        "round_robin": None,
        "shards": [{"mutants": [{"name": n, "seconds": left[n]} for n in shard]} for shard in packed],
    }


def minutes(seconds: float | None) -> str:
    return "" if seconds is None else str(round(seconds / 60))


def plan_outputs(plan: dict) -> dict[str, str]:
    n = len(plan["shards"])
    return {
        "count": str(n),
        "shards": json.dumps(list(range(n))),
        "mutants": str(len(shard_names(plan))),
        "packed": str(plan["packed"]).lower(),
        "heaviest": minutes(plan["heaviest"]),
        "round_robin": minutes(plan["round_robin"]),
        "unmeasured": str(plan["unmeasured"]),
    }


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


def merge_outcomes(
    root: Path, out: Path, lists: Path, planned: Iterable[str], finish: Iterable[str] = ()
) -> dict[str, int]:
    keep = set(planned)
    chosen = {name: picked for name, picked in classified(root).items() if name in keep}
    baselines = [
        outcome
        for path in sorted(root.rglob("outcomes.json"))
        for outcome in outcome_list(path)
        if isinstance(outcome, dict) and outcome.get("scenario") == "Baseline"
    ]
    names: dict[str, list[str]] = {kind: [] for kind in KINDS.values()}
    for name, (outcome, _) in chosen.items():
        names[KINDS[outcome["summary"]]].append(name)
    lists.mkdir(parents=True, exist_ok=True)
    for kind, found in names.items():
        (lists / f"{kind}.txt").write_text("".join(f"{name}\n" for name in sorted(found)))
    totals = {"total_mutants": len(chosen), **{kind: len(found) for kind, found in names.items()}}
    merged = {"outcomes": baselines + [outcome for outcome, _ in chosen.values()], **totals}
    out.write_text(json.dumps(merged, indent=1) + "\n")
    by_finish = {name for d in root.glob("*finish-*") if d.is_dir() for name in classified(d)}
    return {**totals, "finished": len(set(finish) & keep & by_finish)}


def alert_reasons(results: dict[str, dict], lost: str, prev_lost: str, prev_url: str) -> list[str]:
    reasons = []
    failed = sorted(job for job, r in results.items() if r.get("result") == "failure")
    cancelled = sorted(job for job, r in results.items() if r.get("result") == "cancelled")
    if failed:
        reasons.append("Jobs failed: " + ", ".join(f"`{j}`" for j in failed) + ".")
    if cancelled:
        reasons.append("Jobs were cancelled: " + ", ".join(f"`{j}`" for j in cancelled) + ".")
    if lost.strip() and prev_lost.strip():
        reasons.append(
            f"Mutants were left ungraded on two runs in a row: {lost.strip()} on this run after its finish job, "
            f"and some on the previous run ({prev_url})."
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
    elif cmd == "earlier":
        for run in earlier_full_runs(json.loads(args[0] or "[]"), int(args[1])):
            print(run)
    elif cmd == "plan":
        listed, out, run_number = args[:3]
        names = [m["name"] for m in json.loads(Path(listed).read_text() or "[]")]
        measured = measured_seconds(outcome_list(Path(args[3]))) if len(args) > 3 and args[3] else {}
        plan = plan_shards(names, measured, int(run_number))
        Path(out).write_text(json.dumps(plan, indent=1) + "\n")
        emit(plan_outputs(plan))
    elif cmd == "regexes":
        for name in shard_names(json.loads(Path(args[0]).read_text()), int(args[1])):
            print(name_regex(name))
    elif cmd == "check-selection":
        plan_path, k, selected_path, label = args
        planned = shard_names(json.loads(Path(plan_path).read_text()), int(k))
        selected = [m["name"] for m in json.loads(Path(selected_path).read_text() or "[]")]
        extra, absent = selection_gaps(planned, selected)
        for name in absent:
            print(f"::warning::Shard {label}'s cargo-mutants does not list {name}, so it stays ungraded.")
        if extra:
            print(
                f"::error::Shard {label} would grade {len(extra)} mutants outside its list of {len(planned)}, "
                "so it stops before grading: " + "; ".join(extra)
            )
            return 1
        if not absent:
            print(f"Shard {label}'s cargo-mutants lists exactly its {len(selected)} planned mutants.")
    elif cmd == "leftovers":
        plan_path, root, width, out = args
        finish = leftovers(json.loads(Path(plan_path).read_text()), Path(root), int(width))
        Path(out).write_text(json.dumps(finish, indent=1) + "\n")
        emit(plan_outputs(finish))
    elif cmd == "ungraded":
        for name in ungraded(json.loads(Path(args[0]).read_text()), Path(args[1])):
            print(name)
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
        root, out, lists, plan_path = args[:4]
        planned = shard_names(json.loads(Path(plan_path).read_text()))
        finish_path = Path(args[4]) if len(args) > 4 and args[4] else None
        finish = shard_names(json.loads(finish_path.read_text())) if finish_path and finish_path.is_file() else []
        emit({k: str(v) for k, v in merge_outcomes(Path(root), Path(out), Path(lists), planned, finish).items()})
    elif cmd == "examine-re":
        with Path(args[0]).open("rb") as f:
            print("yes" if "examine_re" in tomllib.load(f) else "")
    elif cmd == "timed":
        print(len(measured_seconds(outcome_list(Path(args[0])))))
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
