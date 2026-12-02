"""Score the #525 additions to a judging round.

score_calibration.py calls `score_round` only when the round manifest carries
`_round`, so the summaries of rounds built before #525 do not change. It reads,
from the round folder:

    glance-<seat>-<layout>-<rung>.json   glance tier replies
    g1-owner.json                        the owner's timed G1 looks
    perception.json                      perception.py output
    layer2-<judge>.json                  presentation, rules and pairwise answers
"""

from __future__ import annotations

import json
import math
import re
from pathlib import Path
from typing import Any

import panel

QUESTIONS = ["first_look", "density", "hard_to_look_at", "read_twice"]
RULES = ["O1", "O2", "O3", "O4"]
MARK_RE = re.compile(r"^\s*([A-Z])-(\d+)(?:\.png)?#(\d+)\s*$")
RUNG_ORDER = ["1-2", "1-3", "1-4"]


HERE = Path(__file__).resolve().parent
REQUIRED_VIEWS = [("g1", [1920, 1080]), ("landing", [1920, 1080]), ("landing", [1440, 900])]


def _load(path: Path) -> Any:
    raw = path.read_text(encoding="utf-8").strip()
    if raw.startswith("```"):
        raw = re.sub(r"^```[a-zA-Z]*\n", "", raw)
        raw = re.sub(r"\n```$", "", raw)
    return json.loads(raw)


def _ticket_num(val: Any) -> str | None:
    m = re.search(r"#\s*(\d+)", str(val or ""))
    return m.group(1) if m else None


def _norm_reply(val: Any) -> str:
    return re.sub(r"\s+", " ", re.sub(r"[\"'`.,!]", "", str(val or "").lower())).strip()


def grade_waiting(answer: Any, unsure: Any, truth: list[dict[str, Any]]) -> dict[str, Any]:
    want: dict[str, set[str]] = {}
    for t in truth:
        num = _ticket_num(t["ticket"])
        if num is not None:
            want[num] = {_norm_reply(o) for o in (t.get("options") or [t["reply"]])}
    matched: set[str] = set()
    wrong: list[Any] = []
    for item in answer if isinstance(answer, list) else []:
        num = _ticket_num(item.get("ticket") if isinstance(item, dict) else item)
        reply = _norm_reply(item.get("reply") if isinstance(item, dict) else "")
        if num is not None and num in want and reply in want[num] and num not in matched:
            matched.add(num)
        else:
            wrong.append(item)
    unsure_list = [u for u in (unsure if isinstance(unsure, list) else []) if str(u).strip()]
    missing = sorted(n for n in want if n not in matched)
    exact = not missing and not wrong and not unsure_list
    status = "exact" if exact else ("partial" if matched else "wrong")
    return {"status": status, "matched": len(matched), "of": len(want), "missing": missing,
            "extra_or_wrong": wrong, "unsure": unsure_list}


def _accepts(val: Any, patterns: list[str]) -> bool:
    return any(re.search(p, str(val or ""), re.I) for p in patterns)


def score_glance(cal_dir: Path, glance: dict[str, Any]) -> dict[str, Any]:
    truth = glance.get("truth") or {}
    per_packet: dict[str, Any] = {}
    missing: list[str] = []
    for name, meta in sorted((glance.get("packets") or {}).items()):
        p = cal_dir / f"glance-{name}.json"
        if not p.exists():
            missing.append(name)
            continue
        reply = _load(p)
        t = truth[meta["layout"]]
        g1 = grade_waiting(reply.get("waiting"), reply.get("unsure"), t["waiting"])
        count_ok = reply.get("decisions_waiting") == t.get("decisions_waiting", len(t["waiting"]))
        region_ok = _accepts(reply.get("region"), t.get("region_accept") or [])
        action_ok = _accepts(reply.get("action_control"), t.get("action_accept") or [])
        per_packet[name] = {
            **meta,
            "g1": g1,
            "decisions_waiting_ok": count_ok,
            "region_ok": region_ok,
            "action_control_ok": action_ok,
            "exact": g1["status"] == "exact" and count_ok and region_ok and action_ok,
        }
    breakpoints: dict[str, dict[str, Any]] = {}
    for seat in sorted({m["seat"] for m in (glance.get("packets") or {}).values()}):
        for layout in ("dispatch", "workspace"):
            smallest = None
            for rung in RUNG_ORDER:
                res = per_packet.get(f"{seat}-{layout}-{rung}")
                if not res or not res["exact"]:
                    break
                smallest = rung
            breakpoints.setdefault(seat, {})[layout] = smallest
    return {
        "status": "diagnostic",
        "missing_replies": missing,
        "packets": per_packet,
        "smallest_exact_rung": breakpoints,
    }


def score_owner(cal_dir: Path, g1: dict[str, Any] | None) -> dict[str, Any]:
    p = cal_dir / "g1-owner.json"
    if g1 is None:
        return {"run": False, "reason": "round has no G1 variants (--g1-dir)"}
    if not p.exists():
        return {"run": False, "reason": "g1-owner.json missing", "layouts": {}}
    rec = _load(p)
    cutoff = float(g1.get("cutoff_s") or panel.G1_CUTOFF_S)
    layouts: dict[str, Any] = {}
    looks = sorted(rec.get("looks") or [], key=lambda x: x.get("order", 0))
    counts = {lay: sum(1 for x in looks if x.get("layout") == lay) for lay in ("dispatch", "workspace")}
    for look in looks:
        layout = look.get("layout")
        if layout not in ("dispatch", "workspace") or layout in layouts:
            continue
        graded = grade_waiting(look.get("answer"), look.get("unsure"), g1["layouts"][layout]["waiting"])
        time_s = look.get("time_s")
        timed_out = bool(look.get("abandoned")) or not isinstance(time_s, (int, float)) or time_s >= cutoff
        layouts[layout] = {
            "time_s": time_s,
            "abandoned": bool(look.get("abandoned")),
            "within_cutoff": not timed_out,
            "looks_recorded": counts[layout],
            "answer": graded,
            "confidence": look.get("confidence"),
            "words": look.get("words"),
            "exact": graded["status"] == "exact" and not timed_out and counts[layout] == 1,
        }
    first = looks[0].get("layout") if looks else None
    return {
        "run": True,
        "monitor": rec.get("monitor"),
        "cutoff_s": cutoff,
        "first_layout": first,
        "first_layout_as_planned": first == g1.get("first"),
        "layouts": layouts,
        "pairwise": rec.get("pairwise") or [],
    }


def _deg(px: Any, monitor: Any) -> float | None:
    if not isinstance(px, (int, float)) or not isinstance(monitor, dict):
        return None
    px_cm, dist = monitor.get("px_cm"), monitor.get("distance_cm")
    if not px_cm or not dist:
        return None
    return round(math.degrees(2 * math.atan(px * px_cm / (2 * dist))), 3)


def _view_summary(v: dict[str, Any], monitor: Any = None) -> dict[str, Any]:
    min_deg = v["x_height"]["min_deg"]
    if min_deg is None:
        min_deg = _deg(v["x_height"]["min_px"], monitor)
    return {
        "still": v.get("still"),
        "fixture": v.get("fixture"),
        "wcag_1_4_3_pass": v["wcag_1_4_3"]["pass"],
        "wcag_1_4_3_min": v["wcag_1_4_3"]["min_ratio"],
        "wcag_1_4_3_failures": len(v["wcag_1_4_3"]["failures"]),
        "wcag_1_4_11_min": v["wcag_1_4_11"]["min_ratio"],
        "wcag_1_4_11_below_3": len(v["wcag_1_4_11"]["below_3"]),
        "wcag_1_4_11_state_cue_min": v["wcag_1_4_11"].get("state_cue_min_ratio"),
        "wcag_1_4_11_state_cues_below_3": len(v["wcag_1_4_11"].get("state_cues_below_3") or []),
        "apca_min_abs_lc": v["apca"]["min_abs_lc"],
        "x_height_min_px": v["x_height"]["min_px"],
        "x_height_min_deg": min_deg,
        "x_height_below_floor": v["x_height"]["below_floor"],
        "cards": [
            {k: c.get(k) for k in ("index", "prompt_lines", "identifier_count", "identifiers", "chars_before_action")}
            for c in v.get("cards", [])
        ],
        "regions": [
            {k: g.get(k) for k in ("id", "kind", "chars", "text_density", "chars_per_10k_px", "clutter_fc")}
            for g in v.get("regions", [])
        ],
        "clutter": v.get("clutter"),
    }


def score_measured(cal_dir: Path, reference: Path = HERE / "perception-reference.json") -> dict[str, Any]:
    p = cal_dir / "perception.json"
    if not p.exists():
        return {"measured": False, "reason": "perception.json missing"}
    data = _load(p)
    subjects = dict(data.get("subjects") or {})
    if reference.exists() and "reference" not in subjects:
        subjects["reference"] = (_load(reference).get("subjects") or {}).get("reference") or {}
    out: dict[str, Any] = {"measured": True, "monitor": data.get("monitor"), "subjects": {}, "wcag_1_4_3_gate": {}}
    for subject, views in subjects.items():
        out["subjects"][subject] = {name: _view_summary(v, data.get("monitor")) for name, v in sorted(views.items())}
    for layout in ("dispatch", "workspace"):
        views = [v for v in (subjects.get("candidate") or {}).values() if v.get("layout") == layout]
        missing = [
            f"{fixture} {w}x{h}" for fixture, (w, h) in REQUIRED_VIEWS
            if not any(v.get("fixture") == fixture and list(v.get("viewport") or []) == [w, h] for v in views)
        ]
        out["wcag_1_4_3_gate"][layout] = {
            "views": len(views),
            "missing_views": missing,
            "pass": not missing and all(v["wcag_1_4_3"]["pass"] for v in views),
        }
    return out


def _marked_still_map(round_rec: dict[str, Any], still_counts: dict[str, int]) -> dict[str, dict[int, list[dict[str, Any]]]]:
    out: dict[str, dict[int, list[dict[str, Any]]]] = {}
    for subject, by_orig in (round_rec.get("marks") or {}).items():
        origs = sorted(by_orig, key=int)
        total = still_counts.get(subject, 0)
        first_marked = total - len(origs) + 1
        for k, orig in enumerate(origs):
            out.setdefault(subject, {})[first_marked + k] = by_orig[orig]
    return out


def _resolve(cite: Any, judge_key: dict[str, str], marked: dict[str, dict[int, list[dict[str, Any]]]]) -> tuple[str | None, dict[str, Any] | None, str | None]:
    m = MARK_RE.match(str(cite or ""))
    if not m:
        return None, None, "not <letter>-<n>.png#<mark>"
    letter, still, mark = m.group(1), int(m.group(2)), int(m.group(3))
    subject = judge_key.get(letter)
    if subject is None:
        return None, None, "unknown letter"
    marks = marked.get(subject, {}).get(still)
    if marks is None:
        return subject, None, "still has no marks"
    hit = next((x for x in marks if x["id"] == mark), None)
    if hit is None:
        return subject, None, "no such mark"
    return subject, hit, None


def _cites_in(obj: Any) -> list[str]:
    if isinstance(obj, str):
        return [obj] if "#" in obj else []
    if isinstance(obj, list):
        return [c for v in obj for c in _cites_in(v)]
    if isinstance(obj, dict):
        out = []
        for k, v in obj.items():
            if k in ("mark", "marks", "most_text"):
                out += [v] if isinstance(v, str) else [c for c in (v or []) if isinstance(c, str)]
            elif k == "per_mark" and isinstance(v, dict):
                out += list(v.keys())
            else:
                out += _cites_in(v) if isinstance(v, (dict, list)) else []
        return out
    return []


def score_presentation(cal_dir: Path, key: dict[str, dict[str, str]], round_rec: dict[str, Any], still_counts: dict[str, int]) -> dict[str, Any]:
    marked = _marked_still_map(round_rec, still_counts)
    if not marked:
        return {"asked": False}
    pairs_rec = round_rec.get("pairs") or {}
    bad_cites: list[dict[str, Any]] = []
    uncited: list[dict[str, Any]] = []
    contradictions: list[dict[str, Any]] = []
    answers: dict[str, dict[str, Any]] = {}
    rules: dict[str, dict[str, dict[str, str]]] = {}
    pair_votes: dict[str, dict[str, list[str]]] = {}
    for judge in sorted(key):
        p = cal_dir / f"layer2-{judge}.json"
        if not p.exists():
            continue
        data = _load(p)
        jkey = key[judge]
        for letter, ans in (data.get("presentation") or {}).items():
            subject = jkey.get(letter)
            if subject is None or subject not in marked:
                bad_cites.append({"judge": judge, "letter": letter, "reason": "presentation for a subject with no marked still"})
                continue
            answers.setdefault(subject, {})[judge] = ans
            for q in QUESTIONS:
                cites = _cites_in(ans.get(q)) if isinstance(ans, dict) else []
                if not cites:
                    uncited.append({"judge": judge, "subject": subject, "question": q})
                for c in cites:
                    subj, _, why = _resolve(c, jkey, marked)
                    if why or subj != subject:
                        bad_cites.append({"judge": judge, "subject": subject, "question": q, "cite": c,
                                          "reason": why or "mark belongs to another subject"})
            dens = ans.get("density") if isinstance(ans, dict) else None
            claim = dens.get("most_text") if isinstance(dens, dict) else None
            subj, hit, why = _resolve(claim, jkey, marked)
            m = MARK_RE.match(str(claim or ""))
            if hit is not None and subj is not None and m and hit["kind"] == "pane" and hit.get("chars") is not None:
                panes = [x for x in marked[subj][int(m.group(2))] if x["kind"] == "pane" and x.get("chars") is not None]
                top = max(panes, key=lambda x: x["chars"])
                if top["chars"] > hit["chars"]:
                    contradictions.append({
                        "judge": judge, "subject": subject, "claim": "most_text",
                        "named_mark": hit["id"], "named_chars": hit["chars"],
                        "measured_mark": top["id"], "measured_chars": top["chars"],
                    })
        for letter, verdicts in (data.get("rules") or {}).items():
            subject = jkey.get(letter)
            if subject is None or subject not in marked or not isinstance(verdicts, dict):
                continue
            for rid in RULES:
                v = verdicts.get(rid)
                if not (isinstance(v, list) and len(v) >= 2):
                    uncited.append({"judge": judge, "subject": subject, "rule": rid, "reason": "verdict without evidence"})
                    continue
                word = str(v[0]).strip().lower()
                cites = re.findall(r"[A-Z]-\d+(?:\.png)?#\d+", str(v[1]))
                good = []
                for c in cites:
                    cite_subject, hit, _ = _resolve(c, jkey, marked)
                    if hit is not None and hit["kind"] == "card" and cite_subject == subject:
                        good.append(c)
                if not good:
                    uncited.append({"judge": judge, "subject": subject, "rule": rid, "reason": "no card mark of this subject cited"})
                    continue
                if word in ("pass", "fail"):
                    rules.setdefault(subject, {}).setdefault(rid, {})[judge] = word
        for pid, choice in (data.get("pairwise") or {}).items():
            pr = (pairs_rec.get(judge) or {}).get(pid)
            if not pr or not isinstance(choice, dict):
                continue
            for q in QUESTIONS:
                letter = choice.get(q)
                if not isinstance(letter, str) or letter not in pr["letters"]:
                    continue
                subject = jkey[letter]
                side = "candidate" if subject not in ("board_dispatch", "board_workspace") else "baseline"
                pair_votes.setdefault(pr["layout"], {}).setdefault(q, []).append(side)

    rule_out: dict[str, Any] = {}
    for subject in sorted(marked):
        per_rule = {}
        for rid in RULES:
            verdicts_by_judge = rules.get(subject, {}).get(rid, {})
            fails = sum(1 for w in verdicts_by_judge.values() if w == "fail")
            per_rule[rid] = {"votes": verdicts_by_judge, "fails": fails,
                             "complete": len(verdicts_by_judge) >= 3, "failed": fails >= 2}
        rule_out[subject] = {
            "rules": per_rule,
            "complete": all(r["complete"] for r in per_rule.values()),
            "pass": all(r["complete"] and not r["failed"] for r in per_rule.values()),
        }
    pair_out: dict[str, Any] = {}
    for layout, by_q in sorted(pair_votes.items()):
        pair_out[layout] = {}
        for q in QUESTIONS:
            votes = by_q.get(q, [])
            n_cand, n_base = votes.count("candidate"), votes.count("baseline")
            pair_out[layout][q] = {
                "candidate": n_cand, "baseline": n_base,
                "winner": "candidate" if n_cand >= 2 else ("baseline" if n_base >= 2 else "undecided"),
            }
    measured_marks = {
        s: {str(n): [{k: x.get(k) for k in ("id", "kind", "region", "chars", "text_density", "clutter_fc",
                                             "prompt_lines", "identifier_count", "chars_before_action") if k in x}
                     for x in ms]
            for n, ms in by_still.items()}
        for s, by_still in marked.items()
    }
    return {
        "asked": True,
        "answers": answers,
        "measured_marks": measured_marks,
        "invalid_mark_citations": bad_cites,
        "uncited_answers": uncited,
        "contradictions": contradictions,
        "owner_rules": rule_out,
        "pairwise": pair_out,
    }


def score_round(cal_dir: Path, manifest: dict[str, Any], key: dict[str, dict[str, str]]) -> dict[str, Any]:
    rec = manifest["_round"]
    still_counts = (manifest.get("_layer2") or {}).get("subject_still_counts") or {}
    seats = rec.get("panel") or {}
    l2_ids = sorted(s["seat"] for s in seats.get("layer2", []) if isinstance(s, dict) and "seat" in s)
    out: dict[str, Any] = {
        "protocol": rec.get("protocol"),
        "panel": seats,
        "panel_problems": panel.panel_problems(seats),
        "layer2_seats_match_key": l2_ids == sorted(key),
    }
    if rec.get("glance"):
        out["glance"] = score_glance(cal_dir, rec["glance"])
    out["owner_g1"] = score_owner(cal_dir, rec.get("g1"))
    out["measured"] = score_measured(cal_dir)
    out["presentation"] = score_presentation(cal_dir, key, rec, still_counts)
    return out


def condition1(round_out: dict[str, Any], layout: str) -> dict[str, Any]:
    owner = round_out.get("owner_g1") or {}
    looks = owner.get("layouts") or {}
    look = looks.get(layout)
    gate = ((round_out.get("measured") or {}).get("wcag_1_4_3_gate") or {}).get(layout) or {}
    checks = {
        "owner_g1_exact_both_layouts": all(bool(looks.get(lay) and looks[lay]["exact"]) for lay in ("dispatch", "workspace")),
        "owner_g1_order_as_planned": bool(owner.get("first_layout_as_planned")),
        "wcag_1_4_3": bool(gate.get("pass")),
    }
    return {
        "pass": all(checks.values()),
        "checks": checks,
        "owner_exact_this_layout": bool(look and look["exact"]),
        "owner_time_s": look.get("time_s") if look else None,
        "automated_gates": "fixture/run.sh and build/run.sh reports, not read by this scorer",
    }


def owner_rules_pass(round_out: dict[str, Any], subject: str) -> dict[str, Any] | None:
    pres = round_out.get("presentation") or {}
    if not pres.get("asked"):
        return None
    res = (pres.get("owner_rules") or {}).get(subject)
    if res is None:
        return {"pass": False, "reason": "no rule verdicts for this subject"}
    return {"pass": res["pass"], "complete": res["complete"],
            "failed": [r for r, v in res["rules"].items() if v["failed"]]}
