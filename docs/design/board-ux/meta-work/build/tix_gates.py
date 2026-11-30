#!/usr/bin/env python3
"""Check the #p-tix gates (C1-C4, G11, strict CSP) on the built board's report.json."""

from __future__ import annotations

import itertools
import json
import sys
from pathlib import Path
from typing import Any

ORDER = ["run:run-1", "track:ledger-v2", "epic:acme/gizmo#20", "run:run-2", "milestone:v2.3", "ad_hoc"]
INTERRUPT = {"run:run-1", "track:ledger-v2", "ad_hoc"}
CHIPS = {
    "widgets#101": "of widgets#100",
    "widgets#102": "of widgets#100",
    "widgets#103": "of widgets#100",
    "widgets#111": "of widgets#110 → #100",
    "gizmo#21": "of gizmo#20",
    "gizmo#22": "of gizmo#20",
}


def switches(seq: list[str]) -> int:
    return sum(1 for a, b in itertools.pairwise(seq) if a != b)


def pieces(seq: list[str]) -> dict[str, int]:
    out: dict[str, int] = {}
    for k, _ in itertools.groupby(seq):
        out[k] = out.get(k, 0) + 1
    return out


def layout_gates(report: dict[str, Any], layout: str) -> dict[str, Any]:
    light = report["stills"][f"{layout}-1440-light"]
    dark = report["stills"][f"{layout}-1440-dark"]
    p = report["probes"][layout]
    inits = [r["init"] for r in light["rows"]]
    chips = {r["label"]: r["chip"] for r in p["expanded"]["rows"] if r["chip"]}
    sync = [r for r in light["rows"] if r["init"] == "run:run-1"]
    folded = {g["id"]: g["expanded"] == "true" for g in p["folded"]["groups"]}
    landing = {g["id"]: g["expanded"] == "true" for g in light["groups"]}
    blocked_rows = [r for r in light["rows"] if r["holds"]]
    card_rows = [r for r in light["rows"] if r["jump"]]
    gates = {
        "C1": {
            "pass": switches(inits) <= 5 and all(v == 1 for v in pieces(inits).values()),
            "switches": switches(inits),
            "pieces": pieces(inits),
        },
        "C2": {
            "pass": light["parentChipsInDom"] == 6
            and light["parentChipsShown"] >= 4
            and p["expanded"]["parentChipsShown"] == 6
            and chips == CHIPS
            and light["watcherLeads"]
            and light["nestedUnderSub"]
            and sync[0]["label"] == "widgets#100"
            and sync[0]["watch"] == "epic watcher · run-1"
            and sync[0]["pill"].lower() == "blocked on you",
            "chipsShownLanding": light["parentChipsShown"],
            "chipsShownExpanded": p["expanded"]["parentChipsShown"],
            "chips": chips,
            "lead": sync[0] if sync else None,
            "subs": light["subs"],
        },
        "C3": {
            "pass": all(len(p[k]["rows"]) == 13 and len({r["label"] for r in p[k]["rows"]}) == 13 for k in ("initiative", "state", "repo"))
            and light["segRole"] == "group"
            and all(pressed == ("true" if by == "initiative" else "false") for by, pressed in light["groupBy"]),
            "rows": {k: len(p[k]["rows"]) for k in ("initiative", "state", "repo")},
            "groups": {k: [g["name"] for g in p[k]["groups"]] for k in ("initiative", "state", "repo")},
        },
        "C4": {
            "pass": [g["id"] for g in light["groups"]] == ORDER
            and sum(g["shown"] for g in light["groups"]) == 6
            and {k for k, v in landing.items() if v} == INTERRUPT
            and sum(r["shown"] for r in p["expanded"]["rows"]) == 13
            and p["expanded"]["fold"] == "Fold healthy"
            and {k for k, v in folded.items() if v} == INTERRUPT
            and p["folded"]["fold"] == "Expand all"
            and len(light["quiet"]) == 1
            and all("(" in g["text"] for g in light["groups"] if g["expanded"] == "false"),
            "order": [g["name"] for g in light["groups"]],
            "expandedOnLanding": sorted(k for k, v in landing.items() if v),
            "expandedAfterFold": sorted(k for k, v in folded.items() if v),
            "headers": [g["text"] for g in light["groups"]],
            "quiet": light["quiet"],
        },
        "rows": {
            "pass": all(r["note"] is None for r in card_rows)
            and all(r["jump"].split(" · ")[0] in ("Blocked", "Needs you") for r in card_rows)
            and [r["label"] for r in blocked_rows] == ["widgets#103"]
            and blocked_rows[0]["holds"] == "Holds 5/6"
            and all(r["dots"] == 0 for r in light["rows"])
            and any(r["step"] == "Step 2/3" for r in light["rows"])
            and p["jump"]["focusedCard"] is True,
            "jumps": {r["label"]: r["jump"] for r in card_rows},
            "holds": {r["label"]: r["holds"] for r in blocked_rows},
            "jumpFocus": p["jump"],
        },
        "G11": {
            "pass": light["contrastTix"]["min"] >= 4.5 and dark["contrastTix"]["min"] >= 4.5,
            "tixLight": light["contrastTix"],
            "tixDark": dark["contrastTix"],
            "pageLight": light["contrastPage"],
            "pageDark": dark["contrastPage"],
        },
    }
    return gates


def main() -> None:
    out = Path(sys.argv[1])
    report = json.loads((out / "report.json").read_text(encoding="utf-8"))
    result: dict[str, Any] = {"layouts": {}}
    ok = True
    for layout in ("dispatch", "workspace"):
        g = layout_gates(report, layout)
        result["layouts"][layout] = g
        ok = ok and all(v["pass"] for v in g.values())
    csp = not report["consoleErrors"] and not report["externalRequests"]
    result["CSP"] = {"pass": csp, "consoleErrors": report["consoleErrors"], "externalRequests": report["externalRequests"]}
    result["all_pass"] = ok and csp
    (out / "gates.json").write_text(json.dumps(result, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    for layout, g in result["layouts"].items():
        print(f"[{layout}] " + " ".join(f"{k}={'PASS' if v['pass'] else 'FAIL'}" for k, v in g.items()))
        for k, v in g.items():
            if not v["pass"]:
                print(f"  {k}: {json.dumps(v, ensure_ascii=False)[:1500]}")
    print(f"CSP={'PASS' if csp else 'FAIL'}")
    if not result["all_pass"]:
        sys.exit(1)


if __name__ == "__main__":
    main()
