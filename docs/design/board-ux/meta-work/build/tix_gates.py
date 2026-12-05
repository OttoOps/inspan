#!/usr/bin/env python3
"""Check the built board's report.json: grouped-list gates (C1-C5, the scrolled Issues in progress slices, U1, N1, G11, strict CSP), Needs you and #tele (M2, M3, the G1 floor), the Initiatives rollup (M1, M3, M4, C6), the semantic zoom drawer (Z1, Z3b), graph-first Queue & Graph (Z2), the 390 px phone gate (Z3) and the keyboard contract.

`tix_gates.py score-g1 <truth.json> <answer.json> [layout]` scores one G1 model reader's answer against a ground truth, as rubric G1 says."""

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


def pressed(m: dict[str, Any]) -> list[str] | None:
    if any(on not in ("true", "false") for _, on in m["groupBy"]):
        return None
    return [by for by, on in m["groupBy"] if on == "true"]


def jump_matches(j: dict[str, Any]) -> bool:
    words = (j.get("button") or "").split(" · ")
    return j.get("focusedCard") is True and len(words) == 2 and j.get("key") is not None \
        and words[1] == WHERE and j.get("thread") is not None and j.get("ticket") == j["thread"]


WHERE = "in Needs you"
CARDED = {"widgets#103", "atlas#9", "ledger#40"}
ATTENTION = {"widgets#103 blocked", "atlas#9 choice gate", "ledger#40 merge gate"}
CODE = re.compile(r"\b[a-z]\d+\b|\b\d+/\d+\b|(?<![\w/])#\d+\b")


def unexplained(text: str, *known: str) -> list[str]:
    for k in known:
        if k:
            text = text.replace(k, " ")
    return CODE.findall(text)


def repeat_gate(report: dict[str, Any], layout: str) -> dict[str, Any]:
    views = ("1440-light", "1440-dark", "1280-light")
    seen: dict[str, Any] = {}
    checks: dict[str, bool] = {}
    for v in views:
        still = report["stills"][f"{layout}-{v}"]
        words = {c["label"]: c["kind"] for c in still["needs"]["cards"]}
        rows = [r for r in still["rows"] if r["label"] in words and r["shown"]]
        att = [(r["name"], f) for r in still["init"]["rows"] for f in r["attention"].split(" · ") if f.split(" ")[0] in words]
        row_codes = {r["label"]: unexplained(r["seen"] or "", r["title"], r["label"], r["chip"], r["jump"]) for r in rows}
        att_codes = {f: unexplained(f, f.split(" ")[0]) for _, f in att}
        checks[v] = {r["label"] for r in rows} == CARDED \
            and all(r["jump"] == f"{words[r['label']]} · {WHERE}" for r in rows) \
            and not any(r["pillShown"] or r["holds"] or r["step"] or r["workers"] for r in rows) \
            and not any(row_codes.values()) and {f for _, f in att} == ATTENTION and not any(att_codes.values())
        seen[v] = {"rows": {r["label"]: [r["jump"], r["seen"]] for r in rows}, "rowCodes": row_codes, "attention": att, "attentionCodes": att_codes}
    return {"pass": all(checks.values()), "checks": checks, "seen": seen}


def layout_gates(report: dict[str, Any], layout: str) -> dict[str, Any]:
    light = report["stills"][f"{layout}-1440-light"]
    dark = report["stills"][f"{layout}-1440-dark"]
    p = report["probes"][layout]
    inits = [r["init"] for r in light["rows"]]
    chips = {r["label"]: r["chip"] for r in p["expanded"]["rows"] if r["chip"]}
    sync = [r for r in light["rows"] if r["init"] == "run:run-1"]
    folded = {g["id"]: g["expanded"] == "true" for g in p["folded"]["groups"]}
    fold_hid = [r["label"] for r in p["folded"]["rows"] if not folded.get(r["init"], False) and r["shown"]]
    fold_shown = sorted(r["label"] for r in p["folded"]["rows"] if r["shown"])
    modes = {k: pressed(p[k]) for k in ("initiative", "state", "repo", "expanded", "folded")}
    landing = {g["id"]: g["expanded"] == "true" for g in light["groups"]}
    blocked_rows = [r for r in light["rows"] if r["holds"]]
    card_rows = [r for r in light["rows"] if r["jump"]]
    blocked103 = next((r for r in card_rows if r["label"] == "widgets#103"), {})
    watcher = next((r for r in light["rows"] if r["label"] == "widgets#100"), {})
    one_mark = all(not (r["pillShown"] and r["jump"].startswith(r["pill"] + " · ")) for r in card_rows) \
        and (blocked103.get("jump") or "").startswith("Blocked · ") and blocked103.get("pillShown") is False \
        and (blocked103.get("mark") is not None) == (layout == "dispatch") \
        and watcher.get("pillShown") is True and (watcher.get("pill") or "").lower() == "blocked on you" \
        and watcher.get("mark") is None and watcher.get("jump") is None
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
            and pressed(light) == ["initiative"]
            and all(modes[k] == [k] for k in ("initiative", "state", "repo")),
            "rows": {k: len(p[k]["rows"]) for k in ("initiative", "state", "repo")},
            "modes": modes,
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
            and modes["expanded"] == modes["folded"] == ["initiative"]
            and not fold_hid
            and fold_shown == sorted(r["label"] for r in light["rows"] if r["shown"])
            and len(light["quiet"]) == 1
            and all("(" in g["text"] for g in light["groups"] if g["expanded"] == "false"),
            "order": [g["name"] for g in light["groups"]],
            "expandedOnLanding": sorted(k for k, v in landing.items() if v),
            "expandedAfterFold": sorted(k for k, v in folded.items() if v),
            "shownAfterFold": fold_shown,
            "shownInFoldedGroups": fold_hid,
            "headers": [g["text"] for g in light["groups"]],
            "quiet": light["quiet"],
        },
        "rows": {
            "pass": all(r["note"] is None for r in card_rows)
            and all(r["jump"].split(" · ")[0] in ("Blocked", "Choice gate", "Merge gate") for r in card_rows)
            and not blocked_rows
            and all(r["dots"] == 0 for r in light["rows"])
            and jump_matches(p["jump"])
            and one_mark,
            "oneMark": one_mark,
            "marks": {r["label"]: [r["mark"], r["jump"], r["pill"] if r["pillShown"] else None] for r in [watcher, *card_rows] if r},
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


CARD_ORDER = ["widgets#103", "atlas#9", "ledger#40", "ledger#45"]
ASKS = {
    "widgets#103": "Decide how the v2 migration treats tenants with null cursors",
    "atlas#9": 'Reply "streets" or "satellite" to pick the default basemap for new projects per the checklist',
    "ledger#40": 'Reply "merge" to merge PR #44 ready at head 9f03c5a',
    "ledger#45": "Launch ledger#45 next? (priority: high)",
}
CTX_LABEL = "atlas#9"
CTX_ASK = "per the checklist"
CTX_ITEMS = [
    "streets: vector tiles, labels stay sharp, fits the 2 MB first-load budget",
    "satellite: raster imagery, needs the imagery license, about 9 MB on first load",
    "either way, the style switcher stays",
]
CTX_SAID = "Before you pick, the checklist from the issue"
BOTTLENECK = [
    "widgets#103 holds 5 direct (ledger#58 in Billing, widgets#104, widgets#105, widgets#107, widgets#151)",
    "6 total (adds widgets#108 via #105)",
]
ACTIVE_USED, ACTIVE_CAP = 11, 13
OPEN_USED, OPEN_CAP = 12, 14
TELE = f"{ACTIVE_USED}/{ACTIVE_CAP} active (2 free) · {OPEN_USED}/{OPEN_CAP} open · 6 workers running"
WAIT = "Waiting: 4 person · 11 dep · 12 slot"


REVS = {"ledger#40": "Review PR #44"}
KEY = re.compile(r"(?<![\w#])((?:[\w.-]+)?#\d+)")
NAMED = re.compile(r"\b(?:PR|issue) #\d+")


def card_keys(c: dict[str, Any]) -> set[str]:
    own = c["label"]
    text = " ".join(t for t in [c["ask"], c["rev"], *(o["text"] for o in c["opts"])] if t)
    keys = {own}
    for k in KEY.findall(NAMED.sub("", text)):
        keys.add(own if k == own or own.endswith(k) else k)
    return keys


def read_card(c: dict[str, Any]) -> dict[str, bool]:
    lead = c["lead"]
    return {
        "oneKey": card_keys(c) == {c["label"]},
        "prNamed": REVS.get(c["label"], c["rev"]) == c["rev"] and not re.search(r"PR \d+/\d+|\(PR \d+ of \d+\)", c["ask"]),
        "replyLeads": lead["first"] == (c["opts"][0]["text"] if c["opts"] else c["cta"]) and lead["before"] and lead["row"],
        "oneLine": lead["lines"] == 1,
    }


def needs_gates(report: dict[str, Any], layout: str) -> dict[str, Any]:
    st = {v: report["stills"][f"{layout}-{v}"]["needs"] for v in ("1440-light", "1440-dark", "1280-light")}
    light = st["1440-light"]
    cards = light["cards"]
    first = cards[0] if cards else {}
    rest = cards[1:]
    insp = report["probes"][layout]["inspect"]
    m2 = {
        "order": [c["label"] for c in cards] == CARD_ORDER,
        "chain": first.get("bn") is not None and all(t in first["bn"] for t in BOTTLENECK),
        "inCard1Only": all(c["bn"] is None for c in rest),
        "inspect": first.get("inspect") == "Inspect" and insp["open"] and insp["label"] and insp["title"] == "Migrate sync state to the v2 schema" and insp["view"] == "dispatch"
        and not insp["back"]["open"] and insp["back"]["focus"] == "bnbtn",
        "authentic": all(ASKS.get(c["label"]) == c["ask"] for c in cards),
        "cta": first.get("cta") == "Reply with decision" and not first.get("reply") and not first.get("opts"),
        "optionCards": all(c["opts"] and c["cta"] is None and c["reply"] for c in rest),
        "equalWeight": all(len({o["look"] for o in c["opts"]}) == 1 for c in rest),
    }
    m3 = {
        v: s["teleShown"] and s["tele"] == TELE and s["wait"] == WAIT
        for v, s in st.items()
    }
    ph = report["phone"][layout]["landing"]
    vh = ph["viewport"][1]
    reads = {v: {f"{c['id']} {c['label']}": read_card(c) for c in s["cards"]} for v, s in st.items()}
    view = {v: len(s["cards"]) == 4 and all(c["full"] for c in s["cards"]) for v, s in st.items()}
    view["390-light"] = len(ph["cards"]) == 4 and all(c["full"] and c["bottom"] <= vh for c in ph["cards"]) and not ph["sideways"] and not ph["wide"]
    return {
        "M2": {"pass": all(m2.values()), "checks": m2, "cards": cards, "inspect": insp},
        "M3": {"pass": all(m3.values()), "checks": m3, "tele": {v: [s["tele"], s["wait"]] for v, s in st.items()}},
        "cardRead": {
            "pass": all(r and all(all(x.values()) for x in r.values()) for r in reads.values()),
            "checks": reads,
        },
        "cardsInView": {
            "pass": all(view.values()) and not any(report["stills"][f"{layout}-{v}"]["sideways"] for v in st),
            "checks": view,
            "full": {v: [c["full"] for c in s["cards"]] for v, s in st.items()},
        },
    }


G1_TRUTH = [
    {"ticket": "widgets#103", "replies": None},
    {"ticket": "atlas#9", "replies": ["streets", "satellite"]},
    {"ticket": "ledger#40", "replies": ["merge", "hold"]},
    {"ticket": "ledger#45", "replies": ["launch", "skip"]},
]
G1_DECIDE = "Reply with decision"


def g1_shows(c: dict[str, Any], t: dict[str, Any]) -> bool:
    if t["replies"] is None:
        return not c["opts"] and c["cta"] == G1_DECIDE
    return [o["text"] for o in c["opts"]] == t["replies"] and c["cta"] is None


def g1_gate(report: dict[str, Any], layout: str) -> dict[str, Any]:
    cards = report["stills"][f"{layout}-1440-dark"]["needs"]["cards"]
    shown = {c["label"]: c for c in cards}
    checks = {
        "tickets": [c["label"] for c in cards] == [t["ticket"] for t in G1_TRUTH],
        "keys": all(QUALIFIED.match(c["label"] or "") for c in cards),
        "replies": all(t["ticket"] in shown and g1_shows(shown[t["ticket"]], t) for t in G1_TRUTH),
        "inView": all(c["full"] for c in cards),
    }
    return {"pass": all(checks.values()), "checks": checks, "truth": G1_TRUTH}


G1_ID = re.compile(r"^\s*(?P<repo>[\w./-]+)?#(?P<num>\d+)\s*$")
G1_QUOTES = str.maketrans({"\u201c": '"', "\u201d": '"', "\u201e": '"', "\u00ab": '"', "\u00bb": '"'})
G1_GLUE = re.compile(r"^(?:[\s,/]|\bor\b|\band\b)*$")
G1_TARGET = re.compile(r"^\s*(?:(?P<repo>[\w.-]+/[\w.-]+)\s+)?(?P<kind>PR|pull request|issue)?\s*#(?P<num>\d+)\s*$", re.I)


def g1_number(said: str, ticket: str) -> bool:
    a, b = G1_ID.match(said), G1_ID.match(ticket)
    return bool(a and b and a["num"] == b["num"] and (a["repo"] is None or a["repo"].casefold() == (b["repo"] or "").casefold()))


def g1_named(said: str, truth: list[dict[str, Any]], visible: list[str]) -> set[str]:
    exact = {t["ticket"] for t in truth if said.strip().casefold() == t["ticket"].casefold()}
    if exact:
        return exact
    shown = {t["ticket"] for t in truth} | set(visible)
    hits = {x for x in shown if g1_number(said, x)}
    return hits & {t["ticket"] for t in truth} if len(hits) == 1 else set()


def g1_listed(text: str, wanted: set[str]) -> bool:
    rest = text
    for r in sorted(wanted, key=len, reverse=True):
        if r not in rest:
            return False
        rest = rest.replace(r, " ", 1)
    return bool(G1_GLUE.match(rest))


def g1_reply_ok(said: str, replies: list[str] | None) -> bool:
    if replies is None:
        return bool(said.strip())
    raw = said.strip().casefold()
    if raw in {r.casefold() for r in replies}:
        return True
    text = raw.translate(G1_QUOTES)
    wanted = {r.casefold().translate(G1_QUOTES) for r in replies}
    if text.strip('"').strip() in wanted:
        return True
    quoted = set(re.findall(r'"([^"]+)"', text))
    if quoted:
        return quoted <= wanted and (len(quoted) == 1 or quoted == wanted)
    return len(wanted) > 1 and g1_listed(text, wanted)


def g1_target(text: str) -> tuple[str | None, str | None, str] | None:
    m = G1_TARGET.match(text or "")
    if not m:
        return None
    kind = m["kind"].casefold() if m["kind"] else None
    return (m["repo"].casefold() if m["repo"] else None, "pr" if kind in ("pr", "pull request") else kind, m["num"])


def g1_target_ok(w: dict[str, Any], t: dict[str, Any], truth: list[dict[str, Any]]) -> bool:
    shared = sum(1 for x in truth if x["ticket"] == t["ticket"]) > 1
    if not shared or not t.get("target"):
        return True
    said, want = g1_target(w.get("target") or ""), g1_target(t["target"])
    if not said or not want or said[2] != want[2]:
        return False
    return all(s is None or v is None or s == v for s, v in zip(said[:2], want[:2]))


def g1_invalid(answer: Any) -> str | None:
    if not isinstance(answer, dict):
        return "answer is not a JSON object"
    if not isinstance(answer.get("waiting"), list) or not isinstance(answer.get("unsure"), list):
        return "answer needs a waiting list and an unsure list"
    if not all(isinstance(w, dict) and isinstance(w.get("ticket"), str) and isinstance(w.get("reply"), str) and isinstance(w.get("target", ""), str | None) for w in answer["waiting"]):
        return "each waiting entry needs a ticket and a reply, both strings"
    return None


def g1_match(edges: dict[int, list[int]]) -> dict[int, int]:
    owner: dict[int, int] = {}

    def take(a: int, seen: set[int]) -> bool:
        for t in edges[a]:
            if t in seen:
                continue
            seen.add(t)
            if t not in owner or take(owner[t], seen):
                owner[t] = a
                return True
        return False

    for a in edges:
        take(a, set())
    return {a: t for t, a in owner.items()}


def score_g1(answer: Any, truth: list[dict[str, Any]], visible: list[str] | None = None) -> dict[str, Any]:
    visible = visible or []
    bad = g1_invalid(answer)
    if bad:
        return {"exact": False, "invalid": bad}
    said = answer["waiting"]
    names = [g1_named(w["ticket"], truth, visible) for w in said]
    right = g1_match({a: [i for i, t in enumerate(truth) if t["ticket"] in names[a] and g1_target_ok(w, t, truth) and g1_reply_ok(w["reply"], t["replies"])] for a, w in enumerate(said)})
    rest = [a for a in range(len(said)) if a not in right]
    free = {i for i in range(len(truth)) if i not in right.values()}
    named = g1_match({a: [i for i in free if truth[i]["ticket"] in names[a]] for a in rest})
    wrong = [{"ticket": truth[i]["ticket"], "said": said[a]["reply"], "wanted": truth[i]["replies"]} for a, i in named.items()]
    extra = [said[a]["ticket"] for a in rest if a not in named]
    hit = set(right.values()) | set(named.values())
    missed = [t["ticket"] for i, t in enumerate(truth) if i not in hit]
    unsure = answer["unsure"]
    return {"exact": not (missed or extra or wrong or unsure), "missed": missed, "extra": extra, "wrongReply": wrong, "unsure": unsure}


def context_gate(report: dict[str, Any], layout: str) -> dict[str, Any]:
    ctx = report["context"][layout]
    if "missing" in ctx:
        return {"pass": False, "missing": ctx["missing"]}

    def shows(r: dict[str, Any]) -> bool:
        msg, thread = r["msg"] or "", r["thread"] or ""
        return (
            r["open"] and r["modal"] and r["title"] == CTX_LABEL and r["ask"] == r["cardAsk"] and CTX_ASK in r["ask"]
            and all(i in msg and i in thread for i in CTX_ITEMS) and CTX_SAID in thread and r["hash"] == "#dispatch" and r["view"] == "dispatch" and not r["drawer"]
            and r["inView"] and not r["sideways"] and r["focus"] == "cc-h"
        )

    def back(r: dict[str, Any], to: str) -> bool:
        return not r["open"] and r["view"] == "dispatch" and not r["drawer"] and r["focus"] == to

    checks = {
        "tap": shows(ctx["tap"]) and back(ctx["tapEsc"], ctx["tap"]["cardKey"]),
        "keyboard": shows(ctx["key"]) and back(ctx["keyEsc"], "fullbtn"),
        "dark": shows(ctx["dark"]),
        "phone": shows(ctx["phone"]) and back(ctx["phoneEsc"], ctx["phone"]["cardKey"]),
    }
    return {"pass": all(checks.values()), "checks": checks, "probe": ctx}


INIT_BODY = ["Sync engine v2", "Ledger v2", "Offline mode", "Billing", "Milestone v2.3"]
INIT_FOOT = ["Standalone"]
INIT_HEADS = ["Initiative", "Health", "Progress & live state", "Open tickets", "Slots", "Attention", "Inspect"]
OPEN_KEYS = {
    "run:run-1": ["widgets#100", "widgets#101", "widgets#102", "widgets#103", "widgets#111"],
    "track:ledger-v2": ["ledger#40"],
    "epic:acme/gizmo#20": ["gizmo#21", "gizmo#22"],
    "run:run-2": ["ledger#51", "ledger#52"],
    "milestone:v2.3": ["atlas#7"],
    "ad_hoc": ["atlas#9", "widgets#140"],
}
OFFER = "ledger#45"
INIT_HEALTH = ["Blocked on you", "Needs you", "Stalled 6h", "Advancing", "Advancing", "Needs you"]
INIT_SLOTS = ["4 +w", "1", "1", "2", "1", "2"]
LEDGER_PROGRESS = "Step 2/3 · 1 merged · 1 needs you · 1 to go · 1 ready"


def lead_int(text: str) -> int:
    m = re.match(r"\s*(\d+)", text)
    return int(m.group(1)) if m else -1


def full_keys(keys: list[str]) -> list[str]:
    out: list[str] = []
    for k in keys:
        out.append(out[-1].split("#")[0] + k if k.startswith("#") and out else k)
    return out


def open_ticket_gate(st: dict[str, Any]) -> dict[str, Any]:
    named = {v: {r["id"]: full_keys([k["key"] for k in r["open"]]) for r in s["rows"]} for v, s in st.items()}
    checks = {
        "named": all(n == OPEN_KEYS for n in named.values()),
        "inView": all(k["reach"] for s in st.values() for r in s["rows"] for k in r["open"]),
        "offerOut": not any(OFFER in " ".join([r["meta"], r["progress"], r["slots"], r["attention"], *[k["key"] for k in r["open"]]])
                            or "launch offer" in r["attention"] for s in st.values() for r in s["rows"]),
    }
    return {"pass": all(checks.values()), "checks": checks, "named": named["1440-light"]}


def scroll_gate(report: dict[str, Any], layout: str) -> dict[str, Any]:
    t = report["tixScroll"][layout]
    seen: dict[str, set[str]] = {}
    for view in [t["landing"], *t["slices"]]:
        for key, group, _ in view["keys"]:
            seen.setdefault(key, set()).add(group)
    want = {k: g for g, keys in OPEN_KEYS.items() for k in keys}
    last = t["slices"][-1] if t["slices"] else t["landing"]
    checks = {
        "everyKey": all(seen.get(k) == {g} for k, g in want.items()) and set(seen) == set(want),
        "bottom": last["top"] + last["height"] >= last["total"] - 1,
        "scrolls": [v["scrolls"] for v in t["slices"]] == list(range(1, len(t["slices"]) + 1)),
    }
    return {"pass": all(checks.values()), "checks": checks, "slices": len(t["slices"]),
            "seen": {k: sorted(v) for k, v in seen.items()}}


def init_gates(report: dict[str, Any], layout: str) -> dict[str, Any]:
    st = {v: report["stills"][f"{layout}-{v}"]["init"] for v in ("1440-light", "1440-dark", "1280-light")}
    light = st["1440-light"]
    p = report["probes"][layout]
    rows = light["rows"]
    body = [r["name"] for r in rows if not r["foot"]]
    foot = [r["name"] for r in rows if r["foot"]]
    sync = next((r for r in rows if r["name"] == "Sync engine v2"), {})
    off = next((r for r in rows if r["name"] == "Offline mode"), {})
    ledger = next((r for r in rows if r["name"] == "Ledger v2"), {})
    due = next((r for r in rows if r["name"] == "Milestone v2.3"), {})
    watcher = next((r for r in report["stills"][f"{layout}-1440-light"]["rows"] if r["label"] == "widgets#100"), {})
    slots = [lead_int(r["slots"]) for r in rows]
    m1 = {
        "between": all(s["shown"] and s["between"] for s in st.values()),
        "table": light["heads"] == INIT_HEADS and body == INIT_BODY and foot == INIT_FOOT and light["count"] == str(len(INIT_BODY)),
        "inView": all(len(s["rows"]) == 6 and s["rows"][0]["full"] and all(r["reach"] for r in s["rows"]) for s in st.values()),
        "health": [r["health"] for r in rows] == INIT_HEALTH and all(r["glyph"] for r in rows),
        "progress": all(t in sync.get("progress", "") for t in ("2/12 done", "3 running", "1 blocked", "6 waiting")) and "4 running" not in sync.get("progress", ""),
        "slots": sync.get("slots") == "4 +w" and sum(slots) == ACTIVE_USED,
        "ledger": ledger.get("progress") == LEDGER_PROGRESS,
        "due": due.get("progress", "").endswith(" · due 2026-12-05"),
        "watcher": watcher.get("note") == "2/12 done · 3 running · 1 blocked · 6 waiting" and watcher.get("noteWhole") is True,
        "unclipped1440": not any(r["clipped"] for r in rows) and all(r["nameWhole"] for r in rows),
        "collapse": light["fold"] == ["Collapse", "true", "init-body"] and light["body"]
        and p["initFolded"]["init"]["fold"][:2] == ["Expand", "false"] and not p["initFolded"]["init"]["body"]
        and p["initOpened"]["init"]["fold"][:2] == ["Collapse", "true"] and p["initOpened"]["init"]["body"],
        "fresh": light["fresh"] is None,
    }
    m3 = {
        "noGraphic": all(s["graphics"] == 0 for s in st.values()),
        "column": all(s["slotsHead"] == "Slots" and [r["slots"] for r in s["rows"]] == INIT_SLOTS for s in st.values())
        and sum(slots) == ACTIVE_USED,
        "whole": all(len(s["rows"]) == 6 and all(r["slotsReach"] for r in s["rows"]) for s in st.values()),
        "noRepeat": f"{ACTIVE_USED}/{ACTIVE_CAP}" not in light["header"],
    }
    cards = [c["label"] for c in report["stills"][f"{layout}-1440-light"]["needs"]["cards"]]
    m4 = {
        "shown": bool(off) and all(any(r["name"] == "Offline mode" and r["reach"] for r in s["rows"]) for s in st.values()),
        "health": off.get("health") == "Stalled 6h",
        "attention": off.get("attention") == "Silent 6h (gizmo#21/#22) · no card",
        "progress": "1 idle" in off.get("progress", "") and "1 paused" in off.get("progress", ""),
        "noCard": not any(c.startswith("gizmo#") for c in cards),
    }
    dark = st["1440-dark"]
    return {
        "M1": {"pass": all(m1.values()), "checks": m1, "rows": rows},
        "M3": {"pass": all(m3.values()), "checks": m3, "slots": [r["slots"] for r in rows], "header": light["header"]},
        "M4": {"pass": all(m4.values()), "checks": m4, "offlineMode": off},
        "C6": open_ticket_gate(st),
        "G11": {"pass": light["contrast"]["min"] >= 4.5 and dark["contrast"]["min"] >= 4.5, "light": light["contrast"], "dark": dark["contrast"]},
    }


ZOOM_DIRECT = ["ledger#58", "widgets#104", "widgets#105", "widgets#107", "widgets#151"]
ZOOM_DIRECT_IDS = ["acme/" + k for k in ZOOM_DIRECT]


def zoom_gates(report: dict[str, Any], layout: str) -> dict[str, Any]:
    z = report["zoom"][layout]
    before, l1, l2 = z["before"], z["init"], z["item"]
    view = before["view"]
    sync = ["Initiatives", "Sync engine v2"]

    def back_on(d: dict[str, Any], init: str) -> bool:
        f = d["focus"] or {}
        return not d["open"] and f.get("inspect") is True and f.get("init") == init

    down = {r[0].split("cross-repo")[0]: r[1] for r in l2["down"]}
    z1 = {
        "level1": l1["open"] and l1["view"] == view and l1["width"] == 540 and l1["dialog"] == ["dialog", "true"]
        and l1["title"] == "Sync engine v2" and l1["crumb"] == sync and l1["crumbCurrent"] == "Sync engine v2"
        and (l1["focus"] or {}).get("part") == "title" and before["label"] == "Inspect Sync engine v2" and before["text"] == "›",
        "mentionsRun": "run-1" in l1["text"] and "run-1" in (l1["head"] or "") + l1["text"],
        "progress": any(s.startswith("Run progress") for s in l1["sections"]) and "2/12 done" in l1["text"],
        "chain": l1["chain"] is not None and all(t in l1["chain"] for t in ("Holds 5 direct", "ledger#58 (cross-repo acme/ledger, in Billing (run-2))", "6 transitive total", "widgets#108 via widgets#105"))
        and l1["chainButtons"] == ["Inspect widgets#103", "Trace on Graph"],
        "tickets": len([t for t in l1["tix"] if not t.startswith("Nested sub-epic")]) == 5 and l1["tix"][0].startswith("widgets#100")
        and "epic watcher" in l1["tix"][0] and l1["tix"][0].endswith("Blocked on you") and "Nested sub-epic widgets#110: Conflict resolution" in l1["tix"],
        "prs": len(l1["prs"]) > 0 and all(p.startswith("PR #") for p in l1["prs"]),
        "backlog": any(b.startswith("Done (") for b in l1["backlog"]) or any(b.startswith("Waiting on dependencies (") for b in l1["backlog"]),
        "level2": l2["open"] and l2["view"] == view and l2["crumb"] == sync + ["widgets#103"] and l2["title"] == "Migrate sync state to the v2 schema",
        "downstream": l2["downN"] == "5 direct · 6 transitive" and [k for k, v in down.items() if v == "Direct unlock"] == ZOOM_DIRECT
        and down.get("widgets#108") == "Transitive via widgets#105" and "cross-repo" in l2["down"][0][0],
        "crumbBack": z["crumbBack"]["open"] and z["crumbBack"]["crumb"] == sync and z["crumbBack"]["title"] == "Sync engine v2",
        "modalKeys": (z["jKept"] or {}).get("inDrawer") is True,
        "restored": not z["closed"]["open"] and z["closed"]["view"] == view and before["open"] > 0
        and z["closed"]["scroll"]["open"] == before["open"] and z["closed"]["scroll"]["prs"] == before["prs"] and back_on(z["closed"], "run:run-1")
        and z["closed"]["topJump"] is None,
        "rowClick": z["row"]["open"] and z["row"]["title"] == "Offline mode",
        "crumbClose": back_on(z["crumbClose"], "epic:acme/gizmo#20"),
        "backdrop": back_on(z["backdrop"], "run:run-1"),
    }

    def jumped(d: dict[str, Any]) -> bool:
        return not d["open"] and d["view"] == "dispatch" and (d["focus"] or {}).get("firstCard") is True and len(d["cards"]) == 4 and all(d["cards"])

    z3b = {
        "buttons": l1["needJump"] == "Needs you 4" and l1["topJump"] == "Needs you 4" and l2["needJump"] == "Needs you 4",
        "fromLanding": jumped(z["jumpLanding"]),
        "fromCommandBar": jumped(z["jumpBar"]),
        "fromQueue": z["queueOpen"]["open"] and z["queueOpen"]["view"] == "queue" and jumped(z["jumpQueue"]),
        "fromPhone": z["phoneOpen"]["open"] and z["phoneOpen"]["needJump"] == "Needs you 4" and jumped(z["jumpPhone"]) and not z["jumpPhone"]["sideways"],
        "phoneKeys": z["phoneKey"]["open"] and z["phoneKey"]["title"] == "Sync engine v2" and back_on(z["phoneKeyBack"], "run:run-1"),
    }
    return {
        "Z1": {"pass": all(z1.values()), "checks": z1, "level1": {k: l1[k] for k in ("crumb", "sections", "chain", "tix", "prs", "backlog")},
               "level2": {k: l2[k] for k in ("crumb", "down", "downN")}, "before": before, "closed": z["closed"]["scroll"]},
        "Z3b": {"pass": all(z3b.values()), "checks": z3b},
    }


GRAPH_COLS = ["Root & epic watcher", "Top bottleneck & active", "Direct unlocks (5)", "Transitive (+1) & nested queue"]
HELD = {"acme/ledger#58", "acme/widgets#104", "acme/widgets#105", "acme/widgets#107", "acme/widgets#151", "acme/widgets#108"}


def share(d: dict[str, Any]) -> float:
    return d["split"]["graph"] / (d["split"]["graph"] + d["split"]["flow"])


def graph_gates(report: dict[str, Any], layout: str) -> dict[str, Any]:
    g = report["graph"][layout]
    a, a12, dark, x = g["arrive"], g["arrive1280"], g["arriveDark"], g["expanded"]
    summary = {b["id"]: b for b in a["summary"]}
    sync, billing = summary.get("run:run-1", {"lines": []}), summary.get("run:run-2", {"lines": []})
    nodes = sum(int(re.search(r"(\d+) graph nodes?", " ".join(b["lines"])).group(1)) for b in a["summary"] if re.search(r"(\d+) graph nodes?", " ".join(b["lines"])))
    exp = x["expanded"] or {"cols": [], "nodes": []}
    by = {n["id"]: n for n in exp["nodes"]}
    down = {n["id"] for n in exp["nodes"] if " down" in n["cls"]}
    hot = [n["id"] for n in exp["nodes"] if " hot" in n["cls"]]
    cross = [n["id"] for n in exp["nodes"] if " cross" in n["cls"]]
    dim = [n["id"] for n in exp["nodes"] if " dim" in n["cls"]]
    flow = a["flow"]
    z2 = {
        "arrival": a["view"] == "queue" and a["mode"] == "grouped" and a["graphFirst"] and a["segRole"] == "group"
        and [s[0] for s in a["seg"] if s[2] == "true"] == ["grouped"] and a["cp"] == "Critical path: widgets#103 (6 held)",
        "split": abs(share(a) - 0.52) <= 0.02 and a["split"]["flowBottom"] <= a["split"]["mainBottom"]
        and abs(share(x) - 0.67 / 0.98) <= 0.02 and x["split"]["flowBottom"] <= x["split"]["mainBottom"],
        "banner": a["banner"] is not None and a["banner"]["oneLine"] and a["banner"]["inView"]
        and a["banner"]["text"].startswith("Critical holding edge: widgets#103 (Sync engine v2) blocks 5 direct (")
        and "and 1 transitive (+widgets#108, 6 total), crossing into Billing via ledger#58." in a["banner"]["text"],
        "summaryInView": len(a["summary"]) >= 6 and sum(b["inView"] for b in a["summary"]) == len(a["summary"])
        and sum(b["inView"] for b in a12["summary"]) >= 6,
        "coverage": nodes == 50 and "50 issues · 38 edges" in a["header"],
        "summaryContent": sync["lines"][:3] == ["Sync engine v2Blocked on you", "run-1 · epic widgets#100 · 19 graph nodes", "2/12 done · 4 slots +w · 3 run · 6 wait"]
        and sync["lines"][3:] == ["→ Holds 1 cross-group edge to Billing (widgets#103 → ledger#58)"]
        and billing["lines"][3:] == ["← Waiting on Sync engine v2 (widgets#103 blocks ledger#58)"]
        and all(b["expanded"] == "false" for b in a["summary"]),
        "expanded": x["mode"] == "expanded" and x["compact"] and [c[0] for c in exp["cols"]] == GRAPH_COLS
        and set(exp["cols"][2][1]) == set(ZOOM_DIRECT_IDS) and exp["cols"][1][1][:1] == ["acme/widgets#103"]
        and "acme/widgets#108" in exp["cols"][3][1] and summary.get("run:run-1") is not None,
        "criticalPath": down == HELD and hot == ["acme/widgets#103"] and cross == ["acme/ledger#58"]
        and len(dim) == len(exp["nodes"]) - 7 and by.get("acme/ledger#58", {}).get("tag") == "· Cross-repo (Billing)",
        "inView": len(exp["nodes"]) >= 12 and all(n["inView"] for n in exp["nodes"]) and not x["pageScroll"],
        "inspector": g["inspect"]["drawer"]["open"] and g["inspect"]["view"] == "queue"
        and g["inspect"]["drawer"]["crumb"] == ["Initiatives", "Sync engine v2", "widgets#103"]
        and not g["inspectBack"]["drawer"]["open"] and (g["inspectBack"]["focus"] or {}).get("id") == "acme/widgets#103",
        "collapse": g["collapsed"]["mode"] == "grouped" and (g["collapsed"]["focus"] or {}).get("id") == "run:run-1"
        and g["critical"]["mode"] == "expanded" and (g["critical"]["focus"] or {}).get("id") == "acme/widgets#103",
        "trace": "Trace on Graph" in g["chain"] and g["trace"]["view"] == "queue" and g["trace"]["mode"] == "expanded"
        and not g["trace"]["drawer"]["open"] and (g["trace"]["focus"] or {}).get("id") == "acme/widgets#103",
        "flowQueue": "Ready13 · 1 offered, 12 wait for slot" in flow["ready"] and len(flow["rows"]) == 13 and all(r["pills"] == 0 for r in flow["rows"])
        and flow["rows"][0] == {"label": "ledger#45", "slot": "Offered free slot (a5)", "pills": 0}
        and all(r["slot"] == "Waits for slot" for r in flow["rows"][1:])
        and flow["blocked"].startswith("Blocked by dependency") and flow["blocked"].endswith("11")
        and sorted(r["label"] for r in flow["held"] if r["hot"]) == ["ledger#58", "widgets#104", "widgets#105", "widgets#107", "widgets#151"],
    }
    return {
        "Z2": {"pass": all(z2.values()), "checks": z2, "summary": [[b["id"], b["inView"], b["lines"]] for b in a["summary"]],
               "summaryInView1280": sum(b["inView"] for b in a12["summary"]), "split": [share(a), share(x)], "expanded": exp["cols"]},
        "U1": {"pass": all(not d["pageScroll"] and not d["sideways"] for d in (a, a12, dark, x, g["expand1280"])) and not g["phone"]["sideways"],
               "phoneSideways": g["phone"]["sideways"]},
        "N1": {"pass": a["slop"] == 0 and dark["slop"] == 0 and x["slop"] == 0},
        "G11": {"pass": a["contrast"]["min"] >= 4.5 and dark["contrast"]["min"] >= 4.5 and x["contrast"]["min"] >= 4.5,
                "light": a["contrast"], "dark": dark["contrast"], "expanded": x["contrast"]},
    }


PHONE_TABS = ["all", "initiatives", "issues", "prs", "graph"]
GROUP_WORD = {"initiative": "initiative", "state": "state", "repo": "repository"}
SKIPS = ["Skip to Needs you", "Skip to Initiatives", "Skip to Issues in progress", "Skip to PRs in progress"]


def phone_gates(report: dict[str, Any], layout: str) -> dict[str, Any]:
    ph = report["phone"][layout]
    land, iss, prs, ini = ph["landing"], ph["issues"], ph["prs"], ph["initiatives"]
    bar = land["bar"]
    tabs = [t["key"] for t in land["tabs"]]
    selected = lambda s: [t["key"] for t in s["tabs"] if t["selected"] == "true"]
    vh = land["viewport"][1]
    rows_ok = bool(iss["tixRows"]) and all(r["titleWhole"] and r.get("second") and r.get("ageRight") and r.get("ageBelow") for r in iss["tixRows"])
    prs_ok = bool(prs["prRows"]) and all(r.get("second") and r.get("ageRight") and r["statusOnLine2"] for r in prs["prRows"])
    checks = {
        "bar": bar is not None and bar["height"] == 44 and abs(bar["top"] - land["header"]["bottom"]) <= 1 and bar["role"] == "tablist"
        and all(k in tabs for k in PHONE_TABS) and [tabs.index(k) for k in PHONE_TABS] == sorted(tabs.index(k) for k in PHONE_TABS)
        and all(t["height"] >= 44 for t in land["tabs"]) and not land["viewTabs"] and not land["wnav"],
        "cardsAboveFold": len(land["cards"]) == 4 and all(c["bottom"] <= vh for c in land["cards"]),
        "tapTargets": bool(land["cardButtons"]) and all(30 <= h <= 36 for h in land["cardButtons"]),
        "oneTapIssues": iss["panes"] == {"dec": False, "init": False, "tix": True, "prs": False} and 0 <= iss["tixTop"] < vh // 3 and selected(iss) == ["issues"],
        "prsTab": prs["panes"] == {"dec": False, "init": False, "tix": False, "prs": True} and selected(prs) == ["prs"],
        "initiativesTab": ini["panes"] == {"dec": False, "init": True, "tix": False, "prs": False} and selected(ini) == ["initiatives"]
        and ini["init"]["heads"] == INIT_HEADS[:3] + INIT_HEADS[-1:] and ini["init"]["rows"] == 6 and not ini["init"]["clipped"] and 0 <= ini["init"]["top"] < vh // 3,
        "allTab": ph["all"]["panes"] == {"dec": True, "init": True, "tix": True, "prs": True} and selected(ph["all"]) == ["all"],
        "noSideways": not any(s["sideways"] or s["wide"] for s in (land, iss, prs, ini, ph["all"])),
        "stackedRows": rows_ok and prs_ok,
        "headersWrap": bool(iss["phTix"] and iss["phTix"]["titleAbove"] and prs["phPrs"] and prs["phPrs"]["titleAbove"]),
    }
    return {
        "Z3": {
            "pass": all(checks.values()),
            "checks": checks,
            "tabs": [t["text"] for t in land["tabs"]],
            "cardBottoms": [c["bottom"] for c in land["cards"]],
            "cardButtons": sorted(set(land["cardButtons"])),
            "issuesTop": iss["tixTop"],
            "wide": [s["wide"] for s in (land, iss, prs, ini)],
            "initiatives": ini["init"],
            "badRows": [r for r in iss["tixRows"] if not (r["titleWhole"] and r.get("second") and r.get("ageRight") and r.get("ageBelow"))]
            + [r for r in prs["prRows"] if not (r.get("second") and r.get("ageRight") and r["statusOnLine2"])],
        },
    }


def key_gates(report: dict[str, Any], layout: str) -> dict[str, Any]:
    k = report["keys"][layout]
    walk = k["jk"]["walk"]
    shown_skips = [s["text"] for s in k["skip"] if not s["hidden"]]
    init = next((s for s in k["skip"] if s["href"] == "#p-init"), None)
    dr = k["drawer"]
    lm = k["landmarks"]
    return {
        "skip": {
            "pass": shown_skips == SKIPS and init is not None and not init["hidden"] and init["target"]
            and all(s["target"] for s in k["skip"] if not s["hidden"])
            and k["skipFocus"]["text"] == SKIPS[0] and k["skipFocus"]["visible"]
            and k["skipTo"]["needs"]["list"] == "cards" and k["skipTo"]["init"]["key"] == "p-init"
            and k["skipTo"]["tix"]["list"] == "open" and k["skipTo"]["prs"]["list"] == "prs",
            "skip": k["skip"],
            "focus": k["skipFocus"],
            "lands": {n: f["list"] or f["key"] for n, f in k["skipTo"].items()},
        },
        "jk": {
            "pass": walk == k["jk"]["expected"] and any(w[0] == "head" for w in walk) and any(w[0] == "row" for w in walk)
            and [k["jk"]["back"]["kind"], k["jk"]["back"]["key"]] == walk[-2]
            and k["jk"]["outlines"] == ["solid 2px"],
            "walk": walk,
            "expected": k["jk"]["expected"],
            "outlines": k["jk"]["outlines"],
        },
        "toggle": {
            "pass": k["toggle"]["head"]["kind"] == "head" and k["toggle"]["head"]["expanded"] == "true"
            and k["toggle"]["folded"]["kind"] == "head" and k["toggle"]["folded"]["expanded"] == "false"
            and k["toggle"]["unfolded"]["expanded"] == "true" and k["toggle"]["folded"]["key"] == k["toggle"]["head"]["key"]
            and k["toggle"]["said"].endswith("collapsed."),
            "toggle": k["toggle"],
        },
        "drawer": {
            "pass": dr["row"]["kind"] == "row" and dr["opened"]["open"] and dr["opened"]["focus"] == "dr-title"
            and dr["openSaid"].startswith("Details opened")
            and not dr["closed"]["open"] and [dr["closed"]["kind"], dr["closed"]["key"]] == [dr["row"]["kind"], dr["row"]["key"]]
            and dr["closed"]["scroll"] == dr["scroll0"] and dr["spaceOpen"] and [dr["afterSpace"]["kind"], dr["afterSpace"]["key"]] == [dr["row"]["kind"], dr["row"]["key"]],
            "drawer": dr,
        },
        "groupBy": {
            "pass": all(v["pressed"] == [by] and v["said"] == f"Issues in progress grouped by {GROUP_WORD[by]}." for by, v in k["groupBy"].items()),
            "groupBy": k["groupBy"],
        },
        "shortcuts": {
            "pass": k["search"]["search"]["key"] == "filter-q" and k["search"]["typed"] == {"focus": "filter-q", "value": "j"}
            and k["views"] == {"2": "issues", "3": "queue", "4": "activity", "1": "dispatch"}
            and {t for t, _ in k["theme"]} == {"light", "dark"} and len({said for _, said in k["theme"]}) == 3
            and all(said.startswith("Theme: ") for _, said in k["theme"]),
            "search": k["search"],
            "views": k["views"],
            "theme": k["theme"],
        },
        "rescue": {"pass": k["rescue"]["before"] and k["rescue"]["hidden"] and k["rescue"]["focus"] == ["head", "run:run-1"], "rescue": k["rescue"]},
        "a11y": {
            "pass": k["motion"]["reduce"] == "0s" and k["motion"]["normal"] != "0s" and k["glyphs"]["marks"] > 0 and not k["glyphs"]["bare"]
            and lm["header"] and lm["views"] == ["NAV", "tablist", "Board views"] and lm["wnav"][:2] == ["NAV", "Board sections"] and lm["wnav"][2] == ["page"]
            and lm["main"] == "MAIN" and lm["drawer"] == ["ASIDE", "dialog", "true", "dr-title"] and lm["live"] == ["polite", "true"]
            and lm["heads"] and all(r == "group" and p for r, p in lm["segs"]),
            "motion": k["motion"],
            "glyphs": k["glyphs"],
            "landmarks": lm,
        },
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


def g1_truth_list(raw: Any, layout: str | None) -> tuple[list[dict[str, Any]], list[str]]:
    visible: list[str] = []
    if isinstance(raw, dict):
        if layout is None:
            raise SystemExit("this truth file holds several layouts; name one")
        raw = raw.get("layouts", raw)[layout]
        if isinstance(raw, dict):
            visible = raw.get("visible") or []
            raw = raw["waiting"]
    truth = [{"ticket": t["ticket"], "replies": t["replies"] if "replies" in t else (t.get("options") or None), "target": t.get("target")} for t in raw]
    tickets = [t["ticket"] for t in truth]
    if any(tickets.count(t["ticket"]) > 1 and not t["target"] for t in truth):
        raise SystemExit("two asks share a ticket; give each a target, such as PR #63")
    return truth, visible


def score_main(truth_path: str, answer_path: str, layout: str | None) -> None:
    truth, visible = g1_truth_list(json.loads(Path(truth_path).read_text(encoding="utf-8")), layout)
    answer = json.loads(Path(answer_path).read_text(encoding="utf-8"))
    result = score_g1(answer, truth, visible)
    print(json.dumps(result, ensure_ascii=False))
    if not result["exact"]:
        sys.exit(1)


def main() -> None:
    if len(sys.argv) in (4, 5) and sys.argv[1] == "score-g1":
        score_main(sys.argv[2], sys.argv[3], sys.argv[4] if len(sys.argv) == 5 else None)
        return
    out = Path(sys.argv[1])
    report = json.loads((out / "report.json").read_text(encoding="utf-8"))
    result: dict[str, Any] = {"layouts": {}}
    ok = True
    for layout in ("dispatch", "workspace"):
        g = {
            "tix": {**layout_gates(report, layout), "scroll": scroll_gate(report, layout), "repeat": repeat_gate(report, layout)},
            "prs": pr_gates(report, layout),
            "new": new_gates(report, layout),
            "page": page_gates(report, layout),
            "needs": {**needs_gates(report, layout), "context": context_gate(report, layout), "G1": g1_gate(report, layout)},
            "init": init_gates(report, layout),
            "phone": phone_gates(report, layout),
            "keys": key_gates(report, layout),
            "zoom": zoom_gates(report, layout),
            "graph": graph_gates(report, layout),
        }
        result["layouts"][layout] = g
        ok = ok and all(v["pass"] for pane in g.values() for v in pane.values())
    result["C5"] = parity(report)
    ok = ok and result["C5"]["pass"]
    csp = not report["consoleErrors"] and not report["externalRequests"]
    result["CSP"] = {"pass": csp, "consoleErrors": report["consoleErrors"], "externalRequests": report["externalRequests"]}
    result["all_pass"] = ok and csp
    (out / "g1-truth.json").write_text(json.dumps({lay: g["needs"]["G1"]["truth"] for lay, g in result["layouts"].items()}, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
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
