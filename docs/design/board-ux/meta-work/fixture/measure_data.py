import json
import sys
from collections import Counter
from pathlib import Path
from typing import Any


def load(out: Path, name: str) -> Any:
    return json.loads((out / f"{name}.json").read_text())


def prs_of(tree: list[dict[str, Any]]) -> dict[str, str]:
    seen: dict[str, str] = {}
    for t in tree:
        for node in [t, *t.get("workers", [])]:
            pr = node.get("pr") or {}
            if pr.get("url"):
                seen[pr["url"]] = pr.get("verdict") or pr.get("state") or "open"
    return seen


def main() -> None:
    out = Path(sys.argv[1])
    state = load(out, "state")
    flow = load(out, "flow")
    tree = state["tree"]
    open_tickets = [t for t in tree if not t["done"]]
    repos = Counter(t["label"].split("#")[0] for t in open_tickets)
    prs = prs_of(tree)
    nodes = flow["graph"]["nodes"]
    tracks = Counter(f"{n.get('trackBy')}:{n.get('track')}" for n in nodes if n.get("state") == "open")
    runs = [
        {"id": r["id"], "target": r["target"], "state": r["state"], "slots": r["slots"], "progress": r["progress"]}
        for r in flow.get("runs", [])
    ]
    by_blocker: Counter[str] = Counter()
    for n in nodes:
        for b in n.get("blockedBy") or []:
            by_blocker[b if isinstance(b, str) else b.get("id", "")] += 1
    watchers = [
        t["label"] for t in open_tickets if any(n["id"] == t.get("issue") and n.get("subIssues") for n in nodes)
    ]
    report = {
        "openTickets": state["openTickets"],
        "maxTicketsTotal": state["maxTicketsTotal"],
        "ticketsOpenInTree": len(open_tickets),
        "ticketsDone": sum(1 for t in tree if t["done"]),
        "settled": state["counts"]["settled"],
        "workers": sum(len(t.get("workers", [])) for t in tree),
        "ticketsByRepo": dict(sorted(repos.items())),
        "prs": len(prs),
        "prsByVerdict": dict(sorted(Counter(prs.values()).items())),
        "cards": len(state["cards"]),
        "cardsByKind": dict(sorted(Counter(c["kind"] for c in state["cards"]).items())),
        "newIssues": len(state["newIssues"]),
        "feedRows": len(state["feed"]),
        "graphNodes": len(nodes),
        "graphNodesOpen": sum(1 for n in nodes if n.get("state") == "open"),
        "graphEdges": len(flow["graph"]["edges"]),
        "edgesByKind": dict(sorted(Counter(e["kind"] for e in flow["graph"]["edges"]).items())),
        "tracks": dict(sorted(tracks.items())),
        "trackCount": len(tracks),
        "queue": [q["label"] for q in flow.get("queue", [])],
        "blocked": len(flow.get("blocked", [])),
        "free": flow.get("free"),
        "runs": runs,
        "epicWatchers": watchers,
        "directBlockers": dict(by_blocker.most_common(5)),
    }
    print(json.dumps(report, indent=1))


if __name__ == "__main__":
    main()
