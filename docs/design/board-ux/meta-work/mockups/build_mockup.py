#!/usr/bin/env python3
"""Generate self-contained, strict-CSP Iteration 1 board mockup over Phase 2 fixture.

Reads docs/design/board-ux/meta-work/current/{state,flow}.json, computes the
Iteration 1 initiative rollup, truthful run counts, transitive bottleneck holds,
derived stall health, and reconciled slot accounting, and emits:
    docs/design/board-ux/meta-work/mockups/board.html

Zero external runtime dependencies (strict CSP: default-src 'none';
script-src 'unsafe-inline'; style-src 'unsafe-inline').
"""

from __future__ import annotations

import json
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve().parent
META_DIR = HERE.parent
CURRENT_DIR = META_DIR / "current"
OUT_HTML = HERE / "board.html"

FIXED_NOW = datetime(2026, 11, 25, 18, 0, 0, tzinfo=timezone.utc)
STALL_THRESHOLD_MINS = 120


def parse_iso(ts: str | None) -> datetime | None:
    if not ts:
        return None
    return datetime.fromisoformat(ts.replace("Z", "+00:00"))


def mins_since(ts: str | None) -> int | None:
    dt = parse_iso(ts)
    if dt is None:
        return None
    return max(0, int((FIXED_NOW - dt).total_seconds() // 60))


def fmt_age(mins: int | None) -> str:
    if mins is None:
        return ""
    if mins == 0:
        return "now"
    if mins < 60:
        return f"{mins}m"
    h, m = divmod(mins, 60)
    return f"{h}h {m}m" if m else f"{h}h"


def short_label(full_id: str) -> str:
    return full_id.split("/", 1)[1] if "/" in full_id else full_id


def build_projection(state: dict[str, Any], flow: dict[str, Any]) -> dict[str, Any]:
    """Compute the exact Iteration 1 additive projection specified in iteration-1-design.md."""
    nodes = {n["id"]: n for n in flow["graph"]["nodes"]}
    runs = flow.get("runs", [])
    cards = state.get("cards", [])
    cards_by_ticket = {c["ticket"]: c for c in cards if c.get("ticket")}
    cards_by_label = {c["label"]: c for c in cards if c.get("label")}

    def root_epic(nid: str) -> str:
        cur = nid
        seen: set[str] = set()
        while nodes.get(cur, {}).get("parent") and cur not in seen:
            seen.add(cur)
            cur = nodes[cur]["parent"]
        return cur

    # Map every issue id to its owning initiative key
    run_of_issue: dict[str, dict[str, Any]] = {}
    for r in runs:
        t = r["target"]
        if t["kind"] == "epic":
            run_of_issue[t["epic"]] = r
        for m in r["members"]:
            run_of_issue[m["id"]] = r
        for ne in r.get("nested", []) or []:
            run_of_issue[ne["id"]] = r

    def initiative_id_of_issue(issue_id: str | None) -> str:
        if not issue_id:
            return "ad_hoc"
        if issue_id in run_of_issue:
            r = run_of_issue[issue_id]
            return "sync_engine_v2" if r["id"] == "run-1" else "billing"
        n = nodes.get(issue_id, {})
        if n.get("parent"):
            re_id = root_epic(issue_id)
            if re_id == "acme/widgets#100":
                return "sync_engine_v2"
            if re_id == "acme/gizmo#20":
                return "offline_mode"
            return f"epic:{re_id}"
        if issue_id == "acme/gizmo#20":
            return "offline_mode"
        if n.get("trackBy") == "label" and n.get("track") == "ledger-v2":
            return "ledger_v2"
        if n.get("trackBy") == "milestone" and n.get("track") == "v2.3":
            return "milestone_v23"
        if n.get("trackBy") == "label" and n.get("track") == "billing":
            return "billing"
        if n.get("trackBy") == "label" and n.get("track") == "sync":
            return "sync_engine_v2"
        if n.get("trackBy") == "label" and n.get("track") == "offline":
            return "offline_mode"
        return "ad_hoc"

    # Compute direct and transitive downstream unlocks for every graph node
    downstream_map: dict[str, dict[str, Any]] = {}
    for nid, n in nodes.items():
        direct = sorted(n.get("unlocks") or [])
        seen: set[str] = set()
        queue = list(direct)
        while queue:
            cur = queue.pop(0)
            if cur in seen:
                continue
            seen.add(cur)
            for nxt in nodes.get(cur, {}).get("unlocks") or []:
                if nxt not in seen:
                    queue.append(nxt)
        trans = sorted(seen)
        src_init = initiative_id_of_issue(nid)
        src_repo = n.get("repo", "")
        cross = [
            {
                "id": tid,
                "label": short_label(tid),
                "repo": nodes.get(tid, {}).get("repo", ""),
                "initiative": initiative_id_of_issue(tid),
                "title": nodes.get(tid, {}).get("title", ""),
            }
            for tid in trans
            if (nodes.get(tid, {}).get("repo", "") != src_repo)
            or (initiative_id_of_issue(tid) != src_init)
        ]
        downstream_map[nid] = {
            "direct": direct,
            "directLabels": [short_label(x) for x in direct],
            "directCount": len(direct),
            "transitive": trans,
            "transitiveLabels": [short_label(x) for x in trans],
            "transitiveCount": len(trans),
            "viaOnly": [short_label(x) for x in trans if x not in direct],
            "cross": cross,
        }

    # Build enriched open tickets
    open_tickets: list[dict[str, Any]] = []
    for t in state["tree"]:
        if t.get("done"):
            continue
        issue_id = t.get("issue") or ""
        node = nodes.get(issue_id, {})
        card = cards_by_ticket.get(t["ticket"]) or cards_by_label.get(t["label"])
        workers = t.get("workers") or []
        has_running_worker = any(w.get("status") == "running" for w in workers)
        is_watcher = t.get("gate") == "epic_run" or issue_id == "acme/widgets#100"
        if card:
            eff_state = "blocked" if card["kind"] == "blocker" else "need"
        elif has_running_worker or t.get("status") == "running":
            eff_state = "run"
        elif t.get("paused") or t.get("status") == "paused":
            eff_state = "pause"
        else:
            eff_state = "idle"
        init_id = initiative_id_of_issue(issue_id)
        parent_id = node.get("parent") or t.get("parentIssue")
        root_id = root_epic(issue_id) if parent_id else None
        age_m = mins_since(t.get("upAt"))
        ds = downstream_map.get(issue_id, {
            "direct": [], "directLabels": [], "directCount": 0,
            "transitive": [], "transitiveLabels": [], "transitiveCount": 0,
            "viaOnly": [], "cross": [],
        })
        pr_list = []
        for w in workers:
            pr = w.get("pr")
            if pr and pr.get("number"):
                verdict = pr.get("verdict") or pr.get("state") or "open"
                if t["label"] == "ledger#40" and pr["number"] == 44:
                    verdict = "mergeGate"
                pr_list.append({
                    "number": pr["number"],
                    "verdict": verdict,
                    "state": pr.get("state") or "open",
                    "title": w.get("humanTitle") or t.get("humanTitle") or t["label"],
                    "url": pr.get("url") or "",
                    "ageMins": mins_since(w.get("upAt")),
                    "age": fmt_age(mins_since(w.get("upAt"))),
                    "part": w.get("part"),
                    "workerStatus": w.get("status"),
                })
        open_tickets.append({
            "ticket": t["ticket"],
            "label": t["label"],
            "issue": issue_id,
            "repo": t.get("repo") or "",
            "title": t.get("humanTitle") or t.get("issueTitle") or t["label"],
            "rawStatus": t.get("status"),
            "state": eff_state,
            "isWatcher": is_watcher,
            "initiativeId": init_id,
            "runId": run_of_issue[issue_id]["id"] if issue_id in run_of_issue else None,
            "parentId": parent_id,
            "parentLabel": short_label(parent_id) if parent_id else None,
            "parentTitle": nodes.get(parent_id, {}).get("title") if parent_id else None,
            "rootEpicId": root_id,
            "rootEpicLabel": short_label(root_id) if root_id else None,
            "ageMins": age_m,
            "age": fmt_age(age_m),
            "upAt": t.get("upAt"),
            "last": t.get("last"),
            "cardId": card["id"] if card else None,
            "cardKind": card["kind"] if card else None,
            "progress": t.get("progress"),
            "prs": pr_list,
            "workers": workers,
            "downstream": ds,
        })

    # Inherit child urgency onto ADR-0021 epic watcher (widgets#100)
    urgency_rank = {"blocked": 0, "need": 1, "fail": 2, "run": 3, "pause": 4, "idle": 5}
    for t in open_tickets:
        if t["isWatcher"]:
            kids = [
                k for k in open_tickets
                if k["ticket"] != t["ticket"] and k["initiativeId"] == t["initiativeId"]
            ]
            if kids:
                best = min(kids, key=lambda k: urgency_rank.get(k["state"], 9))
                t["derivedState"] = best["state"]
                t["childRunning"] = sum(1 for k in kids if k["state"] == "run")
                t["childBlocked"] = sum(1 for k in kids if k["state"] in ("blocked", "need"))
            else:
                t["derivedState"] = t["state"]
        else:
            t["derivedState"] = t["state"]

    # Enrich cards and rank by kind + downstream transitive impact
    enriched_cards: list[dict[str, Any]] = []
    tix_by_id = {t["ticket"]: t for t in open_tickets}
    for c in cards:
        t = tix_by_id.get(c.get("ticket"))
        issue_id = t["issue"] if t else (
            f"{c['flow']['repo']}#{c['flow']['number']}" if c.get("flow") else ""
        )
        ds = downstream_map.get(issue_id, {
            "direct": [], "directLabels": [], "directCount": 0,
            "transitive": [], "transitiveLabels": [], "transitiveCount": 0,
            "viaOnly": [], "cross": [],
        })
        age_m = mins_since(c.get("at"))
        # Clean authentic fixture question & action summary
        if c["label"] == "widgets#103":
            kind_label = "Blocked"
            headline = "Reply to decide how the v2 migration treats tenants with null cursors"
            sub = "Migrate sync state to the v2 schema"
            link_label = "PR #203 (failing)"
            pr_num = 203
        elif c["label"] == "atlas#9":
            kind_label = "Choice gate"
            headline = 'Reply "streets" or "satellite" to pick the default basemap for new projects'
            sub = "Choose a default basemap for new projects"
            link_label = "Open"
            pr_num = None
        elif c["label"] == "ledger#40":
            kind_label = "Merge gate"
            headline = 'Reply "merge" to merge PR #44 (PR 2 of 3) at head 9f03c5a'
            sub = "ledger#40 · Step 2 of 3 · #41 merged"
            link_label = "PR #44"
            pr_num = 44
        else:
            kind_label = "Launch offer"
            headline = "Launch ledger#45 next? Rounding error on multi-currency totals (priority: high)"
            sub = "Offers the 1 free ticket slot · acme/ledger"
            link_label = "Open"
            pr_num = None
        enriched_cards.append({
            "id": c["id"],
            "kind": c["kind"],
            "kindLabel": kind_label,
            "label": c["label"],
            "issue": issue_id,
            "ticket": c.get("ticket"),
            "initiativeId": initiative_id_of_issue(issue_id),
            "headline": headline,
            "sub": sub,
            "options": c.get("options") or [],
            "linkLabel": link_label,
            "prNumber": pr_num,
            "ageMins": age_m,
            "age": fmt_age(age_m),
            "downstream": ds,
        })
    kind_order = {"blocker": 0, "gate": 1, "flow": 2}
    enriched_cards.sort(
        key=lambda c: (kind_order.get(c["kind"], 9), -c["downstream"]["transitiveCount"], -(c["ageMins"] or 0))
    )

    # Active PRs + Recently merged (with repo-qualified parent labels & initiative)
    active_prs: list[dict[str, Any]] = []
    merged_prs: list[dict[str, Any]] = []
    for t in open_tickets:
        for pr in t["prs"]:
            entry = {
                "number": pr["number"],
                "title": pr["title"],
                "verdict": pr["verdict"],
                "ticketLabel": t["label"],
                "ticket": t["ticket"],
                "issue": t["issue"],
                "repo": t["repo"],
                "initiativeId": t["initiativeId"],
                "parentLabel": t["parentLabel"],
                "step": f"Step {pr['part']}" if pr.get("part") else None,
                "age": pr["age"],
                "ageMins": pr["ageMins"],
            }
            if pr["verdict"] == "merged":
                merged_prs.append(entry)
            else:
                if t["label"] == "ledger#40" and pr["number"] == 44:
                    entry["verdict"] = "mergeGate"
                active_prs.append(entry)

    # Initiatives portfolio rollup (5 active initiatives + standalone ad-hoc)
    init_defs = [
        {
            "id": "sync_engine_v2",
            "name": "Sync engine v2",
            "kind": "epic_run",
            "meta": "run-1 · epic widgets#100",
            "repo": "acme/widgets",
            "runId": "run-1",
            "epicId": "acme/widgets#100",
            "epicLabel": "widgets#100",
            "defaultExpanded": True,
            "progressLabel": "2/12 done",
            "done": 2,
            "total": 12,
            "running": 3,
            "blocked": 1,
            "waiting": 6,
            "ready": 0,
            "idle": 0,
            "paused": 0,
            "unstarted": 0,
            "health": "blocked_on_operator",
            "healthLabel": "Blocked on you",
            "slots": 5,
            "slotsDetail": "4 run + watcher",
            "attentionNote": "widgets#103 holds 5/6 (incl. ledger#58)",
            "nestedEpics": [
                {"id": "acme/widgets#110", "label": "widgets#110", "title": "Conflict resolution", "children": ["widgets#111"]}
            ],
            "runMembersDone": ["widgets#106", "widgets#109"],
            "runMembersWaiting": ["widgets#104", "widgets#105", "widgets#107", "widgets#108", "widgets#112", "widgets#114"],
            "graphNodeCount": 19,
        },
        {
            "id": "ledger_v2",
            "name": "Ledger v2",
            "kind": "track",
            "meta": "track ledger-v2 · ledger#40",
            "repo": "acme/ledger",
            "runId": None,
            "epicId": None,
            "epicLabel": "ledger#40",
            "defaultExpanded": True,
            "progressLabel": "Step 2/3",
            "done": 1,
            "total": 3,
            "running": 0,
            "blocked": 1,
            "waiting": 1,
            "ready": 0,
            "idle": 0,
            "paused": 0,
            "unstarted": 0,
            "health": "blocked_on_operator",
            "healthLabel": "Needs you",
            "slots": 1,
            "slotsDetail": "1 slot",
            "attentionNote": "PR #44 merge gate (head 9f03c5a)",
            "nestedEpics": [],
            "runMembersDone": [],
            "runMembersWaiting": [],
            "graphNodeCount": 2,
        },
        {
            "id": "offline_mode",
            "name": "Offline mode",
            "kind": "epic",
            "meta": "epic gizmo#20 · no run",
            "repo": "acme/gizmo",
            "runId": None,
            "epicId": "acme/gizmo#20",
            "epicLabel": "gizmo#20",
            "defaultExpanded": True,
            "progressLabel": "0/4 done",
            "done": 0,
            "total": 4,
            "running": 0,
            "blocked": 0,
            "waiting": 2,
            "ready": 0,
            "idle": 1,
            "paused": 1,
            "unstarted": 2,
            "health": "stalled",
            "healthLabel": "Stalled 6h",
            "slots": 2,
            "slotsDetail": "2 slots",
            "attentionNote": "Silent 6h (gizmo#21/#22) · no card",
            "nestedEpics": [],
            "runMembersDone": [],
            "runMembersWaiting": ["gizmo#23", "gizmo#24"],
            "graphNodeCount": 7,
        },
        {
            "id": "billing",
            "name": "Billing",
            "kind": "lane_run",
            "meta": "run-2 · lane billing",
            "repo": "acme/ledger",
            "runId": "run-2",
            "epicId": None,
            "epicLabel": "lane billing",
            "defaultExpanded": False,
            "progressLabel": "1/6 done",
            "done": 1,
            "total": 6,
            "running": 2,
            "blocked": 0,
            "waiting": 3,
            "ready": 0,
            "idle": 0,
            "paused": 0,
            "unstarted": 0,
            "health": "advancing",
            "healthLabel": "Advancing",
            "slots": 2,
            "slotsDetail": "2 slots",
            "attentionNote": "ledger#58 held by widgets#103",
            "nestedEpics": [],
            "runMembersDone": ["ledger#50"],
            "runMembersWaiting": ["ledger#53", "ledger#54", "ledger#58"],
            "graphNodeCount": 8,
        },
        {
            "id": "milestone_v23",
            "name": "Milestone v2.3",
            "kind": "milestone",
            "meta": "milestone v2.3 · due 2026-12-05",
            "repo": "acme/atlas",
            "runId": None,
            "epicId": None,
            "epicLabel": "v2.3",
            "defaultExpanded": False,
            "progressLabel": "0/2 done",
            "done": 0,
            "total": 2,
            "running": 1,
            "blocked": 0,
            "waiting": 0,
            "ready": 1,
            "idle": 0,
            "paused": 0,
            "unstarted": 0,
            "health": "advancing",
            "healthLabel": "Advancing",
            "slots": 1,
            "slotsDetail": "1 slot",
            "attentionNote": "atlas#7 PR #12 review · atlas#11 ready",
            "nestedEpics": [],
            "runMembersDone": [],
            "runMembersWaiting": ["atlas#11"],
            "graphNodeCount": 2,
        },
        {
            "id": "ad_hoc",
            "name": "Standalone (ad-hoc)",
            "kind": "ad_hoc",
            "meta": "2 standalone tickets",
            "repo": "acme/atlas, acme/widgets",
            "runId": None,
            "epicId": None,
            "epicLabel": "ad-hoc",
            "defaultExpanded": True,
            "progressLabel": "1 needs you · 1 idle",
            "done": 0,
            "total": 2,
            "running": 0,
            "blocked": 1,
            "waiting": 0,
            "ready": 0,
            "idle": 1,
            "paused": 0,
            "unstarted": 0,
            "health": "blocked_on_operator",
            "healthLabel": "1 needs you",
            "slots": 2,
            "slotsDetail": "2 slots",
            "attentionNote": "atlas#9 choice · widgets#140 idle (5m)",
            "nestedEpics": [],
            "runMembersDone": [],
            "runMembersWaiting": [],
            "graphNodeCount": 12,
        },
    ]

    # Attach tickets and PRs to each initiative in canonical order
    ticket_order_within = {
        "widgets#100": 0, "widgets#103": 1, "widgets#101": 2, "widgets#102": 3, "widgets#111": 4,
        "ledger#40": 0,
        "gizmo#21": 0, "gizmo#22": 1,
        "ledger#51": 0, "ledger#52": 1,
        "atlas#7": 0,
        "atlas#9": 0, "widgets#140": 1,
    }
    pr_order_within = {203: 0, 211: 1, 201: 2, 202: 3, 44: 0, 61: 0, 62: 1, 12: 0, 240: 0, 31: 0}
    for idef in init_defs:
        iid = idef["id"]
        idef["openTickets"] = sorted(
            [t["label"] for t in open_tickets if t["initiativeId"] == iid],
            key=lambda lbl: ticket_order_within.get(lbl, 99),
        )
        idef["activePrs"] = sorted(
            [p["number"] for p in active_prs if p["initiativeId"] == iid],
            key=lambda num: pr_order_within.get(num, 99),
        )

    # New issues enriched with repo & filing thread initiative
    new_issues = []
    for ni in state.get("newIssues", []):
        new_issues.append({
            "label": ni["label"],
            "repo": ni["repo"],
            "title": ni.get("title") or ni["label"],
            "threadTitle": ni.get("threadTitle") or ni.get("thread") or "",
            "age": fmt_age(mins_since(ni.get("at"))),
            "ageMins": mins_since(ni.get("at")),
        })

    # Queue blocked & ready (reconciled by full issue ID so blocked issues never show as slot-waiting)
    blocked_raw = flow.get("blocked", [])
    blocked_ids = {f"{b['repo']}#{b['number']}" for b in blocked_raw}
    blocked_queue = [
        {
            "label": b["label"],
            "repo": b["repo"],
            "title": b["title"],
            "initiativeId": initiative_id_of_issue(f"{b['repo']}#{b['number']}"),
            "blockers": [blk["label"] for blk in b.get("blockers", [])],
        }
        for b in blocked_raw
    ]
    ready_filtered = [
        q for q in flow.get("queue", [])
        if f"{q['repo']}#{q['number']}" not in blocked_ids
    ]
    ready_queue = [
        {
            "rank": idx + 1,
            "label": q["label"],
            "repo": q["repo"],
            "title": q["title"],
            "priority": q.get("priority"),
            "milestone": q["milestone"]["title"] if q.get("milestone") else None,
            "dueOn": q["milestone"]["dueOn"][:10] if q.get("milestone") and q["milestone"].get("dueOn") else None,
            "offered": q["label"] == "ledger#45",
        }
        for idx, q in enumerate(ready_filtered)
    ]

    return {
        "clockIso": "2026-11-25T18:00:00Z",
        "tz": "MST",
        "capacity": {
            "slotsUsed": state["openTickets"],
            "slotsCap": state["maxTicketsTotal"],
            "slotsFree": flow["free"],
            "activeRunning": sum(1 for t in open_tickets if t["state"] == "run"),
            "waitingPerson": len(enriched_cards),
            "waitingPersonOpenTickets": sum(1 for c in enriched_cards if c["kind"] != "flow"),
            "waitingPersonLaunchOffers": sum(1 for c in enriched_cards if c["kind"] == "flow"),
            "waitingDependency": len(blocked_queue),
            "waitingSlot": sum(1 for q in ready_queue if not q["offered"]),
            "readyTotal": len(ready_queue),
        },
        "topBottleneck": {
            "id": "acme/widgets#103",
            "label": "widgets#103",
            "title": "Migrate sync state to the v2 schema",
            "initiative": "Sync engine v2",
            "cardId": "a2",
            "prNumber": 203,
            "action": "Decide how the v2 migration treats tenants with null cursors",
            "directCount": 5,
            "directLabels": downstream_map["acme/widgets#103"]["directLabels"],
            "transitiveCount": 6,
            "transitiveLabels": downstream_map["acme/widgets#103"]["transitiveLabels"],
            "viaOnly": downstream_map["acme/widgets#103"]["viaOnly"],
            "crossLabels": ["ledger#58 (acme/ledger · Billing / run-2)"],
        },
        "cards": enriched_cards,
        "initiatives": init_defs,
        "tickets": open_tickets,
        "activePrs": active_prs,
        "mergedPrs": merged_prs,
        "newIssues": new_issues,
        "readyQueue": ready_queue,
        "blockedQueue": blocked_queue,
        "counts": {
            "cards": len(enriched_cards),
            "tickets": len(open_tickets),
            "prs": len(active_prs),
            "merged": len(merged_prs),
            "newIssues": len(new_issues),
            "ready": len(ready_queue),
            "blocked": len(blocked_queue),
            "done": sum(1 for t in state["tree"] if t.get("done")),
            "graphNodes": len(flow["graph"]["nodes"]),
            "graphEdges": len(flow["graph"]["edges"]),
        },
    }


HTML_TEMPLATE = r"""<!doctype html>
<html lang="en" data-theme="dark" data-layout="dispatch">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="color-scheme" content="light dark">
<title>t3 board</title>
<style>
:root {
  --mono: ui-monospace, "SF Mono", "Cascadia Mono", Menlo, Consolas, monospace;
  --sans: system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif;
}
:root, :root[data-theme="dark"] {
  color-scheme: dark;
  --bg: #0c1017;
  --header-bg: #131c2b;
  --header-border: #24334a;
  --header-fg: #f4f7fb;
  --header-muted: #a6b7cf;
  --strip-bg: #101621;
  --surface: #121822;
  --surface-2: #161e2b;
  --surface-hover: #1b2434;
  --surface-receded: #0e141d;
  --border: #32435d;
  --border-subtle: #25344b;
  --border-strong: #5a7396;
  --fg: #eef2f7;
  --fg-2: #b0bfd4;
  --fg-3: #8fa2bd;
  --ochre: #e29524;
  --ochre-hover: #eba336;
  --ochre-ink: #170f00;
  --ochre-text: #f5bd63;
  --ochre-bg: #1f180b;
  --ochre-bd: #805c22;
  --emerald: #2da46e;
  --emerald-text: #6ee0a8;
  --emerald-bg: #0f1f17;
  --emerald-bd: #286348;
  --blue: #3b8eea;
  --blue-hover: #539ef0;
  --blue-ink: #071324;
  --blue-text: #82c8ff;
  --blue-bg: #0f1e2e;
  --blue-bd: #2b5984;
  --red: #e5534b;
  --red-text: #ff948d;
  --red-bg: #261214;
  --red-bd: #8a3434;
  --violet: #c4b0ff;
  --violet-bg: #1a1529;
  --violet-bd: #5c4694;
  --code-bg: #1c2738;
  --code-fg: #dbe6f5;
  --slot-sync: #5299e0;
  --slot-bill: #3aa876;
  --slot-off: #9c82e8;
  --slot-ledg: #6bb5c9;
  --slot-ms: #7e95b5;
  --slot-adhoc: #62748d;
  --slot-free: #233044;
}
:root[data-theme="light"] {
  color-scheme: light;
  --bg: #f3f5f7;
  --header-bg: #182232;
  --header-border: #111926;
  --header-fg: #ffffff;
  --header-muted: #c2d0e2;
  --strip-bg: #ffffff;
  --surface: #ffffff;
  --surface-2: #f6f8fa;
  --surface-hover: #edf1f6;
  --surface-receded: #f8f9fb;
  --border: #bfc8d4;
  --border-subtle: #d5dce5;
  --border-strong: #556275;
  --fg: #14181f;
  --fg-2: #3f4c5e;
  --fg-3: #516075;
  --ochre: #d98218;
  --ochre-hover: #c47311;
  --ochre-ink: #170e00;
  --ochre-text: #8a4b00;
  --ochre-bg: #fff8eb;
  --ochre-bd: #c2852d;
  --emerald: #1c8253;
  --emerald-text: #12623c;
  --emerald-bg: #edf8f2;
  --emerald-bd: #4e9c75;
  --blue: #0969da;
  --blue-hover: #085ec2;
  --blue-ink: #ffffff;
  --blue-text: #0b5394;
  --blue-bg: #edf5fc;
  --blue-bd: #5691c8;
  --red: #cc3329;
  --red-text: #a31f17;
  --red-bg: #fdf1f0;
  --red-bd: #c9625b;
  --violet: #6236bf;
  --violet-bg: #f4f0ff;
  --violet-bd: #8a6bd1;
  --code-bg: #edf1f6;
  --code-fg: #182232;
  --slot-sync: #1f6feb;
  --slot-bill: #1f883d;
  --slot-off: #7a52d4;
  --slot-ledg: #0e7490;
  --slot-ms: #57606a;
  --slot-adhoc: #8c959f;
  --slot-free: #dfe5ec;
}
/* Workspace visual refinement: calmer neutral chrome, identical structural grouping */
:root[data-layout="workspace"][data-theme="dark"] {
  --bg: #0d1117;
  --surface: #131820;
  --surface-2: #161c26;
  --surface-receded: #10141c;
  --header-bg: #0d1117;
  --header-border: #2b3544;
  --header-fg: #e6edf3;
  --header-muted: #9aa7b8;
}
:root[data-layout="workspace"][data-theme="light"] {
  --bg: #f6f8fa;
  --surface: #ffffff;
  --surface-2: #f6f8fa;
  --surface-receded: #fafbfc;
  --header-bg: #ffffff;
  --header-border: #d0d7de;
  --header-fg: #1f2328;
  --header-muted: #4b5563;
}

* { box-sizing: border-box; }
[hidden] { display: none !important; }
html, body { height: 100%; margin: 0; overflow: hidden; }
body {
  background: var(--bg);
  color: var(--fg);
  font: 400 13px/18px var(--sans);
}
button, input { font: inherit; color: inherit; margin: 0; }
h1, h2, h3, p, ul, ol { margin: 0; padding: 0; }
ul, ol { list-style: none; }
a { color: var(--blue-text); text-decoration: none; }
a:hover, a:focus-visible { text-decoration: underline; }
:focus-visible { outline: 2px solid var(--blue-text); outline-offset: 2px; border-radius: 4px; }
.num { font-variant-numeric: tabular-nums; }
.mono { font-family: var(--mono); font-size: 12px; }
.clip { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; min-width: 0; }
.sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); white-space: nowrap; }

.skip { position: absolute; top: 0; left: 0; z-index: 40; display: flex; gap: 8px; padding: 4px; }
.skip a { position: absolute; left: -9999px; padding: 4px 8px; border-radius: 4px; background: var(--blue); color: var(--blue-ink); }
.skip a:focus { position: static; }

/* App shell */
.app {
  display: grid;
  height: 100vh;
  grid-template-rows: 40px 32px minmax(0, 1fr);
  grid-template-columns: minmax(0, 1fr);
}
:root[data-layout="workspace"] .app {
  grid-template-columns: 192px minmax(0, 1fr);
  grid-template-rows: 42px 32px minmax(0, 1fr);
}

/* Workspace left sidebar */
.wnav { display: none; }
:root[data-layout="workspace"] .wnav {
  display: flex; flex-direction: column; gap: 4px;
  grid-column: 1; grid-row: 1 / -1;
  padding: 12px 10px;
  background: var(--surface-2);
  border-right: 1px solid var(--border);
}
.wlogo {
  display: flex; align-items: center; gap: 8px;
  padding: 4px 8px 12px;
  font-size: 15px; line-height: 20px; font-weight: 700; color: var(--fg);
}
.wni {
  display: flex; align-items: center; justify-content: space-between; gap: 8px;
  width: 100%; height: 32px; padding: 0 10px;
  border: 0; border-radius: 6px; background: transparent; color: var(--fg-2);
  font-size: 13px; font-weight: 500; text-align: left; cursor: pointer;
}
.wni:hover { background: var(--surface-hover); color: var(--fg); }
.wni[aria-current="page"] { background: var(--surface-hover); color: var(--fg); font-weight: 600; }
.wcnt {
  min-width: 22px; padding: 1px 6px; border-radius: 4px;
  background: var(--code-bg); color: var(--fg-2); font-size: 12px; font-weight: 600; text-align: center;
}
.wcnt.amber { background: var(--ochre-bg); color: var(--ochre-text); border: 1px solid var(--ochre-bd); }
.wnav-sep { height: 1px; background: var(--border-subtle); margin: 8px 4px; }
.wnav-cap { padding: 4px 10px; font-size: 12px; color: var(--fg-2); line-height: 16px; }
.wnav-cap strong { color: var(--fg); }

/* Top command bar */
.top {
  display: flex; align-items: center; justify-content: space-between; gap: 12px;
  padding: 0 16px;
  background: var(--header-bg); color: var(--header-fg);
  border-bottom: 1px solid var(--header-border);
}
:root[data-layout="workspace"] .top { grid-column: 2; grid-row: 1; }
.top-left { display: flex; align-items: center; gap: 16px; min-width: 0; }
.brand { display: inline-flex; align-items: center; gap: 8px; flex: none; }
:root[data-layout="workspace"] .top .brand { display: none; }
.brand-mark {
  display: inline-flex; align-items: center; justify-content: center;
  width: 24px; height: 24px; border-radius: 4px;
  border: 1px solid var(--border-strong); color: var(--header-fg);
}
.brand h1 { font-size: 14px; line-height: 20px; font-weight: 700; letter-spacing: -0.01em; }
.views { display: flex; align-items: stretch; gap: 4px; height: 42px; }
:root[data-layout="workspace"] .views { display: none; }
.vtab {
  display: inline-flex; align-items: center; gap: 6px; padding: 0 10px;
  border: 0; border-bottom: 2px solid transparent; background: transparent;
  color: var(--header-muted); font-size: 13px; font-weight: 600; cursor: pointer;
}
.vtab:hover { color: var(--header-fg); }
.vtab[aria-selected="true"] { color: var(--header-fg); border-bottom-color: var(--blue-text); }
.vn {
  display: inline-flex; align-items: center; justify-content: center;
  min-width: 20px; height: 18px; padding: 0 6px; border-radius: 4px;
  background: rgb(255 255 255 / 0.12); color: var(--header-fg); font-size: 12px; font-weight: 600;
}
.vn.amber { background: var(--ochre); color: var(--ochre-ink); }
.ws-title-bar { display: none; align-items: center; gap: 10px; min-width: 0; flex: 1; }
:root[data-layout="workspace"] .ws-title-bar { display: flex; }

.tools { display: flex; align-items: center; gap: 6px; flex: none; }
.btn {
  display: inline-flex; align-items: center; justify-content: center; gap: 6px;
  height: 28px; padding: 0 10px; border-radius: 4px; cursor: pointer; white-space: nowrap;
  border: 1px solid var(--border-strong); background: var(--surface); color: var(--fg);
  font-size: 12px; line-height: 16px; font-weight: 600;
}
.btn:hover { background: var(--surface-hover); }
.top .btn { border-color: rgb(255 255 255 / 0.24); background: rgb(255 255 255 / 0.06); color: var(--header-fg); }
.top .btn:hover { background: rgb(255 255 255 / 0.14); }
:root[data-layout="workspace"] .top .btn { border-color: var(--border-strong); background: var(--surface); color: var(--fg); }
:root[data-layout="workspace"] .top .btn:hover { background: var(--surface-hover); }
.btn.primary, .top .btn.primary { background: var(--blue); border-color: var(--blue); color: var(--blue-ink); }
.btn.primary:hover, .top .btn.primary:hover { background: var(--blue-hover); border-color: var(--blue-hover); }
.btn.answer {
  height: 24px; padding: 0 10px; border-radius: 4px;
  background: var(--ochre); border: 1px solid var(--ochre); color: var(--ochre-ink); font-weight: 700;
}
.btn.answer:hover { background: var(--ochre-hover); border-color: var(--ochre-hover); }
.btn.answer-blk {
  height: 24px; padding: 0 10px; border-radius: 4px;
  background: #b82c25; border: 1px solid #c93830; color: #ffffff; font-weight: 700;
}
.btn.answer-blk:hover { background: #a0241e; border-color: #b82c25; }
:root[data-theme="light"] .btn.answer-blk {
  background: #b42318; border-color: #9e1f15; color: #ffffff;
}
.btn.quiet { height: 24px; padding: 0 8px; border-color: transparent; background: transparent; color: var(--fg-2); font-weight: 500; }
.btn.quiet:hover { color: var(--fg); background: var(--surface-hover); }
.btn.mini { height: 22px; padding: 0 8px; font-size: 12px; }
.btn.need-jump {
  height: 24px; padding: 0 8px; border-radius: 4px;
  background: var(--ochre-bg); border: 1px solid var(--ochre-bd); color: var(--ochre-text); font-weight: 700;
}

/* Telemetry & capacity strip */
.tele {
  display: flex; align-items: center; justify-content: space-between; gap: 12px;
  padding: 0 16px;
  background: var(--strip-bg);
  border-bottom: 1px solid var(--border);
  font-size: 12px; line-height: 16px;
}
:root[data-layout="workspace"] .tele { grid-column: 2; grid-row: 2; }
.tele-left { display: flex; align-items: center; gap: 12px; min-width: 0; overflow: hidden; }
.tele-right { display: flex; align-items: center; gap: 8px; flex: none; }
:root[data-layout="workspace"] .tele-right { display: none; }
.conn { display: inline-flex; align-items: center; gap: 6px; font-weight: 600; color: var(--fg); flex: none; }
.dot { width: 8px; height: 8px; border-radius: 50%; flex: none; }
.dot.live { background: var(--emerald); }
.tele-sep { color: var(--fg-3); }
.tele-slots { color: var(--fg); font-weight: 600; white-space: nowrap; }
.tele-wait { color: var(--fg-2); white-space: nowrap; }
.tele-wait strong { color: var(--fg); font-weight: 600; }
.search-in {
  height: 24px; width: 184px; padding: 0 8px; border-radius: 4px;
  border: 1px solid var(--border-strong); background: var(--bg); color: var(--fg); font-size: 12px;
}
.search-in::placeholder { color: var(--fg-3); }

/* Phone 1-tap section bar (hidden on desktop) */
.phone-bar { display: none; }

/* Main view container */
.main {
  grid-column: 1; grid-row: 3; min-height: 0; overflow: hidden;
  display: flex; flex-direction: column;
}
:root[data-layout="workspace"] .main { grid-column: 2; grid-row: 3; }

.view {
  display: none; flex-direction: column; gap: 5px;
  padding: 6px 14px 7px;
  height: 100%; min-height: 0; overflow: hidden;
}
.view.active { display: flex; }

/* Panes */
.pane {
  display: flex; flex-direction: column; min-height: 0;
  background: var(--surface); border: 1px solid var(--border); border-radius: 6px;
  overflow: hidden;
}
:root[data-layout="workspace"] .pane { border-radius: 8px; }
.ph {
  display: flex; align-items: center; justify-content: space-between; gap: 10px;
  min-height: 28px; padding: 3px 10px;
  background: var(--surface-2); border-bottom: 1px solid var(--border-subtle);
  flex: none;
}
.ph-left { display: flex; align-items: center; gap: 8px; min-width: 0; }
.ph-right { display: flex; align-items: center; gap: 8px; flex: none; }
.ph h2 { font-size: 13px; line-height: 18px; font-weight: 700; color: var(--fg); white-space: nowrap; }
.cnt { font-size: 12px; font-weight: 600; color: var(--fg-2); }
.cnt.amber { padding: 1px 6px; border-radius: 4px; background: var(--ochre); color: var(--ochre-ink); }
.scroll-body { flex: 1 1 auto; min-height: 0; overflow-y: auto; }

/* Needs you band */
.needs-band { display: flex; flex-direction: column; gap: 4px; flex: none; }
.needs-head {
  display: flex; align-items: center; justify-content: space-between; gap: 10px;
  min-height: 22px;
}
.needs-head-l { display: flex; align-items: center; gap: 8px; flex: none; }
.needs-head h2 { font-size: 13px; line-height: 18px; font-weight: 700; }
.bottleneck-bar {
  display: flex; align-items: center; gap: 6px; min-width: 0; flex: 0 1 auto;
  padding: 2px 8px; border-radius: 4px;
  background: var(--red-bg); border: 1px solid var(--red-bd);
  font-size: 11.5px; line-height: 16px; color: var(--fg);
}
.bottleneck-bar .btag { color: var(--red-text); font-weight: 700; white-space: nowrap; }
.bottleneck-bar .bchain { color: var(--fg); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

.cards { display: flex; flex-direction: column; gap: 3px; }
.card {
  display: flex; flex-direction: column; gap: 3px;
  padding: 4px 10px; border-radius: 6px;
  background: var(--ochre-bg); border: 1px solid var(--ochre-bd); border-left: 3px solid var(--ochre);
}
.card.k-blocker {
  background: var(--red-bg); border-color: var(--red-bd); border-left-color: var(--red);
}
.card-row {
  display: grid; grid-template-columns: minmax(0, 1fr) auto; align-items: center; gap: 10px;
}
.card-bn {
  display: flex; align-items: center; justify-content: space-between; gap: 8px;
  padding-top: 3px; border-top: 1px solid var(--red-bd);
  font-size: 11.5px; line-height: 15px; color: var(--fg);
}
.card-bn .btag { color: var(--red-text); font-weight: 700; white-space: nowrap; }
.card-bn .bchain { color: var(--fg); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; min-width: 0; flex: 1; }
.card-main { display: flex; align-items: center; gap: 7px; min-width: 0; }
.ckind {
  display: inline-flex; align-items: center; gap: 4px; flex: none; white-space: nowrap;
  padding: 1px 6px; border-radius: 4px; font-size: 11px; line-height: 15px; font-weight: 700;
  background: var(--surface); border: 1px solid var(--ochre-bd); color: var(--ochre-text);
}
.ckind svg { width: 11px; height: 11px; flex: none; }
.card.k-blocker .ckind { border-color: var(--red-bd); color: var(--red-text); }
.cid {
  display: inline-flex; align-items: center; flex: none;
  padding: 1px 6px; border-radius: 4px;
  background: var(--code-bg); color: var(--code-fg); font-family: var(--mono); font-size: 12px; font-weight: 600;
}
.cq { font-size: 13px; line-height: 18px; font-weight: 600; color: var(--fg); min-width: 0; }
.cimpact {
  flex: none; font-size: 11px; line-height: 15px; font-weight: 600;
  color: var(--red-text); white-space: nowrap;
}
.card-act { display: flex; align-items: center; gap: 6px; flex: none; }
.card-link { font-size: 12px; font-weight: 600; color: var(--blue-text); white-space: nowrap; }
.cage { font-size: 12px; color: var(--fg-2); min-width: 28px; text-align: right; }

/* Initiatives portfolio rollup */
.init-pane { flex: none; }
.slot-ledger { display: flex; align-items: center; gap: 8px; min-width: 0; }
.slot-bar {
  display: flex; width: 140px; height: 8px; border-radius: 4px; overflow: hidden;
  background: var(--slot-free); border: 1px solid var(--border); flex: none;
}
.slot-bar span { height: 100%; display: block; }
.slot-legend { font-size: 12px; color: var(--fg-2); white-space: nowrap; }
.slot-legend strong { color: var(--fg); font-weight: 600; }

.init-tbl { width: 100%; border-collapse: collapse; table-layout: fixed; }
.init-tbl th {
  padding: 2px 10px; text-align: left; font-size: 11px; line-height: 15px; font-weight: 600;
  color: var(--fg-3); border-bottom: 1px solid var(--border-subtle); background: var(--surface);
}
.init-tbl td {
  padding: 2px 10px; font-size: 12px; line-height: 16px; vertical-align: middle;
  border-bottom: 1px solid var(--border-subtle);
}
.init-tbl tbody tr:last-child td { border-bottom: 1px solid var(--border); }
.init-tbl tfoot tr td {
  border-bottom: 0; background: var(--surface-receded);
}
.init-tbl tbody tr:hover, .init-tbl tfoot tr:hover td { background: var(--surface-hover); }
.init-tbl tr.is-selected td { background: var(--blue-bg); }
.init-name { font-weight: 700; color: var(--fg); }
.init-meta { color: var(--fg-2); font-size: 11px; margin-left: 6px; }
.prog-cell { display: flex; align-items: center; gap: 8px; min-width: 0; }
.pbar {
  display: flex; width: 64px; height: 7px; border-radius: 3px; overflow: hidden;
  background: var(--code-bg); flex: none;
}
.pbar .seg-done { background: var(--emerald); }
.pbar .seg-run { background: var(--blue); }
.pbar .seg-blk { background: var(--red); }
.pbar .seg-need { background: var(--ochre); }
.pbar .seg-stall { background: var(--violet); }
.pbar .seg-wait { background: var(--border); }
.prog-txt { font-size: 12px; color: var(--fg-2); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.prog-txt strong { color: var(--fg); font-weight: 600; }

/* Status marks (shape + word + color, never color alone) */
.st {
  display: inline-flex; align-items: center; gap: 4px;
  font-size: 12px; line-height: 16px; font-weight: 600; white-space: nowrap;
}
.st svg { width: 11px; height: 11px; flex: none; }
.st.s-blocked { color: var(--red-text); }
.st.s-need { color: var(--ochre-text); }
.st.s-run { color: var(--fg); }
.st.s-adv { color: var(--emerald-text); }
.st.s-stall, .st.s-pause { color: var(--violet); }
.st.s-idle { color: var(--fg-2); font-weight: 500; }
.st.s-ready { color: var(--emerald-text); }
.st.s-review { color: var(--blue-text); }
.st.s-draft { color: var(--fg-2); font-weight: 500; }

/* Active work 2-column grid */
.work-grid {
  display: grid; grid-template-columns: minmax(0, 1.12fr) minmax(0, 1fr); gap: 10px;
  flex: 1 1 auto; min-height: 0;
}
:root[data-layout="workspace"] .work-grid {
  grid-template-columns: minmax(0, 1.06fr) minmax(0, 1fr);
}

/* Segmented controls */
.seg {
  display: inline-flex; border: 1px solid var(--border); border-radius: 4px; overflow: hidden;
  background: var(--bg);
}
.seg button {
  height: 22px; padding: 0 8px; border: 0; border-right: 1px solid var(--border-subtle);
  background: transparent; color: var(--fg-2); font-size: 11px; font-weight: 600; cursor: pointer;
}
.seg button:last-child { border-right: 0; }
.seg button[aria-pressed="true"] { background: var(--surface-hover); color: var(--fg); }

/* Grouped Ticket & PR Lists */
.grp { border-bottom: 1px solid var(--border-subtle); }
.grp:last-child { border-bottom: 0; }
.grp-hd {
  display: flex; align-items: center; justify-content: space-between; gap: 8px;
  width: 100%; min-height: 23px; padding: 2px 10px;
  border: 0; background: var(--surface-2); color: var(--fg);
  text-align: left; cursor: pointer; font-size: 12px; line-height: 16px;
}
.grp-hd:hover { background: var(--surface-hover); }
.grp-hd-l { display: flex; align-items: center; gap: 6px; min-width: 0; flex: 1; }
.grp-hd-r { display: flex; align-items: center; gap: 8px; flex: none; font-size: 11px; color: var(--fg-2); }
.chev { width: 12px; height: 12px; flex: none; color: var(--fg-2); transition: transform 120ms; }
.grp-hd[aria-expanded="false"] .chev { transform: rotate(-90deg); }
.grp-title { font-weight: 700; color: var(--fg); white-space: nowrap; }
.grp-sub { color: var(--fg-2); font-size: 11px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.grp-keys { font-family: var(--mono); font-size: 11px; color: var(--fg-2); }

.grp-rows { display: block; }
.grp-rows[hidden] { display: none; }

.trow {
  display: grid; grid-template-columns: minmax(0, 1fr) auto; align-items: center; gap: 8px;
  min-height: 23px; padding: 1.5px 10px;
  border-top: 1px solid var(--border-subtle);
  cursor: pointer;
}
.trow:hover { background: var(--surface-hover); }
.trow.is-watcher { background: var(--surface); border-left: 2px solid var(--blue-bd); }
.trow.is-child { padding-left: 22px; position: relative; }
.trow.is-child::before {
  content: ""; position: absolute; left: 13px; top: 0; bottom: 0; width: 1px; background: var(--border);
}
.trow.is-nested { padding-left: 34px; }
.trow.is-nested::before { left: 25px; }
.trow.is-receded { background: var(--surface-receded); min-height: 22px; padding-top: 1.5px; padding-bottom: 1.5px; }
.trow.is-receded .t-ttl { color: var(--fg-2); font-weight: 500; }
.trow.is-need { border-left: 3px solid var(--ochre); }
.trow.is-blocked { border-left: 3px solid var(--red); }

.subepic-bar {
  display: flex; align-items: center; gap: 6px;
  min-height: 19px; padding: 1px 10px 1px 22px;
  background: var(--surface-receded); border-top: 1px solid var(--border-subtle);
  font-size: 11px; line-height: 14px; color: var(--fg-2); position: relative;
}
.subepic-bar::before {
  content: ""; position: absolute; left: 13px; top: 0; bottom: 0; width: 1px; background: var(--border);
}
.subepic-bar strong { color: var(--fg); font-weight: 600; }

.t-main { display: flex; align-items: center; gap: 6px; min-width: 0; }
.t-key { font-family: var(--mono); font-size: 12px; font-weight: 600; color: var(--code-fg); flex: none; }
.t-ttl { font-size: 12.5px; line-height: 17px; font-weight: 600; color: var(--fg); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.t-chip {
  flex: none; padding: 0 5px; border-radius: 3px;
  background: var(--code-bg); color: var(--fg-2); font-family: var(--mono); font-size: 11px; line-height: 16px;
}
.t-side { display: flex; align-items: center; gap: 8px; flex: none; font-size: 12px; }
.t-pr { font-family: var(--mono); font-size: 11px; color: var(--fg-2); white-space: nowrap; }
.t-pr.fail { color: var(--red-text); font-weight: 600; }
.t-pr.ready { color: var(--emerald-text); font-weight: 600; }
.t-age { font-size: 11px; color: var(--fg-2); min-width: 34px; text-align: right; }
.t-jump {
  padding: 0 6px; height: 19px; border-radius: 3px; border: 1px solid var(--ochre-bd);
  background: var(--ochre-bg); color: var(--ochre-text); font-size: 11px; font-weight: 700; cursor: pointer;
}
.t-jump.blk { border-color: var(--red-bd); background: var(--red-bg); color: var(--red-text); }
.step-inline {
  display: inline-flex; align-items: center; gap: 4px; margin-left: 6px;
  font-size: 11px; color: var(--fg-2); flex: none;
}
.step-dot { width: 7px; height: 7px; border-radius: 50%; display: inline-block; }
.step-dot.done { background: var(--emerald); }
.step-dot.need { border: 2px solid var(--ochre); background: transparent; }
.step-dot.left { border: 1px dashed var(--border-strong); background: transparent; }
:root[data-layout="workspace"] .step-inline .step-dots { display: none; }
:root[data-layout="workspace"] .trow .t-pr-dispatch-only { display: none; }

.fold-quiet {
  display: flex; align-items: center; justify-content: space-between; gap: 8px;
  width: 100%; min-height: 21px; padding: 1.5px 10px 1.5px 22px;
  border: 0; border-top: 1px solid var(--border-subtle);
  background: var(--surface-receded); color: var(--fg-2); font-size: 11px; text-align: left; cursor: pointer;
}
.fold-quiet:hover { background: var(--surface-hover); color: var(--fg); }

/* PR rows */
.prow {
  display: grid; grid-template-columns: minmax(0, 1fr) auto; align-items: center; gap: 8px;
  min-height: 25px; padding: 2px 10px;
  border-top: 1px solid var(--border-subtle);
  cursor: pointer;
}
.prow:hover { background: var(--surface-hover); }
.p-main { display: flex; align-items: center; gap: 6px; min-width: 0; }
.p-num { font-family: var(--mono); font-size: 12px; font-weight: 700; color: var(--fg); flex: none; }
.p-ttl { font-size: 12.5px; font-weight: 600; color: var(--fg); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.p-parent { font-family: var(--mono); font-size: 11px; color: var(--fg-2); flex: none; }
.p-side { display: flex; align-items: center; gap: 8px; flex: none; }
.merged-footer {
  border-top: 1px solid var(--border); background: var(--surface-2); flex: none;
}

/* Queue & Graph view */
.qg-split { display: flex; flex-direction: column; gap: 6px; height: 100%; min-height: 0; }
.graph-pane { flex: 0 1 52%; min-height: 0; }
.queue-pane { flex: 1 1 48%; min-height: 0; }
.qg-split.is-expanded .graph-pane { flex: 1 1 67%; }
.qg-split.is-expanded .queue-pane { flex: 0 0 31%; }
.graph-canvas {
  position: relative; flex: 1 1 auto; min-height: 0; overflow: auto;
  padding: 10px 12px; background: var(--bg);
}
.g-summary-grid {
  display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 10px;
  position: relative; z-index: 2;
}
.g-summary-grid.is-compact {
  grid-template-columns: repeat(6, minmax(0, 1fr)); gap: 6px;
}
.g-group-node {
  display: flex; flex-direction: column; gap: 5px;
  padding: 9px 11px; border-radius: 6px;
  background: var(--surface); border: 1px solid var(--border);
  cursor: pointer; text-align: left;
}
.g-summary-grid.is-compact .g-group-node {
  padding: 5px 8px; gap: 2px;
}
.g-summary-grid.is-compact .g-gn-top { flex-wrap: wrap; gap: 2px 4px; }
.g-summary-grid.is-compact .st { font-size: 11px; }
.g-summary-grid.is-compact .g-gn-meta,
.g-summary-grid.is-compact .g-gn-edge { display: none; }
.g-summary-grid.is-compact .g-gn-title { font-size: 11.5px; }
.g-summary-grid.is-compact .g-gn-counts { font-size: 10.5px; }
.g-group-node:hover { border-color: var(--blue-text); }
.g-group-node.is-blocked { border-color: var(--red-bd); border-left: 3px solid var(--red); }
.g-group-node.is-stalled { border-color: var(--violet-bd); border-left: 3px solid var(--violet); }
.g-group-node.is-need { border-color: var(--ochre-bd); border-left: 3px solid var(--ochre); }
.g-group-node.is-dim { opacity: 0.45; }
.g-gn-top { display: flex; align-items: center; justify-content: space-between; gap: 6px; }
.g-gn-title { font-size: 13px; font-weight: 700; color: var(--fg); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.g-gn-meta { font-size: 11px; color: var(--fg-2); }
.g-gn-counts { font-size: 12px; color: var(--fg-2); }
.g-gn-counts strong { color: var(--fg); }
.g-edge-callout {
  display: flex; align-items: center; justify-content: space-between; gap: 10px;
  margin-bottom: 8px; padding: 5px 10px; border-radius: 6px;
  background: var(--red-bg); border: 1px solid var(--red-bd); font-size: 12px;
}
.g-expanded-wrap {
  margin-top: 8px; padding: 8px 10px; border-radius: 6px;
  background: var(--surface); border: 1px solid var(--blue-bd);
}
.g-exp-head { display: flex; align-items: center; justify-content: space-between; gap: 8px; margin-bottom: 6px; }
.g-dag-cols { display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 8px; }
.g-dag-col { display: flex; flex-direction: column; gap: 4px; }
.g-dag-col h4 { font-size: 11px; text-transform: uppercase; letter-spacing: 0.04em; color: var(--fg-3); margin: 0 0 1px; }
.gnode {
  padding: 4px 7px; border-radius: 5px;
  background: var(--surface-2); border: 1px solid var(--border);
  font-size: 11.5px; line-height: 15px; cursor: pointer;
}
.gnode.hot { background: var(--red-bg); border: 2px solid var(--red); }
.gnode.down { background: var(--blue-bg); border: 1.5px solid var(--blue); }
.gnode.down.cross { border-color: var(--red); background: var(--red-bg); }
.gnode.dim { opacity: 0.48; }
.gnode-id { font-family: var(--mono); font-size: 11px; font-weight: 700; color: var(--fg); }
.gnode-t { font-size: 12px; color: var(--fg); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.gnode-m { font-size: 11px; color: var(--fg-2); }

.q-cols { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); height: 100%; min-height: 0; }
.q-col { display: flex; flex-direction: column; min-height: 0; border-right: 1px solid var(--border-subtle); }
.q-col:last-child { border-right: 0; }
.q-col-h {
  display: flex; align-items: center; justify-content: space-between; padding: 4px 10px;
  background: var(--surface-2); border-bottom: 1px solid var(--border-subtle); font-size: 12px; font-weight: 700;
}
.q-row {
  display: flex; align-items: center; justify-content: space-between; gap: 8px;
  padding: 4px 10px; border-bottom: 1px solid var(--border-subtle); font-size: 12px;
}
.q-row-l { display: flex; align-items: center; gap: 6px; min-width: 0; }
.q-row-r { display: flex; align-items: center; gap: 6px; flex: none; font-size: 11px; color: var(--fg-2); }

/* New Issues view */
.ni-row {
  display: grid; grid-template-columns: minmax(0, 1fr) auto; align-items: center; gap: 10px;
  padding: 5px 12px; border-top: 1px solid var(--border-subtle);
}
.ni-row:hover { background: var(--surface-hover); }

/* Slide-over Initiative Focus / Ticket Inspector drawer (0 view switches) */
.backdrop {
  position: fixed; inset: 0; background: rgb(0 0 0 / 0.35); z-index: 25;
}
.drawer {
  position: fixed; top: 0; right: 0; bottom: 0; width: 540px; max-width: 100vw; z-index: 30;
  display: flex; flex-direction: column;
  background: var(--surface); border-left: 1px solid var(--border-strong);
}
.dr-top {
  display: flex; align-items: center; justify-content: space-between; gap: 8px;
  padding: 10px 14px; background: var(--surface-2); border-bottom: 1px solid var(--border);
}
.dr-crumb { display: flex; align-items: center; gap: 6px; font-size: 12px; color: var(--fg-2); min-width: 0; white-space: nowrap; overflow: hidden; }
.dr-crumb button { border: 0; background: none; color: var(--blue-text); font-weight: 600; cursor: pointer; padding: 0; white-space: nowrap; }
.dr-body { flex: 1 1 auto; overflow-y: auto; padding: 12px 14px; display: flex; flex-direction: column; gap: 12px; }
.dr-h { display: flex; flex-direction: column; gap: 4px; }
.dr-h h2 { font-size: 16px; line-height: 22px; font-weight: 700; color: var(--fg); }
.dr-meta-row { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; font-size: 12px; color: var(--fg-2); }
.dr-sec { display: flex; flex-direction: column; gap: 6px; padding-top: 8px; border-top: 1px solid var(--border-subtle); }
.dr-sec h3 { font-size: 12px; font-weight: 700; text-transform: uppercase; letter-spacing: 0.03em; color: var(--fg-2); }
.dr-box {
  padding: 8px 10px; border-radius: 6px;
  background: var(--red-bg); border: 1px solid var(--red-bd);
  display: flex; flex-direction: column; gap: 6px;
}
.dr-list { border: 1px solid var(--border-subtle); border-radius: 6px; overflow: hidden; }
.dr-item {
  display: flex; align-items: center; justify-content: space-between; gap: 8px;
  padding: 5px 10px; border-top: 1px solid var(--border-subtle); font-size: 12px;
}
.dr-item:first-child { border-top: 0; }
.dr-item.clickable { cursor: pointer; }
.dr-item.clickable:hover { background: var(--surface-hover); }
.dr-item.indent { padding-left: 22px; }
.dr-item.nested { padding-left: 34px; }

/* 390px Phone Responsive Layout */
@media (max-width: 720px) {
  .app, :root[data-layout="workspace"] .app {
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: 44px 44px 28px minmax(0, 1fr);
  }
  :root[data-layout="workspace"] .wnav { display: none; }
  :root[data-layout="workspace"] .top { grid-column: 1; grid-row: 1; }
  :root[data-layout="workspace"] .top .brand { display: inline-flex; }
  :root[data-layout="workspace"] .ws-title-bar { display: none; }
  .top { padding: 0 10px; }
  .views { display: none; }
  .top .hide-sm { display: none; }
  .phone-bar {
    display: flex; align-items: stretch; gap: 4px; grid-column: 1; grid-row: 2;
    padding: 0 8px; background: var(--surface); border-bottom: 1px solid var(--border);
  }
  .pbtab {
    flex: 1 1 0; min-height: 44px; display: inline-flex; align-items: center; justify-content: center; gap: 4px;
    border: 0; border-bottom: 2px solid transparent; background: transparent;
    color: var(--fg-2); font-size: 12px; font-weight: 600; cursor: pointer; white-space: nowrap;
  }
  .pbtab[aria-selected="true"] { color: var(--fg); border-bottom-color: var(--blue-text); }
  .tele, :root[data-layout="workspace"] .tele {
    grid-column: 1; grid-row: 3; padding: 0 10px; gap: 6px;
  }
  .tele-right { display: none; }
  .tele-wait { display: none; }
  .tele-sep-wait { display: none; }
  .main, :root[data-layout="workspace"] .main { grid-column: 1; grid-row: 4; overflow-y: auto; }
  .view { padding: 6px 10px 14px; overflow-y: auto; height: auto; gap: 6px; }
  .ph { flex-wrap: wrap; gap: 4px 8px; padding: 5px 10px; }
  .needs-head { flex-direction: row; align-items: center; gap: 8px; }
  .card { padding: 6px 8px; gap: 5px; }
  .card-row { grid-template-columns: minmax(0, 1fr); gap: 5px; }
  .card-bn { flex-wrap: wrap; gap: 4px; }
  .card-bn .bchain { white-space: normal; overflow: visible; text-overflow: clip; flex: 1 1 200px; }
  .card-main { flex-wrap: wrap; gap: 4px 6px; }
  .cq { white-space: normal; overflow: visible; text-overflow: clip; }
  .card-act { flex-wrap: wrap; gap: 5px; }
  .btn.answer, .btn.answer-blk { min-height: 30px; padding: 0 10px; }
  .work-grid { grid-template-columns: minmax(0, 1fr); }
  .grp-hd { flex-direction: column; align-items: flex-start; gap: 2px; padding: 5px 10px; }
  .grp-hd-l { flex-wrap: wrap; gap: 4px 6px; }
  .grp-hd-r { white-space: normal; }
  .trow, .prow {
    display: flex; flex-direction: column; align-items: stretch; gap: 3px;
    min-height: 0; padding: 6px 10px;
  }
  .trow.is-child { padding-left: 18px; }
  .trow.is-child::before { left: 10px; }
  .trow.is-nested { padding-left: 26px; }
  .trow.is-nested::before { left: 18px; }
  .t-main, .p-main { flex-wrap: wrap; gap: 4px 6px; }
  .t-ttl, .p-ttl { white-space: normal; overflow: visible; text-overflow: clip; flex: 1 1 180px; }
  .t-side, .p-side { flex-wrap: wrap; justify-content: flex-start; gap: 6px; }
  .t-age { min-width: 0; text-align: left; margin-left: auto; }
  .slot-bar, .slot-legend, .pbar, .init-meta { display: none; }
  .init-tbl { table-layout: fixed; }
  .init-tbl th, .init-tbl td { padding: 3px 6px; font-size: 11.5px; }
  .init-tbl th:nth-child(1), .init-tbl td:nth-child(1) { width: 38% !important; }
  .init-tbl th:nth-child(2), .init-tbl td:nth-child(2) { width: 32% !important; }
  .init-tbl th:nth-child(3), .init-tbl td:nth-child(3) { width: 30% !important; }
  .init-tbl th:nth-child(4), .init-tbl td:nth-child(4),
  .init-tbl th:nth-child(5), .init-tbl td:nth-child(5),
  .init-tbl th:nth-child(6), .init-tbl td:nth-child(6) { display: none; }
  .g-summary-grid, .g-summary-grid.is-compact, .g-dag-cols, .q-cols { grid-template-columns: minmax(0, 1fr); }
  /* Phone section tab filtering */
  .app[data-ptab="needs"] .init-pane,
  .app[data-ptab="needs"] .work-grid { display: none; }
  .app[data-ptab="initiatives"] .needs-band,
  .app[data-ptab="initiatives"] .work-grid { display: none; }
  .app[data-ptab="issues"] .needs-band,
  .app[data-ptab="issues"] .init-pane,
  .app[data-ptab="issues"] #p-prs { display: none; }
  .app[data-ptab="prs"] .needs-band,
  .app[data-ptab="prs"] .init-pane,
  .app[data-ptab="prs"] #p-tix { display: none; }
}
</style>
</head>
<body>
<nav class="skip" aria-label="Skip links">
  <a href="#p-dec">Skip to Needs you</a>
  <a href="#p-init">Skip to Initiatives</a>
  <a href="#p-tix">Skip to Issues in progress</a>
  <a href="#p-prs">Skip to PRs in progress</a>
</nav>
<div class="app" id="app" data-view="dispatch" data-ptab="overview">
  <nav class="wnav" id="wnav" aria-label="Board sections">
    <div class="wlogo">
      <span class="brand-mark" aria-hidden="true"><svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"><path d="M2 5h12M2 11h12M5 2v12"/><path d="M11 5v6" stroke="var(--blue-text)" stroke-width="2.2"/></svg></span>
      <span>t3 board</span>
    </div>
    <button class="wni" type="button" data-nav="dispatch" aria-current="page"><span>Overview</span><span class="wcnt num" id="wc-ov">13</span></button>
    <button class="wni" type="button" data-nav="needs"><span>Needs you</span><span class="wcnt amber num" id="wc-need">4</span></button>
    <button class="wni" type="button" data-nav="prs"><span>PRs</span><span class="wcnt num" id="wc-prs">10</span></button>
    <button class="wni" type="button" data-nav="issues"><span>New issues</span><span class="wcnt num" id="wc-ni">16</span></button>
    <button class="wni" type="button" data-nav="queue"><span>Queue &amp; Graph</span><span class="wcnt num" id="wc-q">13</span></button>
    <button class="wni" type="button" data-nav="activity"><span>Activity</span><span class="wcnt num">4</span></button>
  </nav>

  <header class="top">
    <div class="top-left">
      <span class="brand">
        <span class="brand-mark" aria-hidden="true"><svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"><path d="M2 5h12M2 11h12M5 2v12"/><path d="M11 5v6" stroke="var(--blue-text)" stroke-width="2.2"/></svg></span>
        <h1>t3 board</h1>
      </span>
      <nav class="views" role="tablist" aria-label="Board views" id="views">
        <button class="vtab" role="tab" type="button" data-view="dispatch" aria-selected="true"><span>Dispatch</span><span class="vn amber num">4</span></button>
        <button class="vtab" role="tab" type="button" data-view="issues" aria-selected="false"><span>New Issues</span><span class="vn num">16</span></button>
        <button class="vtab" role="tab" type="button" data-view="queue" aria-selected="false"><span>Queue &amp; Graph</span><span class="vn num">13</span></button>
        <button class="vtab" role="tab" type="button" data-view="activity" aria-selected="false"><span>Activity &amp; Settled</span><span class="vn num">4</span></button>
      </nav>
      <div class="ws-title-bar">
        <span class="cnt">Context: All</span>
        <input class="search-in" type="search" aria-label="Search tickets, cards and initiatives" placeholder="Search tickets, PRs, initiatives (/)">
      </div>
    </div>
    <div class="tools">
      <button class="btn need-jump" type="button" id="top-need-jump" hidden>Needs you 4</button>
      <button class="btn hide-sm" type="button" id="btn-ask">Ask</button>
      <button class="btn primary" type="button" id="btn-launch">+ Launch</button>
      <button class="btn hide-sm" type="button" id="btn-theme" title="Toggle theme (t)">Theme</button>
      <button class="btn hide-sm" type="button" id="btn-layout" title="Toggle layout">Layout</button>
    </div>
  </header>

  <nav class="phone-bar" role="tablist" aria-label="Phone sections" id="phone-bar">
    <button class="pbtab" role="tab" type="button" data-ptab="overview" aria-selected="true">All <span class="num">4</span></button>
    <button class="pbtab" role="tab" type="button" data-ptab="initiatives" aria-selected="false">Initiatives <span class="num">5</span></button>
    <button class="pbtab" role="tab" type="button" data-ptab="issues" aria-selected="false">Issues <span class="num">13</span></button>
    <button class="pbtab" role="tab" type="button" data-ptab="prs" aria-selected="false">PRs <span class="num">10</span></button>
    <button class="pbtab" role="tab" type="button" data-ptab="graph" aria-selected="false">Graph</button>
  </nav>

  <div class="tele" id="tele">
    <div class="tele-left">
      <span class="conn" id="conn"><span class="dot live" aria-hidden="true"></span><span>Live</span></span>
      <span class="tele-sep" aria-hidden="true">|</span>
      <span class="tele-slots num" id="t-slots">13/14 slots (1 free) · 6 running</span>
      <span class="tele-sep tele-sep-wait" aria-hidden="true">|</span>
      <span class="tele-wait num" id="t-wait">Waiting: <strong>4</strong> person · <strong>11</strong> dep · <strong>12</strong> slot</span>
    </div>
    <div class="tele-right">
      <span class="cnt">Context: All</span>
      <span class="cnt">Filter</span>
      <input class="search-in" id="filter-q" type="search" aria-label="Search tickets and initiatives" placeholder="Search (/)">
    </div>
  </div>

  <main class="main" id="main">
    <!-- DISPATCH / OVERVIEW -->
    <section class="view active" id="view-dispatch" aria-label="Dispatch overview">
      <section class="needs-band" id="p-dec" aria-labelledby="h-dec">
        <div class="needs-head">
          <div class="needs-head-l">
            <h2 id="h-dec">Needs you</h2>
            <span class="cnt amber num" id="dec-cnt">4</span>
          </div>
          <span class="cnt" style="font-weight:500">Ranked by urgency &amp; downstream holds</span>
        </div>
        <div class="cards" id="cards" role="list"></div>
      </section>

      <section class="pane init-pane" id="p-init" aria-labelledby="h-init">
        <div class="ph">
          <div class="ph-left">
            <h2 id="h-init">Initiatives</h2>
            <span class="cnt num">5 active (+2 standalone)</span>
          </div>
          <div class="ph-right">
            <div class="slot-ledger">
              <div class="slot-bar" id="slot-bar" aria-label="Slot allocation across 14 ticket slots"></div>
              <span class="slot-legend num" id="slot-legend"></span>
            </div>
            <button class="btn mini quiet" type="button" id="toggle-init" aria-expanded="true" aria-controls="init-body">Collapse</button>
          </div>
        </div>
        <div id="init-body">
          <table class="init-tbl" aria-label="Active initiatives rollup">
            <thead>
              <tr>
                <th style="width:22%">Initiative</th>
                <th style="width:12%">Health</th>
                <th style="width:33%">Progress &amp; live state</th>
                <th style="width:7%">Slots</th>
                <th style="width:23%">Attention / bottleneck</th>
                <th style="width:3%"></th>
              </tr>
            </thead>
            <tbody id="init-rows"></tbody>
            <tfoot id="init-foot"></tfoot>
          </table>
        </div>
      </section>

      <div class="work-grid">
        <section class="pane" id="p-tix" aria-labelledby="h-tix">
          <div class="ph">
            <div class="ph-left">
              <h2 id="h-tix">Issues in progress</h2>
              <span class="cnt num" id="tix-cnt">13</span>
            </div>
            <div class="ph-right">
              <div class="seg" role="group" aria-label="Group issues by" id="groupby-seg">
                <button type="button" data-gb="initiative" aria-pressed="true">Initiative</button>
                <button type="button" data-gb="state" aria-pressed="false">State</button>
                <button type="button" data-gb="repo" aria-pressed="false">Repo</button>
              </div>
              <button class="btn mini quiet" type="button" id="btn-expand-all">Expand all</button>
            </div>
          </div>
          <div class="scroll-body" id="open" role="list"></div>
        </section>

        <section class="pane" id="p-prs" aria-labelledby="h-prs">
          <div class="ph">
            <div class="ph-left">
              <h2 id="h-prs">PRs in progress</h2>
              <span class="cnt num" id="prs-cnt">10</span>
            </div>
            <div class="ph-right">
              <div class="seg" role="group" aria-label="PR filter" id="pr-seg">
                <button type="button" data-pr="active" aria-pressed="true">Active 10</button>
                <button type="button" data-pr="merged" aria-pressed="false">Merged 1</button>
                <button type="button" data-pr="all" aria-pressed="false">All 11</button>
              </div>
            </div>
          </div>
          <div class="scroll-body" id="prs" role="list"></div>
          <div class="merged-footer" id="p-merged"></div>
        </section>
      </div>
    </section>

    <!-- NEW ISSUES -->
    <section class="view" id="view-issues" aria-label="New issues triage">
      <section class="pane" style="flex:1 1 auto;min-height:0" id="p-new">
        <div class="ph">
          <div class="ph-left">
            <h2>New issues</h2>
            <span class="cnt num">16</span>
          </div>
          <div class="ph-right">
            <div class="seg" role="group" aria-label="Group new issues by" id="ni-gb-seg">
              <button type="button" data-nigb="repo" aria-pressed="true">Repository</button>
              <button type="button" data-nigb="thread" aria-pressed="false">Filing thread</button>
              <button type="button" data-nigb="newest" aria-pressed="false">Newest</button>
            </div>
          </div>
        </div>
        <div class="scroll-body" id="nis" role="list"></div>
      </section>
    </section>

    <!-- QUEUE & GRAPH -->
    <section class="view" id="view-queue" aria-label="Queue and dependency graph">
      <div class="qg-split">
        <section class="pane graph-pane" id="p-graph" aria-labelledby="h-graph">
          <div class="ph">
            <div class="ph-left">
              <h2 id="h-graph">Dependency graph</h2>
              <span class="cnt num">50 issues · 38 edges · 5 active initiatives</span>
            </div>
            <div class="ph-right">
              <div class="seg" role="group" aria-label="Graph zoom level" id="gz-seg">
                <button type="button" data-gz="grouped" aria-pressed="true">Grouped (6)</button>
                <button type="button" data-gz="expanded" aria-pressed="false">Expand Sync</button>
              </div>
              <button class="btn mini" type="button" id="btn-cp" aria-pressed="false">Critical path: widgets#103 (6 held)</button>
            </div>
          </div>
          <div class="graph-canvas" id="gscroll"></div>
        </section>

        <section class="pane queue-pane" id="p-flow" aria-labelledby="h-flow">
          <div class="ph">
            <div class="ph-left">
              <h2 id="h-flow">Flow queue</h2>
              <span class="cnt num">1 of 14 slots free · 13 ready (1 offered, 12 waiting for slot) · 11 blocked</span>
            </div>
            <div class="ph-right">
              <span class="cnt num">2 active runs (run-1: 4 slots, run-2: 2 slots)</span>
            </div>
          </div>
          <div class="q-cols">
            <div class="q-col">
              <div class="q-col-h"><span>Ready (13 · 1 offered, 12 wait for slot)</span><span class="cnt">Priority / due</span></div>
              <div class="scroll-body" id="flow-q"></div>
            </div>
            <div class="q-col">
              <div class="q-col-h"><span>Blocked by dependency (11)</span><span class="cnt">Held by</span></div>
              <div class="scroll-body" id="flow-b"></div>
            </div>
          </div>
        </section>
      </div>
    </section>

    <!-- ACTIVITY -->
    <section class="view" id="view-activity" aria-label="Activity and settled">
      <section class="pane" style="flex:1 1 auto;min-height:0">
        <div class="ph"><div class="ph-left"><h2>Activity &amp; Settled</h2><span class="cnt num">4 done · 6 settled</span></div></div>
        <div class="scroll-body" style="padding:12px;color:var(--fg-2)">Done tickets (atlas#5, ledger#50, widgets#109, widgets#106) and recent activity stream live here, preserving the existing Activity &amp; Settled surface.</div>
      </section>
    </section>
  </main>
</div>

<div class="backdrop" id="backdrop" hidden></div>
<aside class="drawer" id="drawer" role="dialog" aria-modal="true" aria-labelledby="dr-title" hidden>
  <div class="dr-top">
    <div class="dr-crumb" id="dr-crumb"></div>
    <div style="display:flex;align-items:center;gap:6px">
      <button class="btn need-jump" type="button" id="dr-need-jump">Needs you 4</button>
      <button class="btn mini" type="button" id="dr-close" aria-label="Close detail">Close (Esc)</button>
    </div>
  </div>
  <div class="dr-body" id="dr-body"></div>
</aside>

<div class="sr" id="live" aria-live="polite" aria-atomic="true"></div>

<script>
const DATA = __DATA_JSON__;

const ICONS = {
  blocked: '<svg viewBox="0 0 12 12" aria-hidden="true"><path d="M2.2 2.2l7.6 7.6M9.8 2.2l-7.6 7.6" stroke="currentColor" stroke-width="2" stroke-linecap="round"/></svg>',
  need: '<svg viewBox="0 0 12 12" aria-hidden="true"><path d="M6 1l5 5-5 5-5-5z" fill="currentColor"/></svg>',
  run: '<svg viewBox="0 0 12 12" aria-hidden="true"><circle cx="6" cy="6" r="4.5" fill="none" stroke="currentColor" stroke-width="1.5"/><path d="M6 1.5a4.5 4.5 0 0 1 0 9z" fill="currentColor"/></svg>',
  adv: '<svg viewBox="0 0 12 12" aria-hidden="true"><circle cx="6" cy="6" r="4.2" fill="currentColor"/></svg>',
  stall: '<svg viewBox="0 0 12 12" aria-hidden="true"><path d="M3.8 2.2v7.6M8.2 2.2v7.6" stroke="currentColor" stroke-width="2.1" stroke-linecap="round"/></svg>',
  idle: '<svg viewBox="0 0 12 12" aria-hidden="true"><circle cx="6" cy="6" r="4.3" fill="none" stroke="currentColor" stroke-width="1.5"/></svg>',
  ready: '<svg viewBox="0 0 12 12" aria-hidden="true"><path d="M2 6.4l2.7 2.8L10 3.2" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/></svg>',
  review: '<svg viewBox="0 0 12 12" aria-hidden="true"><circle cx="6" cy="6" r="4.5" fill="none" stroke="currentColor" stroke-width="1.5"/><path d="M6 3.2v3l2 1.2" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/></svg>',
  chev: '<svg class="chev" viewBox="0 0 12 12" aria-hidden="true"><path d="M2.5 4.2L6 7.8l3.5-3.6" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/></svg>'
};

const DEFAULT_EXPANDED_GROUPS = {
  sync_engine_v2: true,
  ledger_v2: true,
  offline_mode: false,
  ad_hoc: true,
  billing: false,
  milestone_v23: false
};

const ui = {
  view: "dispatch",
  layout: "dispatch",
  theme: "dark",
  groupBy: "initiative",
  prFilter: "active",
  niGroupBy: "repo",
  initCollapsed: false,
  expandedGroups: { ...DEFAULT_EXPANDED_GROUPS },
  expandedPrGroups: {
    sync_engine_v2: true,
    ledger_v2: true,
    billing: true,
    milestone_v23: false,
    ad_hoc: false,
    offline_mode: false
  },
  expandedStateGroups: {
    need: true,
    run: true,
    idle: false,
    pause: false
  },
  expandedQuietIdle: false,
  expandedMerged: false,
  graphMode: "grouped",
  criticalPath: false,
  drawer: null, // null | { kind: "initiative", id } | { kind: "ticket", label, fromInit }
  savedScroll: { open: 0, prs: 0 },
  savedFocus: null,
  savedFocusSelector: null,
  phoneTab: "overview"
};

function esc(s) {
  return String(s == null ? "" : s)
    .replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
}

function statusMark(state, text) {
  const map = {
    blocked: ["s-blocked", ICONS.blocked, text || "Blocked"],
    need: ["s-need", ICONS.need, text || "Needs you"],
    run: ["s-run", ICONS.run, text || "Running"],
    advancing: ["s-adv", ICONS.adv, text || "Advancing"],
    blocked_on_operator: ["s-blocked", ICONS.blocked, text || "Blocked on you"],
    stalled: ["s-stall", ICONS.stall, text || "Stalled 6h"],
    pause: ["s-pause", ICONS.stall, text || "Paused"],
    idle: ["s-idle", ICONS.idle, text || "Idle"],
    failing: ["s-blocked", ICONS.blocked, text || "Failing"],
    mergeGate: ["s-need", ICONS.need, text || "Merge gate"],
    ready: ["s-ready", ICONS.ready, text || "Ready"],
    review: ["s-review", ICONS.review, text || "In review"],
    checksPending: ["s-review", ICONS.review, text || "CI pending"],
    draft: ["s-draft", ICONS.idle, text || "Draft"],
    merged: ["s-ready", ICONS.ready, text || "Merged"]
  };
  const [cls, ic, lbl] = map[state] || ["s-idle", ICONS.idle, text || state];
  return `<span class="st ${cls}">${ic}<span>${esc(lbl)}</span></span>`;
}

function initById(id) { return DATA.initiatives.find(x => x.id === id); }
function ticketByLabel(lbl) { return DATA.tickets.find(x => x.label === lbl); }

function renderCards() {
  const bn = DATA.topBottleneck;
  const wrap = document.getElementById("cards");
  wrap.innerHTML = DATA.cards.map(c => {
    const isBlk = c.kind === "blocker";
    const opts = c.options.length
      ? c.options.map(o => `<button class="btn answer" type="button" aria-label="Reply ${esc(o)} on ${esc(c.label)}">${esc(o)}</button>`).join("")
      : `<button class="btn answer-blk" type="button" aria-label="Reply with decision on blocker ${esc(c.label)}">Reply with decision</button>`;
    const bnRow = isBlk && c.downstream.transitiveCount > 0
      ? `<div class="card-bn">
          <span class="btag">Top bottleneck:</span>
          <span class="bchain" id="bn-text">${esc(bn.label)} holds ${bn.directCount} direct (ledger#58 in Billing, widgets#104, widgets#105, widgets#107, widgets#151) · ${bn.transitiveCount} total (adds ${bn.viaOnly.join(", ")} via #105)</span>
          <button class="btn mini quiet" type="button" id="bn-trace" style="color:var(--red-text);font-weight:700">Inspect</button>
        </div>`
      : "";
    return `<article class="card ${isBlk ? "k-blocker" : ""}" role="listitem" tabindex="-1" data-card="${esc(c.id)}" data-label="${esc(c.label)}" data-init="${esc(c.initiativeId)}">
      <div class="card-row">
        <div class="card-main">
          <span class="ckind">${isBlk ? ICONS.blocked : ICONS.need}<span>${esc(c.kindLabel)}</span></span>
          <span class="cid" data-part="id">${esc(c.label)}</span>
          <span class="cq clip" title="${esc(c.headline)}">${esc(c.headline)}</span>
        </div>
        <div class="card-act">
          ${opts}
          <a class="card-link" href="#inspect-${esc(c.label)}" data-inspect-ticket="${esc(c.label)}">${esc(c.linkLabel)}</a>
          <span class="cage num">${esc(c.age)}</span>
          <button class="btn quiet" type="button" aria-label="Dismiss ${esc(c.label)}">Dismiss</button>
        </div>
      </div>
      ${bnRow}
    </article>`;
  }).join("");
  const bnBtn = document.getElementById("bn-trace");
  if (bnBtn) bnBtn.onclick = () => openTicketDrawer("widgets#103", "sync_engine_v2");
  wrap.querySelectorAll("[data-inspect-ticket]").forEach(el => {
    el.addEventListener("click", (e) => {
      e.preventDefault();
      const lbl = el.getAttribute("data-inspect-ticket");
      if (ticketByLabel(lbl)) openTicketDrawer(lbl, null);
    });
  });
}

function renderInitiatives() {
  const colors = {
    sync_engine_v2: "var(--slot-sync)",
    billing: "var(--slot-bill)",
    offline_mode: "var(--slot-off)",
    ledger_v2: "var(--slot-ledg)",
    milestone_v23: "var(--slot-ms)",
    ad_hoc: "var(--slot-adhoc)"
  };
  const cap = DATA.capacity.slotsCap;
  document.getElementById("slot-bar").innerHTML =
    DATA.initiatives.map(i => `<span style="width:${(i.slots / cap * 100).toFixed(2)}%;background:${colors[i.id]}" title="${esc(i.name)}: ${i.slots} slots"></span>`).join("") +
    `<span style="width:${(DATA.capacity.slotsFree / cap * 100).toFixed(2)}%;background:var(--slot-free)" title="1 free slot"></span>`;
  document.getElementById("slot-legend").innerHTML =
    `Slots <strong>13/14</strong> (1 free)`;

  const makeRow = (i) => {
    const isAdHoc = i.kind === "ad_hoc";
    const hKey = i.id === "ledger_v2" || i.id === "ad_hoc" ? "need" : i.health;
    let barHtml = "";
    if (!isAdHoc && i.total > 0) {
      const pct = n => (n / i.total * 100).toFixed(1);
      barHtml = `<span class="pbar" aria-hidden="true">` +
        (i.done ? `<span class="seg-done" style="width:${pct(i.done)}%"></span>` : "") +
        (i.running ? `<span class="seg-run" style="width:${pct(i.running)}%"></span>` : "") +
        (i.blocked ? `<span class="${i.id === "sync_engine_v2" ? "seg-blk" : "seg-need"}" style="width:${pct(i.blocked)}%"></span>` : "") +
        ((i.idle + i.paused) ? `<span class="seg-stall" style="width:${pct(i.idle + i.paused)}%"></span>` : "") +
        ((i.waiting + i.ready) ? `<span class="seg-wait" style="width:${pct(i.waiting + i.ready)}%"></span>` : "") +
        `</span>`;
    }
    let stateSplit = "";
    if (i.id === "sync_engine_v2") {
      stateSplit = `<strong>2/12 done</strong> · 3 running · 1 blocked · 6 waiting`;
    } else if (i.id === "billing") {
      stateSplit = `<strong>1/6 done</strong> · 2 running · 3 waiting`;
    } else if (i.id === "ledger_v2") {
      stateSplit = `<strong>Step 2/3</strong> · 1 merged · 1 needs you · 1 remaining`;
    } else if (i.id === "offline_mode") {
      stateSplit = `<strong>0/4 done</strong> · 1 idle · 1 paused · 2 waiting`;
    } else if (i.id === "milestone_v23") {
      stateSplit = `<strong>0/2 done</strong> · 1 running · 1 ready`;
    } else {
      stateSplit = `<strong>2 open</strong> · 1 needs you · 1 idle (5m)`;
    }
    const sel = ui.drawer && ui.drawer.kind === "initiative" && ui.drawer.id === i.id;
    const nameLabel = isAdHoc ? "Standalone" : i.name;
    const metaLabel = isAdHoc ? "non-initiative · 2 tickets" : i.meta;
    return `<tr class="${isAdHoc ? "is-adhoc" : ""} ${sel ? "is-selected" : ""}" data-init-row="${esc(i.id)}">
      <td class="clip"><span class="init-name">${esc(nameLabel)}</span><span class="init-meta">${esc(metaLabel)}</span></td>
      <td>${statusMark(hKey, i.healthLabel)}</td>
      <td><div class="prog-cell">${barHtml}<span class="prog-txt num">${stateSplit}</span></div></td>
      <td class="num"><strong>${i.slots}</strong>${i.id === "sync_engine_v2" ? ' <span style="color:var(--fg-2);font-size:11px">(4+w)</span>' : ""}</td>
      <td class="clip" title="${esc(i.attentionNote)}" style="color:${i.id === "sync_engine_v2" ? "var(--red-text)" : (i.id === "offline_mode" ? "var(--violet)" : "var(--fg-2)")};font-weight:${i.id === "sync_engine_v2" || i.id === "offline_mode" ? 600 : 400}">${esc(i.attentionNote)}</td>
      <td style="text-align:right"><button class="btn mini quiet" type="button" data-open-init="${esc(i.id)}" aria-label="Inspect ${esc(i.name)}" style="color:var(--fg-2);padding:0 5px">›</button></td>
    </tr>`;
  };

  const tbody = document.getElementById("init-rows");
  const tfoot = document.getElementById("init-foot");
  tbody.innerHTML = DATA.initiatives.filter(i => i.kind !== "ad_hoc").map(makeRow).join("");
  tfoot.innerHTML = DATA.initiatives.filter(i => i.kind === "ad_hoc").map(makeRow).join("");

  document.querySelectorAll("#p-init [data-open-init]").forEach(btn => {
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      openInitiativeDrawer(btn.getAttribute("data-open-init"));
    });
  });
  document.querySelectorAll("#p-init tr[data-init-row]").forEach(tr => {
    tr.style.cursor = "pointer";
    tr.addEventListener("click", () => openInitiativeDrawer(tr.getAttribute("data-init-row")));
  });
}

function renderTicketRow(t, opts = {}) {
  const isWatcher = t.isWatcher;
  const isChild = opts.child || false;
  const isNested = opts.nested || false;
  const isReceded = t.state === "idle" && !isWatcher || t.state === "pause" || t.initiativeId === "offline_mode";
  const st = isWatcher ? t.derivedState : t.state;
  const cls = [
    "trow",
    isWatcher ? "is-watcher" : "",
    isChild ? "is-child" : "",
    isNested ? "is-nested" : "",
    isReceded ? "is-receded" : "",
    !isWatcher && st === "need" ? "is-need" : "",
    !isWatcher && st === "blocked" ? "is-blocked" : ""
  ].filter(Boolean).join(" ");

  let parentChip = "";
  if (t.label === "widgets#111") {
    parentChip = `<span class="t-chip" data-part="parent">of widgets#110 → #100</span>`;
  } else if (t.parentLabel) {
    parentChip = `<span class="t-chip" data-part="parent">of ${esc(t.parentLabel)}</span>`;
  } else if (isWatcher) {
    parentChip = `<span class="t-chip">epic watcher · run-1</span>`;
  }

  let stepInline = "";
  if (t.progress) {
    stepInline = `<span class="step-inline num">Step ${t.progress.step}/${t.progress.of}</span>`;
  }

  let prBadge = "";
  const activePr = (t.prs || []).find(p => p.verdict !== "merged");
  if (activePr) {
    const pcls = activePr.verdict === "failing" ? "fail" : (activePr.verdict === "ready" ? "ready" : "");
    const vtxt = activePr.verdict === "checksPending" ? "CI" : (activePr.verdict === "mergeGate" ? "merge gate" : activePr.verdict);
    prBadge = `<span class="t-pr t-pr-dispatch-only ${pcls} num">PR #${activePr.number} ${esc(vtxt)}</span>`;
  }

  let statusOrJump = "";
  if (t.cardId) {
    const jcls = t.cardKind === "blocker" ? "blk" : "";
    const jtxt = t.cardKind === "blocker" ? `Blocked · ${t.cardId}` : `Needs you · ${t.cardId}`;
    statusOrJump = `<button class="t-jump ${jcls}" type="button" data-jump-card="${esc(t.cardId)}" aria-label="Jump to decision card ${esc(t.cardId)} for ${esc(t.label)}">${esc(jtxt)}</button>`;
  } else if (isWatcher) {
    statusOrJump = statusMark("blocked", "Blocked on you");
  } else if (t.initiativeId === "offline_mode") {
    statusOrJump = statusMark(t.state === "pause" ? "pause" : "idle", t.state === "pause" ? "Paused · 6h" : "Idle · 6h");
  } else {
    statusOrJump = statusMark(st);
  }

  return `<div class="${cls}" role="listitem" data-ticket="${esc(t.label)}" data-init="${esc(t.initiativeId)}">
    <div class="t-main">
      <span class="t-key" data-part="label">${esc(t.label)}</span>
      <span class="t-ttl" data-part="title" title="${esc(t.title)}">${esc(t.title)}</span>
      ${parentChip}
      ${stepInline}
    </div>
    <div class="t-side">
      ${t.state === "blocked" && t.downstream.transitiveCount > 0 ? `<span class="cimpact num">Holds ${t.downstream.directCount}/${t.downstream.transitiveCount}</span>` : ""}
      ${prBadge}
      ${statusOrJump}
      <span class="t-age num">${esc(t.age)}</span>
    </div>
  </div>`;
}

function allGroupsExpanded() {
  return Object.values(ui.expandedGroups).every(Boolean) && ui.expandedQuietIdle;
}

function syncExpandAllButton() {
  const btn = document.getElementById("btn-expand-all");
  if (btn) btn.textContent = allGroupsExpanded() ? "Fold healthy" : "Expand all";
}

function renderTickets() {
  syncExpandAllButton();
  const box = document.getElementById("open");
  let html = "";

  if (ui.groupBy === "initiative") {
    for (const init of DATA.initiatives) {
      const tix = init.openTickets.map(ticketByLabel).filter(Boolean);
      const exp = !!ui.expandedGroups[init.id];
      const counts = init.id === "sync_engine_v2"
        ? `5 tickets · 1 blocked · 3 run · 2/12 done`
        : init.id === "ledger_v2"
        ? `1 ticket · 1 needs you · Step 2/3`
        : init.id === "offline_mode"
        ? `2 tickets · Stalled 6h · 0/4 done`
        : init.id === "billing"
        ? `2 tickets · 2 running · 1/6 done`
        : init.id === "milestone_v23"
        ? `1 ticket · 1 running · 0/2 done · due Dec 5`
        : `2 tickets · 1 needs you · 1 idle`;
      const collapsedKeys = !exp
        ? (init.id === "offline_mode"
            ? `<span class="grp-keys">(gizmo#21 Idle 6h, gizmo#22 Paused 6h)</span>`
            : `<span class="grp-keys">(${tix.map(x => esc(x.label)).join(", ")})</span>`)
        : "";

      let bodyHtml = "";
      if (init.id === "sync_engine_v2") {
        const watcher = ticketByLabel("widgets#100");
        const directKids = ["widgets#103", "widgets#101", "widgets#102"].map(ticketByLabel).filter(Boolean);
        const nestedKid = ticketByLabel("widgets#111");
        bodyHtml =
          renderTicketRow(watcher, {}) +
          directKids.map(k => renderTicketRow(k, { child: true })).join("") +
          `<div class="subepic-bar" data-subepic="widgets#110"><span>└─ Sub-epic</span> <strong>widgets#110</strong> <span>Conflict resolution (of widgets#100)</span></div>` +
          renderTicketRow(nestedKid, { child: true, nested: true });
      } else if (init.id === "ad_hoc") {
        const active = ticketByLabel("atlas#9");
        const quiet = ticketByLabel("widgets#140");
        const qExp = ui.expandedQuietIdle;
        bodyHtml =
          renderTicketRow(active, {}) +
          `<button class="fold-quiet" type="button" id="toggle-quiet-idle" aria-expanded="${qExp ? "true" : "false"}">` +
          `<span>${qExp ? "▾" : "▸"} 1 idle · <span class="mono">widgets#140</span>: Crash when the export path has a trailing slash · PR #240 CI pending · 5m</span>` +
          `<span>${qExp ? "Fold" : "Show"}</span></button>` +
          `<div ${qExp ? "" : "hidden"}>${renderTicketRow(quiet, {})}</div>`;
      } else {
        bodyHtml = tix.map(t => renderTicketRow(t, { child: init.id === "offline_mode" })).join("");
      }

      html += `<div class="grp" data-group="${esc(init.id)}">
        <button class="grp-hd" type="button" data-toggle-grp="${esc(init.id)}" aria-expanded="${exp ? "true" : "false"}">
          <span class="grp-hd-l">
            ${ICONS.chev}
            <span class="grp-title">${esc(init.name)}</span>
            <span class="grp-sub">${esc(init.meta)}</span>
            ${collapsedKeys}
          </span>
          <span class="grp-hd-r num"><span>${esc(counts)}</span></span>
        </button>
        <div class="grp-rows" ${exp ? "" : "hidden"}>${bodyHtml}</div>
      </div>`;
    }
  } else if (ui.groupBy === "state") {
    const buckets = [
      { id: "need", title: "Needs you / Blocked", items: DATA.tickets.filter(t => t.state === "blocked" || t.state === "need") },
      { id: "run", title: "Running", items: DATA.tickets.filter(t => t.state === "run") },
      { id: "idle", title: "Idle", items: DATA.tickets.filter(t => t.state === "idle") },
      { id: "pause", title: "Paused", items: DATA.tickets.filter(t => t.state === "pause") }
    ];
    for (const b of buckets) {
      const exp = !!ui.expandedStateGroups[b.id];
      const keys = !exp ? `<span class="grp-keys">(${b.items.map(x => esc(x.label)).join(", ")})</span>` : "";
      html += `<div class="grp" data-group="state-${b.id}">
        <button class="grp-hd" type="button" data-toggle-sgrp="${b.id}" aria-expanded="${exp ? "true" : "false"}">
          <span class="grp-hd-l">${ICONS.chev}<span class="grp-title">${esc(b.title)}</span><span class="cnt num">${b.items.length}</span>${keys}</span>
          <span class="grp-hd-r">${exp ? "" : "Collapsed"}</span>
        </button>
        <div class="grp-rows" ${exp ? "" : "hidden"}>${b.items.map(t => renderTicketRow(t)).join("")}</div>
      </div>`;
    }
  } else {
    const repos = ["acme/widgets", "acme/ledger", "acme/gizmo", "acme/atlas"];
    for (const r of repos) {
      const items = DATA.tickets.filter(t => t.repo === r);
      html += `<div class="grp" data-group="repo-${esc(r)}">
        <button class="grp-hd" type="button" aria-expanded="true">
          <span class="grp-hd-l">${ICONS.chev}<span class="grp-title">${esc(r)}</span><span class="cnt num">${items.length}</span></span>
        </button>
        <div class="grp-rows">${items.map(t => renderTicketRow(t)).join("")}</div>
      </div>`;
    }
  }

  box.innerHTML = html;
  box.querySelectorAll("[data-toggle-grp]").forEach(b => {
    b.addEventListener("click", () => {
      const id = b.getAttribute("data-toggle-grp");
      ui.expandedGroups[id] = !ui.expandedGroups[id];
      renderTickets();
    });
  });
  box.querySelectorAll("[data-toggle-sgrp]").forEach(b => {
    b.addEventListener("click", () => {
      const id = b.getAttribute("data-toggle-sgrp");
      ui.expandedStateGroups[id] = !ui.expandedStateGroups[id];
      renderTickets();
    });
  });
  const qbtn = document.getElementById("toggle-quiet-idle");
  if (qbtn) {
    qbtn.addEventListener("click", () => {
      ui.expandedQuietIdle = !ui.expandedQuietIdle;
      renderTickets();
    });
  }
  box.querySelectorAll(".trow").forEach(r => {
    r.addEventListener("click", (e) => {
      if (e.target.closest("button")) return;
      openTicketDrawer(r.getAttribute("data-ticket"), null);
    });
  });
  box.querySelectorAll("[data-jump-card]").forEach(b => {
    b.addEventListener("click", (e) => {
      e.stopPropagation();
      const cid = b.getAttribute("data-jump-card");
      const card = document.querySelector(`.card[data-card="${cid}"]`);
      if (card) { card.scrollIntoView({ block: "nearest" }); card.focus?.(); }
    });
  });
}

function renderPrs() {
  const box = document.getElementById("prs");
  const list = ui.prFilter === "merged" ? DATA.mergedPrs : (ui.prFilter === "all" ? [...DATA.activePrs, ...DATA.mergedPrs] : DATA.activePrs);
  const byInit = {};
  for (const p of list) (byInit[p.initiativeId] ||= []).push(p);

  let html = "";
  for (const init of DATA.initiatives) {
    const items = byInit[init.id];
    if (!items || !items.length) continue;
    const exp = ui.prFilter !== "active" ? true : !!ui.expandedPrGroups[init.id];
    const summary = items.map(p => `PR #${p.number} (${p.ticketLabel})`).join(", ");
    html += `<div class="grp" data-pr-group="${esc(init.id)}">
      <button class="grp-hd" type="button" data-toggle-prgrp="${esc(init.id)}" aria-expanded="${exp ? "true" : "false"}">
        <span class="grp-hd-l">
          ${ICONS.chev}
          <span class="grp-title">${esc(init.name)}</span>
          <span class="cnt num">${items.length}</span>
          ${!exp ? `<span class="grp-sub">${esc(summary)}</span>` : ""}
        </span>
        <span class="grp-hd-r">${init.id === "sync_engine_v2" ? "1 failing · 1 ready" : (init.id === "ledger_v2" ? "merge gate" : (init.id === "billing" ? "1 ready · 1 CI" : ""))}</span>
      </button>
      <div class="grp-rows" ${exp ? "" : "hidden"}>
        ${items.map(p => `<div class="prow" role="listitem" data-pr="${p.number}" data-init="${esc(p.initiativeId)}" data-ticket="${esc(p.ticketLabel)}">
          <div class="p-main">
            <span class="p-num" data-part="pb">PR #${p.number}</span>
            <span class="p-ttl" title="${esc(p.title)}">${esc(p.title)}</span>
            <span class="p-parent" data-part="pp">${esc(p.ticketLabel)}${p.step ? " · " + esc(p.step) : ""}</span>
          </div>
          <div class="p-side">
            ${statusMark(p.verdict)}
            <span class="t-age num">${esc(p.age)}</span>
          </div>
        </div>`).join("")}
      </div>
    </div>`;
  }
  box.innerHTML = html;
  box.querySelectorAll("[data-toggle-prgrp]").forEach(b => {
    b.addEventListener("click", () => {
      const id = b.getAttribute("data-toggle-prgrp");
      ui.expandedPrGroups[id] = !ui.expandedPrGroups[id];
      renderPrs();
    });
  });
  box.querySelectorAll(".prow").forEach(r => {
    r.addEventListener("click", () => openTicketDrawer(r.getAttribute("data-ticket"), null));
  });

  const mf = document.getElementById("p-merged");
  const mexp = ui.expandedMerged;
  mf.innerHTML = `<button class="grp-hd" type="button" id="toggle-merged" aria-expanded="${mexp ? "true" : "false"}">
    <span class="grp-hd-l">${ICONS.chev}<span class="grp-title">Recently merged</span><span class="cnt num">1</span><span class="grp-sub">PR #41 · ledger#40 · Step 1/3</span></span>
    <span class="grp-hd-r">${mexp ? "Fold" : "Show"}</span>
  </button>
  <div ${mexp ? "" : "hidden"}>
    ${DATA.mergedPrs.map(p => `<div class="prow"><div class="p-main"><span class="p-num">PR #${p.number}</span><span class="p-ttl">${esc(p.title)}</span><span class="p-parent">${esc(p.ticketLabel)} · Step 1/3</span></div><div class="p-side">${statusMark("merged")}<span class="t-age num">${esc(p.age)}</span></div></div>`).join("")}
  </div>`;
  document.getElementById("toggle-merged").addEventListener("click", () => {
    ui.expandedMerged = !ui.expandedMerged;
    renderPrs();
  });
}

function renderNewIssues() {
  const box = document.getElementById("nis");
  let groups = [];
  if (ui.niGroupBy === "repo") {
    const order = ["acme/widgets", "acme/ledger", "acme/atlas", "acme/gizmo"];
    groups = order.map(r => ({
      id: r, title: r, items: DATA.newIssues.filter(x => x.repo === r)
    }));
  } else if (ui.niGroupBy === "thread") {
    const map = {};
    for (const ni of DATA.newIssues) (map[ni.threadTitle] ||= []).push(ni);
    groups = Object.entries(map).map(([k, v]) => ({ id: k, title: k, items: v }));
  } else {
    groups = [{ id: "all", title: "Newest filed", items: DATA.newIssues }];
  }
  box.innerHTML = groups.map(g => `<div class="grp">
    <div class="grp-hd"><span class="grp-hd-l">${ICONS.chev}<span class="grp-title">${esc(g.title)}</span><span class="cnt num">${g.items.length}</span></span></div>
    <div>${g.items.map(ni => `<div class="ni-row" role="listitem">
      <div class="t-main">
        <span class="t-key" data-part="label">${esc(ni.label)}</span>
        <span class="t-ttl">${esc(ni.title)}</span>
        <span class="grp-sub">from ${esc(ni.threadTitle)}</span>
      </div>
      <div class="t-side">
        <span class="t-age num">${esc(ni.age)}</span>
        <button class="btn mini" type="button">Launch</button>
        <button class="btn mini quiet" type="button">Dismiss</button>
      </div>
    </div>`).join("")}</div>
  </div>`).join("");
}

function renderQueueAndGraph() {
  const g = document.getElementById("gscroll");
  const cp = ui.criticalPath;
  const exp = ui.graphMode === "expanded";
  const split = document.querySelector(".qg-split");
  if (split) split.classList.toggle("is-expanded", exp);
  const bn = DATA.topBottleneck;

  const summaryCards = DATA.initiatives.map(i => {
    const isBlk = i.id === "sync_engine_v2";
    const isStall = i.id === "offline_mode";
    const isNeed = i.id === "ledger_v2" || i.id === "ad_hoc";
    const dim = cp && i.id !== "sync_engine_v2" && i.id !== "billing";
    const cls = [
      "g-group-node", "gnode-summary",
      isBlk ? "is-blocked" : "",
      isStall ? "is-stalled" : "",
      isNeed ? "is-need" : "",
      dim ? "is-dim" : ""
    ].filter(Boolean).join(" ");
    const edgeNote = i.id === "sync_engine_v2"
      ? `<div class="g-gn-edge" style="font-size:11px;color:var(--red-text);font-weight:600">→ Holds 1 cross-group edge to Billing (widgets#103 → ledger#58)</div>`
      : i.id === "billing"
      ? `<div class="g-gn-edge" style="font-size:11px;color:var(--red-text);font-weight:600">← Waiting on Sync engine v2 (widgets#103 blocks ledger#58)</div>`
      : `<div class="g-gn-edge" style="font-size:11px;color:var(--fg-2)">${esc(i.attentionNote)}</div>`;
    const slotWord = i.slots === 1 ? "slot" : "slots";
    return `<button class="${cls}" type="button" data-gnode-group="${esc(i.id)}" aria-expanded="${exp && isBlk ? "true" : "false"}">
      <div class="g-gn-top">
        <span class="g-gn-title">${esc(i.name)}</span>
        ${statusMark(i.id === "ledger_v2" || i.id === "ad_hoc" ? "need" : i.health, i.healthLabel)}
      </div>
      <div class="g-gn-meta">${esc(i.meta)} · ${i.graphNodeCount} graph nodes</div>
      <div class="g-gn-counts num"><strong>${esc(i.progressLabel)}</strong> · ${i.slots} ${slotWord} · ${i.running} run · ${i.waiting + i.ready} wait</div>
      ${edgeNote}
    </button>`;
  }).join("");

  let expandedSyncHtml = "";
  if (exp) {
    expandedSyncHtml = `<div class="g-expanded-wrap" id="g-sync-exp">
      <div class="g-exp-head">
        <div>
          <strong>Sync engine v2 expanded (run-1 · epic widgets#100 · 19 issues)</strong>
          <span class="cnt" style="margin-left:8px">${cp ? "Critical path highlighted: widgets#103 holds 5 direct + 1 transitive (6 total, incl. ledger#58 in Billing)" : "Click widgets#103 or toggle Critical path to trace downstream holds"}</span>
        </div>
        <button class="btn mini" type="button" id="btn-collapse-sync">Collapse group</button>
      </div>
      <div class="g-dag-cols">
        <div class="g-dag-col">
          <h4>Root &amp; Epic Watcher</h4>
          <div class="gnode ${cp ? "dim" : ""}" data-id="acme/widgets#100"><div class="gnode-id">widgets#100</div><div class="gnode-t">Sync engine v2</div><div class="gnode-m">Epic watcher · Blocked on you</div></div>
          <div class="gnode ${cp ? "dim" : ""}" data-id="acme/widgets#110"><div class="gnode-id">widgets#110</div><div class="gnode-t">Conflict resolution</div><div class="gnode-m">Nested sub-epic of #100</div></div>
          <div class="gnode ${cp ? "dim" : ""}" data-id="acme/widgets#111"><div class="gnode-id">widgets#111</div><div class="gnode-t">Detect concurrent edits</div><div class="gnode-m">Child of #110 · Running · PR #211 ready</div></div>
        </div>
        <div class="g-dag-col">
          <h4>Top Bottleneck &amp; Active</h4>
          <div class="gnode hot" data-id="acme/widgets#103"><div class="gnode-id">widgets#103 · TOP BOTTLENECK</div><div class="gnode-t">Migrate sync state to v2 schema</div><div class="gnode-m" style="color:var(--red-text);font-weight:600">Blocked · PR #203 failing · Holds 5 direct / 6 total</div></div>
          <div class="gnode ${cp ? "dim" : ""}" data-id="acme/widgets#101"><div class="gnode-id">widgets#101</div><div class="gnode-t">Add a sync cursor to change log</div><div class="gnode-m">Running · PR #201 review</div></div>
          <div class="gnode ${cp ? "dim" : ""}" data-id="acme/widgets#102"><div class="gnode-id">widgets#102</div><div class="gnode-t">Batch outbound sync writes</div><div class="gnode-m">Running · PR #202 draft</div></div>
        </div>
        <div class="g-dag-col">
          <h4>Direct Unlocks (5 held by #103)</h4>
          <div class="gnode down cross" data-id="acme/ledger#58"><div class="gnode-id">ledger#58 · CROSS-REPO (Billing)</div><div class="gnode-t">Billing: sync invoices to widgets</div><div class="gnode-m" style="color:var(--red-text)">Blocked by widgets#103 (run-2)</div></div>
          <div class="gnode down" data-id="acme/widgets#104"><div class="gnode-id">widgets#104</div><div class="gnode-t">Backfill cursors for tenants</div><div class="gnode-m">Blocked by widgets#103</div></div>
          <div class="gnode down" data-id="acme/widgets#105"><div class="gnode-id">widgets#105</div><div class="gnode-t">Drop the v1 sync tables</div><div class="gnode-m">Blocked by #103, #104 → holds #108</div></div>
          <div class="gnode down" data-id="acme/widgets#107"><div class="gnode-id">widgets#107</div><div class="gnode-t">Resume sync after a crash</div><div class="gnode-m">Blocked by widgets#103</div></div>
          <div class="gnode down" data-id="acme/widgets#151"><div class="gnode-id">widgets#151</div><div class="gnode-t">Add dry-run flag to migration</div><div class="gnode-m">Blocked by widgets#103</div></div>
        </div>
        <div class="g-dag-col">
          <h4>Transitive (+1) &amp; Nested Queue</h4>
          <div class="gnode down" data-id="acme/widgets#108"><div class="gnode-id">widgets#108 · 6th TRANSITIVE</div><div class="gnode-t">Sync settings page</div><div class="gnode-m">Blocked by widgets#105 (via #103)</div></div>
          <div class="gnode ${cp ? "dim" : ""}" data-id="acme/widgets#112"><div class="gnode-id">widgets#112</div><div class="gnode-t">Last-writer-wins merge policy</div><div class="gnode-m">Child of #110 · waits on #111</div></div>
          <div class="gnode ${cp ? "dim" : ""}" data-id="acme/widgets#114"><div class="gnode-id">widgets#114</div><div class="gnode-t">Show conflicts in activity log</div><div class="gnode-m">Child of #110 · waits on #112</div></div>
        </div>
      </div>
    </div>`;
  }

  g.innerHTML = `<div class="g-edge-callout">
    <span><strong style="color:var(--red-text)">Critical holding edge:</strong> <span class="mono">widgets#103</span> (Sync engine v2) blocks <strong>5 direct</strong> (${bn.directLabels.join(", ")}) and <strong>6 transitive</strong> (+widgets#108), crossing into <strong>Billing</strong> via <span class="mono">ledger#58</span>.</span>
    <span style="white-space:nowrap;color:var(--fg-2)">Action: reply on widgets#103 null-cursor decision</span>
  </div>
  <div class="g-summary-grid ${exp ? "is-compact" : ""}">${summaryCards}</div>
  ${expandedSyncHtml}`;

  g.querySelectorAll("[data-gnode-group]").forEach(btn => {
    btn.addEventListener("click", () => {
      const id = btn.getAttribute("data-gnode-group");
      if (id === "sync_engine_v2") {
        ui.graphMode = ui.graphMode === "expanded" ? "grouped" : "expanded";
        ui.criticalPath = ui.graphMode === "expanded";
        syncGraphControls();
        renderQueueAndGraph();
      } else {
        openInitiativeDrawer(id);
      }
    });
  });
  const colBtn = document.getElementById("btn-collapse-sync");
  if (colBtn) {
    colBtn.addEventListener("click", () => {
      ui.graphMode = "grouped";
      ui.criticalPath = false;
      syncGraphControls();
      renderQueueAndGraph();
    });
  }
  g.querySelectorAll(".gnode[data-id]").forEach(el => {
    el.addEventListener("click", () => {
      const lbl = el.getAttribute("data-id").split("/")[1];
      if (ticketByLabel(lbl)) openTicketDrawer(lbl, "sync_engine_v2");
    });
  });

  // Flow queue (Ready: NO redundant "ready" pills!)
  document.getElementById("flow-q").innerHTML = DATA.readyQueue.map(q => `<div class="q-row">
    <div class="q-row-l">
      <span class="cnt num" style="min-width:16px">${q.rank}</span>
      <span class="t-key">${esc(q.label)}</span>
      <span class="t-ttl">${esc(q.title)}</span>
    </div>
    <div class="q-row-r">
      ${q.offered ? `<span class="st s-need">Offered free slot (a5)</span>` : `<span>Waits for slot</span>`}
      ${q.priority ? `<span>priority: ${esc(q.priority)}</span>` : ""}
      ${q.milestone ? `<span>${esc(q.milestone)} (${esc(q.dueOn)})</span>` : ""}
    </div>
  </div>`).join("");

  document.getElementById("flow-b").innerHTML = DATA.blockedQueue.map(b => `<div class="q-row">
    <div class="q-row-l">
      <span class="t-key">${esc(b.label)}</span>
      <span class="t-ttl">${esc(b.title)}</span>
    </div>
    <div class="q-row-r">
      <span class="mono" style="color:${b.blockers.includes("widgets#103") ? "var(--red-text)" : "var(--fg-2)"};font-weight:${b.blockers.includes("widgets#103") ? 700 : 400}">by ${esc(b.blockers.join(", "))}</span>
    </div>
  </div>`).join("");
}

function syncGraphControls() {
  document.querySelectorAll("#gz-seg button").forEach(b => {
    b.setAttribute("aria-pressed", b.getAttribute("data-gz") === ui.graphMode ? "true" : "false");
  });
  const cpBtn = document.getElementById("btn-cp");
  cpBtn.setAttribute("aria-pressed", ui.criticalPath ? "true" : "false");
}

function focusSelectorOf(el) {
  if (!el || el === document.body) return null;
  if (el.id) return `#${CSS.escape(el.id)}`;
  const openInit = el.getAttribute("data-open-init");
  if (openInit) return `button[data-open-init="${CSS.escape(openInit)}"]`;
  const initRow = el.getAttribute("data-init-row");
  if (initRow) return `tr[data-init-row="${CSS.escape(initRow)}"]`;
  const tkt = el.getAttribute("data-ticket");
  if (tkt) return `#open .trow[data-ticket="${CSS.escape(tkt)}"]`;
  const pr = el.getAttribute("data-pr");
  if (pr) return `#prs .prow[data-pr="${CSS.escape(pr)}"]`;
  const gid = el.getAttribute("data-id");
  if (gid) return `.gnode[data-id="${CSS.escape(gid)}"]`;
  return null;
}

function captureDrawerReturnState() {
  const openEl = document.getElementById("open");
  const prsEl = document.getElementById("prs");
  ui.savedScroll.open = openEl ? openEl.scrollTop : 0;
  ui.savedScroll.prs = prsEl ? prsEl.scrollTop : 0;
  ui.savedFocus = document.activeElement && document.activeElement !== document.body ? document.activeElement : null;
  ui.savedFocusSelector = focusSelectorOf(ui.savedFocus);
}

function openInitiativeDrawer(initId) {
  if (!ui.drawer) captureDrawerReturnState();
  ui.drawer = { kind: "initiative", id: initId };
  renderDrawer();
  renderInitiatives();
}

function openTicketDrawer(label, fromInit) {
  if (!ui.drawer) captureDrawerReturnState();
  ui.drawer = { kind: "ticket", label, fromInit: fromInit || (ticketByLabel(label)?.initiativeId || null) };
  renderDrawer();
}

function closeDrawer() {
  ui.drawer = null;
  document.getElementById("drawer").hidden = true;
  document.getElementById("backdrop").hidden = true;
  document.getElementById("top-need-jump").hidden = true;
  renderInitiatives();
  const openEl = document.getElementById("open");
  const prsEl = document.getElementById("prs");
  if (openEl) openEl.scrollTop = ui.savedScroll.open;
  if (prsEl) prsEl.scrollTop = ui.savedScroll.prs;
  const focusTarget = (ui.savedFocus && ui.savedFocus.isConnected)
    ? ui.savedFocus
    : (ui.savedFocusSelector ? document.querySelector(ui.savedFocusSelector) : null);
  if (focusTarget && typeof focusTarget.focus === "function") focusTarget.focus();
  ui.savedFocus = null;
  ui.savedFocusSelector = null;
}

function renderDrawer() {
  const dr = document.getElementById("drawer");
  const bd = document.getElementById("backdrop");
  if (!ui.drawer) { dr.hidden = true; bd.hidden = true; return; }
  dr.hidden = false;
  bd.hidden = false;
  document.getElementById("top-need-jump").hidden = false;

  const crumb = document.getElementById("dr-crumb");
  const body = document.getElementById("dr-body");

  if (ui.drawer.kind === "initiative") {
    const i = initById(ui.drawer.id);
    const tix = i.openTickets.map(ticketByLabel).filter(Boolean);
    const prs = DATA.activePrs.filter(p => p.initiativeId === i.id);
    crumb.innerHTML = `<button type="button" id="dr-back-all">Initiatives</button><span>/</span><strong>${esc(i.name)}</strong>`;
    document.getElementById("dr-back-all").onclick = closeDrawer;

    let blockerSec = "";
    if (i.id === "sync_engine_v2") {
      const bn = DATA.topBottleneck;
      blockerSec = `<section class="dr-sec">
        <h3>Active Blocker &amp; Downstream Impact</h3>
        <div class="dr-box">
          <div style="display:flex;align-items:center;justify-content:space-between;gap:8px">
            <span><span class="cid">widgets#103</span> <strong>${esc(bn.action)}</strong></span>
            ${statusMark("failing", "PR #203 failing")}
          </div>
          <div style="font-size:12px;color:var(--fg)">
            <strong>Holds 5 direct:</strong> <span class="mono">${bn.directLabels.join(", ")}</span> (<strong>cross-repo Billing / run-2:</strong> <span class="mono">ledger#58</span>)<br>
            <strong>6 transitive total:</strong> adds <span class="mono">widgets#108</span> (via <span class="mono">widgets#105</span>)
          </div>
          <div style="display:flex;gap:8px">
            <button class="btn answer-blk" type="button" id="dr-open-103">Inspect widgets#103</button>
            <button class="btn mini" type="button" id="dr-trace-103">Trace on Graph</button>
          </div>
        </div>
      </section>`;
    }

    let ticketsHtml = "";
    if (i.id === "sync_engine_v2") {
      const watcher = ticketByLabel("widgets#100");
      const direct = ["widgets#103", "widgets#101", "widgets#102"].map(ticketByLabel);
      const nested = ticketByLabel("widgets#111");
      const row = (t, extraCls) => `<div class="dr-item clickable ${extraCls || ""}" data-dr-ticket="${esc(t.label)}">
        <span class="t-main"><span class="t-key">${esc(t.label)}</span><span class="t-ttl">${esc(t.title)}</span>${t.isWatcher ? '<span class="t-chip">epic watcher</span>' : ""}</span>
        <span class="t-side">${statusMark(t.isWatcher ? t.derivedState : t.state)}</span>
      </div>`;
      ticketsHtml = row(watcher) +
        direct.map(t => row(t, "indent")).join("") +
        `<div class="dr-item indent" style="background:var(--surface-receded);color:var(--fg-2)"><span>└─ Nested sub-epic <strong style="color:var(--fg)" class="mono">widgets#110</strong>: Conflict resolution (parent of <span class="mono">widgets#111</span>)</span></div>` +
        row(nested, "nested");
    } else {
      ticketsHtml = tix.map(t => `<div class="dr-item clickable" data-dr-ticket="${esc(t.label)}">
        <span class="t-main"><span class="t-key">${esc(t.label)}</span><span class="t-ttl">${esc(t.title)}</span></span>
        <span class="t-side">${statusMark(t.state)}<span class="t-age num">${esc(t.age)}</span></span>
      </div>`).join("");
    }

    body.innerHTML = `<div class="dr-h">
      <div class="dr-meta-row">
        <span class="cid">${esc(i.epicLabel)}</span>
        ${i.runId ? `<span class="t-chip">${esc(i.runId)}</span>` : ""}
        ${statusMark(i.id === "ledger_v2" || i.id === "ad_hoc" ? "need" : i.health, i.healthLabel)}
        <span class="num"><strong>${i.slots}</strong> slots (${esc(i.slotsDetail)})</span>
      </div>
      <h2 id="dr-title">${esc(i.name)}</h2>
      <div class="dr-meta-row num">
        <strong>${esc(i.progressLabel)}</strong> · ${i.running} running · ${i.blocked} blocked · ${i.waiting} waiting${i.id === "offline_mode" ? " · 1 idle (6h 11m) · 1 paused (6h 02m) · no open decision card" : ""}
      </div>
    </div>
    ${blockerSec}
    <section class="dr-sec">
      <h3>Open Tickets (${tix.length})</h3>
      <div class="dr-list">${ticketsHtml}</div>
    </section>
    <section class="dr-sec">
      <h3>Active PRs (${prs.length})</h3>
      <div class="dr-list">${prs.length ? prs.map(p => `<div class="dr-item">
        <span class="t-main"><span class="p-num">PR #${p.number}</span><span class="t-ttl">${esc(p.title)}</span><span class="p-parent">${esc(p.ticketLabel)}</span></span>
        <span class="t-side">${statusMark(p.verdict)}<span class="t-age num">${esc(p.age)}</span></span>
      </div>`).join("") : '<div class="dr-item" style="color:var(--fg-2)">No active PRs</div>'}</div>
    </section>
    ${i.runMembersWaiting.length || i.runMembersDone.length ? `<section class="dr-sec">
      <h3>Run Backlog &amp; Completed (not open tickets)</h3>
      <div class="dr-list">
        ${i.runMembersWaiting.length ? `<div class="dr-item"><span><strong>Waiting on dependencies (${i.runMembersWaiting.length}):</strong> <span class="mono">${i.runMembersWaiting.join(", ")}</span>${i.id === "sync_engine_v2" ? ' <span style="color:var(--fg-2)">(widgets#112, widgets#114 nested under widgets#110)</span>' : ""}</span></div>` : ""}
        ${i.runMembersDone.length ? `<div class="dr-item"><span><strong>Done (${i.runMembersDone.length}):</strong> <span class="mono">${i.runMembersDone.join(", ")}</span></span></div>` : ""}
      </div>
    </section>` : ""}`;

    const o103 = document.getElementById("dr-open-103");
    if (o103) o103.onclick = () => openTicketDrawer("widgets#103", "sync_engine_v2");
    const t103 = document.getElementById("dr-trace-103");
    if (t103) t103.onclick = () => { closeDrawer(); setView("queue"); ui.graphMode = "expanded"; ui.criticalPath = true; syncGraphControls(); renderQueueAndGraph(); };
    body.querySelectorAll("[data-dr-ticket]").forEach(el => {
      el.addEventListener("click", () => openTicketDrawer(el.getAttribute("data-dr-ticket"), i.id));
    });
  } else {
    const t = ticketByLabel(ui.drawer.label);
    const init = initById(t.initiativeId);
    crumb.innerHTML = `<button type="button" id="dr-back-all">Initiatives</button><span>/</span>` +
      `<button type="button" id="dr-back-init">${esc(init.name)}</button><span>/</span><strong>${esc(t.label)}</strong>`;
    document.getElementById("dr-back-all").onclick = closeDrawer;
    document.getElementById("dr-back-init").onclick = () => openInitiativeDrawer(init.id);

    const card = DATA.cards.find(c => c.label === t.label);
    const ds = t.downstream;
    body.innerHTML = `<div class="dr-h">
      <div class="dr-meta-row">
        <span class="cid">${esc(t.label)}</span>
        ${t.parentLabel ? `<span class="t-chip">of ${esc(t.parentLabel)}${t.label === "widgets#111" ? " → widgets#100" : ""}</span>` : ""}
        <span class="t-chip">Initiative: ${esc(init.name)}${init.runId ? " · flow run " + esc(init.runId) : ""}</span>
        <span>${esc(t.repo)}</span>
      </div>
      <h2 id="dr-title">${esc(t.title)}</h2>
      <div class="dr-meta-row">
        ${statusMark(t.isWatcher ? t.derivedState : t.state)}
        <span class="num">Updated ${esc(t.age)} ago</span>
        <button class="btn mini" type="button">Pause</button>
        <button class="btn mini" type="button">Open thread</button>
      </div>
    </div>
    ${card ? `<section class="dr-sec">
      <h3>Needs you (${esc(card.id)})</h3>
      <div class="dr-box">
        <div><strong>${esc(card.kindLabel)}:</strong> ${esc(card.headline)}</div>
        <div style="display:flex;gap:6px">
          ${card.options.length ? card.options.map(o => `<button class="btn answer" type="button">${esc(o)}</button>`).join("") : `<button class="btn answer-blk" type="button">Reply to blocker</button>`}
          <button class="btn mini" type="button" id="dr-jump-card">Go to card ${esc(card.id)}</button>
        </div>
      </div>
    </section>` : ""}
    ${ds.transitiveCount > 0 ? `<section class="dr-sec">
      <h3>Downstream Impact (${ds.directCount} direct · ${ds.transitiveCount} transitive)</h3>
      <div class="dr-list">
        ${ds.directLabels.map(dl => `<div class="dr-item">
          <span><span class="t-key">${esc(dl)}</span> ${dl === "ledger#58" ? '<span class="t-chip" style="color:var(--red-text)">cross-repo · acme/ledger · Billing (run-2)</span>' : ""}</span>
          <span style="color:var(--fg-2)">Direct unlock</span>
        </div>`).join("")}
        ${ds.viaOnly.map(vl => `<div class="dr-item">
          <span><span class="t-key">${esc(vl)}</span> <span class="t-chip">via widgets#105</span></span>
          <span style="color:var(--fg-2)">Transitive</span>
        </div>`).join("")}
      </div>
    </section>` : ""}
    <section class="dr-sec">
      <h3>Pull Requests &amp; Workers (${t.prs.length})</h3>
      <div class="dr-list">${t.prs.length ? t.prs.map(p => `<div class="dr-item">
        <span class="t-main"><span class="p-num">PR #${p.number}</span><span class="t-ttl">${esc(p.title)}</span></span>
        <span class="t-side">${statusMark(p.verdict)}<span class="t-age num">${esc(p.age)}</span></span>
      </div>`).join("") : '<div class="dr-item" style="color:var(--fg-2)">No worker PRs open</div>'}</div>
    </section>`;

    const jc = document.getElementById("dr-jump-card");
    if (jc) jc.onclick = () => jumpToNeedsYou(card.id);
  }
}

function jumpToNeedsYou(cardId) {
  if (ui.drawer) closeDrawer();
  setPhoneTab("overview");
  const dec = document.getElementById("p-dec");
  if (dec) dec.scrollIntoView({ block: "start" });
  const target = cardId
    ? document.querySelector(`.card[data-card="${cardId}"]`)
    : document.querySelector("#cards .card");
  if (target) {
    target.scrollIntoView({ block: "nearest" });
    target.focus();
  }
}

function setView(v) {
  ui.view = v;
  document.getElementById("app").setAttribute("data-view", v);
  document.querySelectorAll(".view").forEach(el => el.classList.toggle("active", el.id === `view-${v}`));
  document.querySelectorAll("#views .vtab").forEach(b => b.setAttribute("aria-selected", b.getAttribute("data-view") === v ? "true" : "false"));
  document.querySelectorAll("#wnav .wni").forEach(b => {
    const nav = b.getAttribute("data-nav");
    const cur = (v === "dispatch" && nav === "dispatch") || nav === v;
    if (cur) b.setAttribute("aria-current", "page"); else b.removeAttribute("aria-current");
  });
}

function setLayout(l) {
  ui.layout = l === "workspace" ? "workspace" : "dispatch";
  document.documentElement.setAttribute("data-layout", ui.layout);
}

function setTheme(t) {
  ui.theme = t === "light" ? "light" : "dark";
  document.documentElement.setAttribute("data-theme", ui.theme);
}

function setPhoneTab(pt) {
  ui.phoneTab = pt;
  if (pt === "graph") {
    setView("queue");
  } else {
    setView("dispatch");
    document.getElementById("app").setAttribute("data-ptab", pt);
  }
  document.querySelectorAll("#phone-bar .pbtab").forEach(b => {
    b.setAttribute("aria-selected", b.getAttribute("data-ptab") === pt ? "true" : "false");
  });
}

function wireEvents() {
  document.querySelectorAll("#views .vtab").forEach(b => b.addEventListener("click", () => setView(b.getAttribute("data-view"))));
  document.querySelectorAll("#wnav .wni").forEach(b => b.addEventListener("click", () => {
    const n = b.getAttribute("data-nav");
    if (n === "needs" || n === "prs") { setView("dispatch"); } else { setView(n); }
  }));
  document.querySelectorAll("#phone-bar .pbtab").forEach(b => b.addEventListener("click", () => setPhoneTab(b.getAttribute("data-ptab"))));
  document.getElementById("btn-theme").addEventListener("click", () => setTheme(ui.theme === "dark" ? "light" : "dark"));
  document.getElementById("btn-layout").addEventListener("click", () => setLayout(ui.layout === "dispatch" ? "workspace" : "dispatch"));
  document.getElementById("toggle-init").addEventListener("click", (e) => {
    ui.initCollapsed = !ui.initCollapsed;
    document.getElementById("init-body").hidden = ui.initCollapsed;
    e.currentTarget.setAttribute("aria-expanded", ui.initCollapsed ? "false" : "true");
    e.currentTarget.textContent = ui.initCollapsed ? "Expand" : "Collapse";
  });
  document.querySelectorAll("#groupby-seg button").forEach(b => b.addEventListener("click", () => {
    ui.groupBy = b.getAttribute("data-gb");
    document.querySelectorAll("#groupby-seg button").forEach(x => x.setAttribute("aria-pressed", x === b ? "true" : "false"));
    renderTickets();
  }));
  document.getElementById("btn-expand-all").addEventListener("click", () => {
    if (allGroupsExpanded()) {
      Object.assign(ui.expandedGroups, DEFAULT_EXPANDED_GROUPS);
      ui.expandedQuietIdle = false;
    } else {
      for (const k of Object.keys(ui.expandedGroups)) ui.expandedGroups[k] = true;
      ui.expandedQuietIdle = true;
    }
    renderTickets();
  });
  document.querySelectorAll("#pr-seg button").forEach(b => b.addEventListener("click", () => {
    ui.prFilter = b.getAttribute("data-pr");
    document.querySelectorAll("#pr-seg button").forEach(x => x.setAttribute("aria-pressed", x === b ? "true" : "false"));
    renderPrs();
  }));
  document.querySelectorAll("#ni-gb-seg button").forEach(b => b.addEventListener("click", () => {
    ui.niGroupBy = b.getAttribute("data-nigb");
    document.querySelectorAll("#ni-gb-seg button").forEach(x => x.setAttribute("aria-pressed", x === b ? "true" : "false"));
    renderNewIssues();
  }));
  document.querySelectorAll("#gz-seg button").forEach(b => b.addEventListener("click", () => {
    ui.graphMode = b.getAttribute("data-gz");
    syncGraphControls();
    renderQueueAndGraph();
  }));
  document.getElementById("btn-cp").addEventListener("click", () => {
    ui.criticalPath = !ui.criticalPath;
    if (ui.criticalPath) ui.graphMode = "expanded";
    syncGraphControls();
    renderQueueAndGraph();
  });
  document.getElementById("dr-close").addEventListener("click", closeDrawer);
  document.getElementById("backdrop").addEventListener("click", closeDrawer);
  document.getElementById("dr-need-jump").addEventListener("click", () => jumpToNeedsYou(null));
  document.getElementById("top-need-jump").addEventListener("click", () => jumpToNeedsYou(null));
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && ui.drawer) closeDrawer();
  });
}

function bootFromQuery() {
  const sp = new URLSearchParams(location.search);
  setLayout(sp.get("layout") || "dispatch");
  setTheme(sp.get("theme") || "dark");
  setView(sp.get("view") || "dispatch");
  if (sp.get("groupby")) {
    ui.groupBy = sp.get("groupby");
    document.querySelectorAll("#groupby-seg button").forEach(x => x.setAttribute("aria-pressed", x.getAttribute("data-gb") === ui.groupBy ? "true" : "false"));
  }
  if (sp.get("expand") === "all") {
    for (const k of Object.keys(ui.expandedGroups)) ui.expandedGroups[k] = true;
    ui.expandedQuietIdle = true;
  }
  if (sp.get("graph")) ui.graphMode = sp.get("graph");
  if (sp.get("cp") === "1") { ui.criticalPath = true; ui.graphMode = "expanded"; }
  if (sp.get("ptab")) setPhoneTab(sp.get("ptab"));

  renderCards();
  renderInitiatives();
  renderTickets();
  renderPrs();
  renderNewIssues();
  syncGraphControls();
  renderQueueAndGraph();
  wireEvents();

  if (sp.get("focus")) openInitiativeDrawer(sp.get("focus"));
  if (sp.get("ticket")) openTicketDrawer(sp.get("ticket"), sp.get("fromInit") || null);
}

bootFromQuery();
</script>
</body>
</html>
"""


def main() -> None:
    state = json.loads((CURRENT_DIR / "state.json").read_text(encoding="utf-8"))
    flow = json.loads((CURRENT_DIR / "flow.json").read_text(encoding="utf-8"))
    proj = build_projection(state, flow)
    data_json = json.dumps(proj, indent=None, separators=(",", ":")).replace("</", "<\\/")
    html = HTML_TEMPLATE.replace("__DATA_JSON__", data_json)
    OUT_HTML.write_text(html, encoding="utf-8")
    print(f"Wrote {OUT_HTML} ({len(html)} bytes)")


if __name__ == "__main__":
    main()
