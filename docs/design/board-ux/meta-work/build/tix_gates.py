#!/usr/bin/env python3
"""Check the #p-tix, #p-prs and #p-new gates (C1-C5, U1, N1, G11, strict CSP) on the built board's report.json."""

from __future__ import annotations

import itertools
import json
import re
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

PR_OPEN = {"run:run-1", "track:ledger-v2", "run:run-2"}
QUALIFIED = re.compile(r"^(widgets|ledger|atlas|gizmo)#\d+")
NEW_ISSUES = 16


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
            and all(r["jump"].split(" · ")[0] in ("Blocked", "Needs you", "Merge gate") for r in card_rows)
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


def seg_counts(seg: list[list[str]]) -> dict[str, int]:
    return {k: int(re.sub(r"\D", "", text) or -1) for k, text, _ in seg}


def contiguous(seq: list[str]) -> bool:
    return all(v == 1 for v in pieces(seq).values())


def pr_gates(report: dict[str, Any], layout: str) -> dict[str, Any]:
    light = report["stills"][f"{layout}-1440-light"]
    dark = report["stills"][f"{layout}-1440-dark"]
    p = report["probes"][layout]
    prs = light["prs"]
    inits = [r["init"] for r in prs["rows"]]
    order = [g["id"] for g in prs["groups"]]
    opened = {g["id"] for g in prs["groups"] if g["expanded"] == "true"}
    folded = [g for g in prs["groups"] if g["expanded"] == "false"]
    tix_order = [g["id"] for g in light["groups"]]
    parents = [r["parent"] for r in prs["rows"]] + [r[1] for r in p["mergedOpen"]["prs"]["merged"]["rows"]]
    pr44 = next((r for r in prs["rows"] if r["pr"] == "PR #44"), None)
    ledger = next((r for r in light["rows"] if r["label"] == "ledger#40"), None)
    card = dict(light["cardWords"]).get("ledger#40")
    counts = seg_counts(prs["seg"])
    rows = {k: [r["pr"] for r in p["prs-" + k]["prs"]["rows"]] for k in ("active", "merged", "all")}
    merged = prs["merged"]
    mopen = p["mergedOpen"]["prs"]["merged"]
    return {
        "C1": {
            "pass": contiguous(inits) and switches(inits) <= 5 and order == [g for g in tix_order if g in set(inits)],
            "switches": switches(inits),
            "pieces": pieces(inits),
            "order": order,
        },
        "C2": {
            "pass": bool(parents) and all(QUALIFIED.match(x) for x in parents) and pr44 is not None and pr44["parent"].startswith("ledger#40 · Step 2/3"),
            "parents": parents,
        },
        "C3": {
            "pass": prs["segRole"] == "group"
            and [(k, v) for k, _, v in prs["seg"]] == [("active", "true"), ("merged", "false"), ("all", "false")]
            and counts == {"active": len(rows["active"]), "merged": len(rows["merged"]), "all": len(rows["all"])}
            and sorted(rows["all"]) == sorted(rows["active"] + rows["merged"])
            and len(set(rows["all"])) == len(rows["all"]),
            "seg": prs["seg"],
            "rows": rows,
        },
        "fold": {
            "pass": opened == PR_OPEN
            and all(len([r for r in prs["rows"] if r["init"] == g["id"]]) == 1 and g["keys"].startswith("PR #") for g in folded)
            and any(g["keys"] == "PR #31 (gizmo#21)" for g in folded)
            and all(r["shown"] == (r["init"] in opened) for r in prs["rows"]),
            "opened": sorted(opened),
            "folded": [[g["id"], g["keys"]] for g in folded],
        },
        "mergeGate": {
            "pass": pr44 is not None and pr44["verdict"] == "Merge gate" and card == "Merge gate" and ledger is not None and (ledger["jump"] or "").startswith("Merge gate"),
            "prs": pr44["verdict"] if pr44 else None,
            "card": card,
            "tix": ledger["jump"] if ledger else None,
        },
        "merged": {
            "pass": merged["shown"] and merged["inPane"] and merged["atBottom"] and merged["expanded"] == "false"
            and merged["keys"] == "PR #41 (ledger#40)" and mopen["expanded"] == "true" and mopen["rows"] == [["PR #41", "ledger#40 · Step 1/3"]]
            and mopen["atBottom"],
            "landing": merged,
            "expanded": mopen,
        },
        "G11": {
            "pass": light["prs"]["contrast"]["min"] >= 4.5 and dark["prs"]["contrast"]["min"] >= 4.5,
            "light": light["prs"]["contrast"],
            "dark": dark["prs"]["contrast"],
        },
    }


def new_gates(report: dict[str, Any], layout: str) -> dict[str, Any]:
    p = report["probes"][layout]
    modes = {k: p["new-" + k]["newIssues"] for k in ("repo", "thread", "newest")}
    labels = {k: [r["label"] for r in v["rows"]] for k, v in modes.items()}
    full = all(len(v) == NEW_ISSUES and len(set(v)) == NEW_ISSUES for v in labels.values()) and len({tuple(sorted(v)) for v in labels.values()}) == 1
    light = modes["repo"]["contrast"]
    dark = p["new-dark"]["newIssues"]["contrast"]
    return {
        "C1": {
            "pass": contiguous([r["repo"] for r in modes["repo"]["rows"]]) and contiguous([r["thread"] for r in modes["thread"]["rows"]])
            and len(modes["repo"]["groups"]) == len({r["repo"] for r in modes["repo"]["rows"]})
            and len(modes["thread"]["groups"]) == len({r["thread"] for r in modes["thread"]["rows"]})
            and not modes["newest"]["groups"],
            "groups": {k: v["groups"] for k, v in modes.items()},
        },
        "C3": {
            "pass": full and modes["repo"]["segRole"] == "group"
            and all([b[2] for b in v["seg"]] == [("true" if b[0] == k else "false") for b in v["seg"]] for k, v in modes.items()),
            "rows": {k: len(v) for k, v in labels.items()},
            "seg": {k: v["seg"] for k, v in modes.items()},
        },
        "G11": {"pass": light["min"] >= 4.5 and dark["min"] >= 4.5, "light": light, "dark": dark},
    }


def page_gates(report: dict[str, Any], layout: str) -> dict[str, Any]:
    st = [report["stills"][f"{layout}-{v}"] for v in ("1440-light", "1440-dark", "1280-light")]
    return {
        "U1": {"pass": not any(s["pageScroll"] or s["sideways"] for s in st), "scroll": [[s["viewport"], s["pageScroll"], s["sideways"]] for s in st]},
        "N1": {"pass": all(s["n1"]["gradients"] == 0 and s["n1"]["shadows"] == 0 for s in st[:2]), "n1": [s["n1"] for s in st[:2]]},
    }


def parity(report: dict[str, Any]) -> dict[str, Any]:
    d, w = report["stills"]["dispatch-1440-light"], report["stills"]["workspace-1440-light"]
    pd, pw = report["probes"]["dispatch"], report["probes"]["workspace"]
    shape = lambda s: [[g["id"], g["expanded"]] for g in s["prs"]["groups"]]
    prow = lambda s: [[r["pr"], r["init"], r["parent"]] for r in s["prs"]["rows"]]
    tix = lambda s: [[g["id"], g["expanded"]] for g in s["groups"]]
    new = lambda p: {k: [p["new-" + k]["newIssues"]["groups"], [r["label"] for r in p["new-" + k]["newIssues"]["rows"]]] for k in ("repo", "thread", "newest")}
    checks = {
        "tixGroups": tix(d) == tix(w),
        "parentChips": d["parentChipsShown"] == w["parentChipsShown"],
        "prGroups": shape(d) == shape(w),
        "prRows": prow(d) == prow(w),
        "recentlyMerged": d["prs"]["merged"]["shown"] and w["prs"]["merged"]["shown"],
        "newIssues": new(pd) == new(pw),
        "noDuplicateChrome": w["contextBars"] <= 1 and w["slotCounters"] <= 1 and d["contextBars"] <= 1 and d["slotCounters"] <= 1,
    }
    return {"pass": all(checks.values()), "checks": checks}


def main() -> None:
    out = Path(sys.argv[1])
    report = json.loads((out / "report.json").read_text(encoding="utf-8"))
    result: dict[str, Any] = {"layouts": {}}
    ok = True
    for layout in ("dispatch", "workspace"):
        g = {"tix": layout_gates(report, layout), "prs": pr_gates(report, layout), "new": new_gates(report, layout), "page": page_gates(report, layout)}
        result["layouts"][layout] = g
        ok = ok and all(v["pass"] for pane in g.values() for v in pane.values())
    result["C5"] = parity(report)
    ok = ok and result["C5"]["pass"]
    csp = not report["consoleErrors"] and not report["externalRequests"]
    result["CSP"] = {"pass": csp, "consoleErrors": report["consoleErrors"], "externalRequests": report["externalRequests"]}
    result["all_pass"] = ok and csp
    (out / "gates.json").write_text(json.dumps(result, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    for layout, g in result["layouts"].items():
        for pane, gates in g.items():
            print(f"[{layout} {pane}] " + " ".join(f"{k}={'PASS' if v['pass'] else 'FAIL'}" for k, v in gates.items()))
            for k, v in gates.items():
                if not v["pass"]:
                    print(f"  {k}: {json.dumps(v, ensure_ascii=False)[:1500]}")
    print(f"C5={'PASS' if result['C5']['pass'] else 'FAIL'} {json.dumps(result['C5']['checks'])}")
    print(f"CSP={'PASS' if csp else 'FAIL'}")
    if not result["all_pass"]:
        sys.exit(1)


if __name__ == "__main__":
    main()
