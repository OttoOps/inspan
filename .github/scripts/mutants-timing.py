import json
import statistics
import sys
from pathlib import Path

KINDS = {
    "CaughtMutant": "caught",
    "MissedMutant": "missed",
    "Timeout": "timeout",
    "Unviable": "unviable",
}


def phases(outcome):
    return {p["phase"]: p["duration"] for p in outcome["phase_results"]}


def row(label, rows):
    build = [r.get("Build", 0.0) for r in rows]
    test = [r["Test"] for r in rows if "Test" in r]
    total = [sum(r.values()) for r in rows]
    cells = [
        label,
        str(len(rows)),
        f"{statistics.median(build):.1f}" if build else "-",
        f"{statistics.median(test):.1f}" if test else "-",
        f"{statistics.mean(total):.1f}" if total else "-",
    ]
    return "| " + " | ".join(cells) + " |"


def main(root):
    baselines = []
    by_kind = {kind: [] for kind in KINDS.values()}
    for path in sorted(Path(root).rglob("outcomes.json")):
        try:
            outcomes = json.loads(path.read_text())["outcomes"]
        except (UnicodeDecodeError, json.JSONDecodeError, KeyError):
            print(f"Skipped `{path}`, which is not a complete outcomes file.")
            print()
            continue
        for outcome in outcomes:
            if outcome["scenario"] == "Baseline":
                baselines.append(phases(outcome))
            elif outcome["summary"] in KINDS:
                by_kind[KINDS[outcome["summary"]]].append(phases(outcome))
    mutants = [r for rows in by_kind.values() for r in rows]
    if not mutants:
        return
    print("### Seconds per mutant")
    print()
    print("| outcome | mutants | median build | median test | mean total |")
    print("| --- | ---: | ---: | ---: | ---: |")
    for kind, rows in by_kind.items():
        if rows:
            print(row(kind, rows))
    print(row("**all**", mutants))
    print()
    for i, b in enumerate(baselines):
        print(
            f"Baseline {i}: build {b.get('Build', 0):.0f} s, test {b.get('Test', 0):.0f} s."
        )
    print()


if __name__ == "__main__":
    main(sys.argv[1])
