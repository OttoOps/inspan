import itertools
import json
import sys
from pathlib import Path
from typing import Any


def load(d: Path, name: str) -> Any:
    return json.loads((d / f"{name}.json").read_text())


def initiatives(state: dict[str, Any], flow: dict[str, Any]) -> dict[str, str]:
    nodes = {n["id"]: n for n in flow["graph"]["nodes"]}
    member: dict[str, str] = {}
    for r in flow.get("runs", []):
        t = r["target"]
        name = f"{r['id']} epic {t['epic']}" if t["kind"] == "epic" else f"{r['id']} lane {t['lane']}"
        if t["kind"] == "epic":
            member[t["epic"]] = name
        for m in r["members"]:
            member[m["id"]] = name

    def root(i: str) -> str:
        seen = set()
        while nodes.get(i, {}).get("parent") and i not in seen:
            seen.add(i)
            i = nodes[i]["parent"]
        return i

    out: dict[str, str] = {}
    for t in state["tree"]:
        if t["done"]:
            continue
        issue = t.get("issue") or ""
        n = nodes.get(issue, {})
        if issue in member:
            out[t["label"]] = member[issue]
        elif n.get("parent"):
            out[t["label"]] = f"epic {root(issue)}"
        elif n.get("trackBy") in ("label", "milestone"):
            out[t["label"]] = f"track {n['track']}"
        else:
            out[t["label"]] = "ad hoc"
    return out


def runs_of(order: list[str], key: dict[str, str]) -> dict[str, int]:
    pieces: dict[str, int] = {}
    prev = None
    for label in order:
        k = key.get(label, "?")
        if k != prev:
            pieces[k] = pieces.get(k, 0) + 1
        prev = k
    return pieces


def switches(order: list[str], key: dict[str, str]) -> int:
    ks = [key.get(x, "?") for x in order]
    return sum(1 for a, b in itertools.pairwise(ks) if a != b)


def repo(label: str) -> str:
    return label.split("#")[0]


def downstream(flow: dict[str, Any], start: str) -> tuple[list[str], list[str]]:
    nodes = {n["id"]: n for n in flow["graph"]["nodes"]}
    direct = sorted(nodes[start].get("unlocks") or [])
    seen: set[str] = set()
    todo = list(direct)
    while todo:
        i = todo.pop()
        if i in seen:
            continue
        seen.add(i)
        todo.extend(nodes.get(i, {}).get("unlocks") or [])
    return direct, sorted(seen)


def main() -> None:
    d = Path(sys.argv[1])
    state, flow, report = load(d, "state"), load(d, "flow"), load(d, "report")
    key = initiatives(state, flow)
    pr_key = {}
    for t in state["tree"]:
        if t["done"]:
            continue
        for w in t.get("workers", []):
            pr = w.get("pr") or {}
            if pr.get("number"):
                pr_key[f"PR #{pr['number']}"] = key.get(t["label"], "?")
    views: dict[str, Any] = {}
    for name, s in report["stills"].items():
        if not name.endswith("-light"):
            continue
        v: dict[str, Any] = {"telemetry": s["telemetry"], "pageScroll": s["pageScroll"], "sideways": s["sideways"]}
        if s.get("tickets"):
            order = s["tickets"]["order"]
            subs = [i for i, x in enumerate(order) if key.get(x, "").startswith("run-1 ")]
            v["tickets"] = {
                "rows": s["tickets"]["rows"],
                "inView": s["tickets"]["inView"],
                "order": order,
                "groupDividersShown": len(s["ticketGroups"]["shown"]),
                "parentChipsShown": len(s["parentChips"]),
                "parentChipsInDom": s.get("parentChipsInDom"),
                "workerChipsShown": s["workerChips"],
                "routeTracksShown": s["routeTracks"],
                "initiativeSwitches": switches(order, key),
                "repoSwitches": switches(order, {x: repo(x) for x in order}),
                "piecesPerInitiative": runs_of(order, key),
                "epicRunPositions": subs,
                "watcherPosition": order.index("widgets#100") if "widgets#100" in order else None,
            }
        if s.get("cards"):
            v["cards"] = {"rows": s["cards"]["rows"], "inView": s["cards"]["inView"]}
        if s.get("prs"):
            order = s["prs"]["order"]
            v["prs"] = {
                "rows": s["prs"]["rows"],
                "inView": s["prs"]["inView"],
                "order": order,
                "initiativeSwitches": switches(order, pr_key),
                "piecesPerInitiative": runs_of(order, pr_key),
                "parentSubtitles": s["prParents"],
            }
        if s.get("newIssues"):
            order = s["newIssues"]["order"]
            v["newIssues"] = {
                "rows": s["newIssues"]["rows"],
                "inView": s["newIssues"]["inView"],
                "repoSwitches": switches(order, {x: repo(x) for x in order}),
                "repos": sorted({repo(x) for x in order}),
            }
        if s.get("runs"):
            v["runs"] = {"rows": s["runs"]["rows"], "inView": s["runs"]["inView"], "text": s["runText"]}
        if s.get("graph"):
            g = s["graph"]
            gp = s["panes"].get("p-graph") or {}
            v["graph"] = {
                "nodes": g["nodes"],
                "nodesInViewAtLoad": g["nodesInView"],
                "lanes": len(g["lanes"]),
                "paneTop": gp.get("y"),
                "canvas": g["canvas"],
                "canvasScreens": round(g["canvas"][1] / s["viewport"][1], 2) if g["canvas"] else None,
            }
        if s.get("ready"):
            v["queue"] = {"ready": s["ready"]["rows"], "blocked": s["blocked"]["rows"] if s.get("blocked") else 0}
        views[name] = v
    direct, all_down = downstream(flow, "acme/widgets#103")
    nodes = flow["graph"]["nodes"]
    out = {
        "initiativeOfTicket": key,
        "initiativeCount": len(set(key.values())),
        "bottleneck": {"issue": "acme/widgets#103", "directUnlocks": direct, "transitive": all_down},
        "graph": {
            "nodes": len(nodes),
            "lanes": sorted({f"{n.get('trackBy')}:{n.get('track')}" for n in nodes}),
            "withUnlocks": sum(1 for n in nodes if n.get("unlocks")),
        },
        "runs": [
            {"id": r["id"], "target": r["target"], "slots": r["slots"], "progress": r["progress"]}
            for r in flow.get("runs", [])
        ],
        "stateKeys": sorted(state.keys()),
        "ticketKeys": sorted(next(t for t in state["tree"] if not t["done"]).keys()),
        "views": views,
        "probes": report["probes"],
    }
    print(json.dumps(out, indent=1))


if __name__ == "__main__":
    main()
