"""Build de-identified Layer 1 (cold-reader) and Layer 2 (blind judge) packets
for meta-work evaluation (#383).

Usage:
    python3 build_packets.py <meta-work-dir> <out-dir> [--seed N | --key key.json] [--force]
        [--candidate-dir DIR | --round-manifest JSON] [--perception perception.json]
        [--g1-dir DIR] [--negative-anchors JSON]

Creates:
    <out-dir>/layer1/<subject>-<stage>/   prompt.md + S-*.png
    <out-dir>/layer2/<judge>/             judge.md + <LETTER>-<n>.png
    <out-dir>/key.json                    letter-to-subject mapping (never inside packets)
    <out-dir>/glance/<seat>-<layout>-<rung>/  prompt.md + G-1.png (rounds under the #525 panel with --g1-dir)
    <out-dir>/key.json                    letter-to-subject mapping (never inside packets)
    <out-dir>/manifest.json               per-tier capture manifest & scripted Z5 path (never inside packets)

A round built under the #525 panel records its seats, region marks, pairs,
negative anchors and G1 ground truth in manifest.json `_round`. A `--key`
replay reads `_round` from the manifest beside the key; a key with no
`_round` beside it replays the round exactly as it was built before #525.
"""

from __future__ import annotations

import argparse
import json
import math
import random
import shutil
import sys
from pathlib import Path
from typing import Any
from PIL import Image, ImageDraw

import panel
import perception_packets as pp


# Surgical de-identification masks: (x0, y0, x1, y1, sample_x, sample_y)
# Each mask fills the brand wordmark/logo box with the exact local background pixel.
MASKS: dict[str, list[tuple[int, int, int, int, int, int]]] = {
    "dispatch_desktop": [(6, 6, 134, 50, 136, 24)],
    "dispatch_phone": [(4, 4, 44, 44, 50, 24)],
    "workspace_desktop": [
        (8, 8, 176, 48, 180, 24),       # "t3 board" in left sidebar
        (606, 18, 626, 36, 604, 24),    # "T3" before "connected"
    ],
    "workspace_phone": [
        (4, 4, 44, 44, 50, 24),         # top-left icon
        (24, 154, 46, 176, 22, 164),    # "T3" before "connected" at 390px
    ],
    "jira_plans": [(88, 36, 206, 62, 210, 48)],
    "dagster_lineage": [(12, 12, 200, 56, 210, 30)],
    "datadog_trace": [(150, 24, 280, 68, 585, 46)],
    "airflow_hitl": [(4, 4, 68, 68, 70, 40)],
}


def process_image(
    src: Path,
    dst: Path,
    mask_key: str | None = None,
    max_width: int = 1600,
    mask_rects: list[tuple[int, int, int, int, int, int]] | None = None,
) -> tuple[int, int]:
    im = Image.open(src).convert("RGB")
    rects: list[tuple[int, int, int, int, int, int]] = []
    if mask_key and mask_key in MASKS:
        rects.extend(MASKS[mask_key])
    if mask_rects:
        rects.extend(mask_rects)
    if rects:
        draw = ImageDraw.Draw(im)
        w, h = im.size
        for x0, y0, x1, y1, sx, sy in rects:
            if sx < w and sy < h and x1 <= w and y1 <= h:
                color = im.getpixel((sx, sy))
                draw.rectangle([x0, y0, x1, y1], fill=color)
    if im.width > max_width:
        new_h = round(im.height * (max_width / im.width))
        im = im.resize((max_width, new_h), Image.Resampling.LANCZOS)
    dst.parent.mkdir(parents=True, exist_ok=True)
    im.save(dst, format="PNG", optimize=True)
    return im.size


def slice_tall_image(
    src: Path,
    dst_prefix: Path,
    mask_key: str | None,
    slice_height: int = 1350,
    overlap: int = 120,
    viewport_height: int = 844,
    mask_rects: list[tuple[int, int, int, int, int, int]] | None = None,
) -> list[dict[str, Any]]:
    """Slice a full-page 390px capture into readable overlapping strips so vision
    models do not downsample small row text. Returns per-strip metadata including
    pixel bounds and viewport-height scroll lower bounds."""
    im = Image.open(src).convert("RGB")
    rects: list[tuple[int, int, int, int, int, int]] = []
    if mask_key and mask_key in MASKS:
        rects.extend(MASKS[mask_key])
    if mask_rects:
        rects.extend(mask_rects)
    if rects:
        draw = ImageDraw.Draw(im)
        w, h = im.size
        for x0, y0, x1, y1, sx, sy in rects:
            if sx < w and sy < h and x1 <= w and y1 <= h:
                draw.rectangle([x0, y0, x1, y1], fill=im.getpixel((sx, sy)))
    max_scrolls = math.ceil(max(0, im.height - viewport_height) / viewport_height)
    out_meta: list[dict[str, Any]] = []
    y = 0
    idx = 1
    while y < im.height:
        y1 = min(y + slice_height, im.height)
        crop = im.crop((0, y, im.width, y1))
        out = dst_prefix.parent / f"{dst_prefix.name}-{idx}.png"
        out.parent.mkdir(parents=True, exist_ok=True)
        crop.save(out, format="PNG", optimize=True)
        if y == 0:
            scroll_lb = math.ceil(max(0, y1 - viewport_height) / viewport_height)
        else:
            scroll_lb = min(max_scrolls, math.ceil(y / viewport_height))
        out_meta.append({
            "filename": out.name,
            "path": out,
            "y_bounds": [y, y1],
            "full_height": im.height,
            "viewport": [im.width, viewport_height],
            "scroll_lower_bound": scroll_lb,
        })
        if y1 >= im.height:
            break
        y = y1 - overlap
        idx += 1
    return out_meta


LAYER1_QUESTIONS = """\
Answer each probe below strictly from the PNG files in this folder.

Rules:
- Read ONLY the PNG files in this folder. Do not inspect any repository files, JSON files, or parent folders.
- Do not guess or invent facts that are not visibly rendered. When an image set does not show an answer, write `"UNANSWERABLE"` for that field.
- For every probe, cite only the minimum sufficient image filename(s) needed in `evidence_images` (omit higher-step corroborating stills when lower-step stills already answer the probe) and state the minimum interaction steps (from the image captions) needed to reach that evidence.
- Reply with JSON only, no prose before or after.

Probes:

1. **Z4 (Needs-you decisions):** List every item currently waiting on the operator (decision cards / needs-you items). For each, give `label`, `kind` (blocker, choice/gate, merge gate, launch offer, or other), and `required_action` (the exact reply or action requested). Also report diagnostic visibility counts `desktop_landing_cards_visible` (count visible without scrolling on `S-1.png`) and `phone_landing_cards_visible` (count visible on the phone landing image, if provided, else null).
2. **C6 (Initiative vs standalone grouping):** Group every open ticket you can see into its active initiative / epic / flow run, and list standalone (ad-hoc) open tickets separately. Give `tickets_visible_on_landing` (count of open ticket rows visible without scrolling on `S-1.png`), `initiatives` (object mapping initiative name -> list of open ticket labels), `standalone_tickets` (list of open ticket labels), and `unassigned_tickets` (any visible open tickets whose initiative membership cannot be determined from the images).
3. **M5 (Initiative progress and health):** For each active initiative/epic/run/milestone shown, report `name`, `progress` (exact done/total or step progress visible, or `"UNANSWERABLE"`), `state_counts` (running/blocked/waiting counts as shown), `health` (`"advancing"`, `"blocked_on_operator"`, `"stalled"`, or `"UNANSWERABLE"`), and `contradictions` (any contradiction you notice between a rollup and the underlying items, or `""`).
4. **M6 (Top bottleneck and downstream chain):** Identify the single issue/blocker holding up the most downstream work. Give `top_blocker` (label or `"UNANSWERABLE"`), `direct_downstream_count` (integer or `"UNANSWERABLE"`), `direct_downstream_items` (list), `transitive_downstream_count` (integer or `"UNANSWERABLE"`), `transitive_downstream_items` (list), `cross_repo_or_initiative_impact` (list of blocked issues in another repo or initiative, or `"UNANSWERABLE"`), and `unblocking_action` (the operator action or decision requested to unblock it, or `"UNANSWERABLE"`).
5. **M7 (Ticket slot capacity and waiting causes):** Report `slots_used` (integer or `"UNANSWERABLE"`), `slots_cap` (integer or `"UNANSWERABLE"`), `slots_free` (integer or `"UNANSWERABLE"`), `tickets_actively_running` (how many open tickets actually have an actively running worker right now, as distinct from blocked, idle, or paused - integer or `"UNANSWERABLE"`), `header_running_label` (exact text printed in the header), `slots_by_initiative` (object mapping initiative -> integer slot count, or `"UNANSWERABLE"`), and `waiting_by_cause` (`{"person": <int or "UNANSWERABLE">, "dependency": <int or "UNANSWERABLE">, "slot": <int or "UNANSWERABLE">}`; if separating launch offers from open-ticket person waits or raw Ready from net slot waits, also include integer `"person_launch_offers"` and/or `"slot_held_for_launch_offer"`).
6. **M8 (Stalled initiatives):** Identify any initiative or ticket group that is stalled with no recent progress. Give `stalled_initiatives` (list of objects `{"name": ..., "tickets": [...], "evidence": ...}`, or empty list / `"UNANSWERABLE"`), and explain how you distinguished stalled items from items waiting on an active operator decision.
7. **Z5 (End-to-end trace of Sync engine v2):** Reconstruct everything visible about `Sync engine v2` (`widgets#100` / `run-1`): `run_progress`, `open_tickets` (exact list of open tickets only, excluding unstarted waiting queue issues), `nested_sub_epic` (any nested sub-epic and its child open ticket(s), or `"UNANSWERABLE"`), `active_prs` (exact list of active PR numbers), `active_blocker` (label and reason), and `total_steps_required` (plain-text summary of view switches, scrolls, and clicks from the captions needed to collect all of it).

Return JSON with this exact top-level shape:
```json
{
  "Z4": {"items": [], "desktop_landing_cards_visible": 0, "phone_landing_cards_visible": null, "evidence_images": [], "steps_needed": ""},
  "C6": {"tickets_visible_on_landing": 0, "initiatives": {}, "standalone_tickets": [], "unassigned_tickets": [], "evidence_images": [], "steps_needed": ""},
  "M5": {"initiatives": [], "evidence_images": [], "steps_needed": ""},
  "M6": {"top_blocker": "", "direct_downstream_count": null, "direct_downstream_items": [], "transitive_downstream_count": null, "transitive_downstream_items": [], "cross_repo_or_initiative_impact": [], "unblocking_action": "", "evidence_images": [], "steps_needed": ""},
  "M7": {"slots_used": null, "slots_cap": null, "slots_free": null, "tickets_actively_running": null, "header_running_label": "", "slots_by_initiative": "UNANSWERABLE", "waiting_by_cause": {"person": "UNANSWERABLE", "dependency": "UNANSWERABLE", "slot": "UNANSWERABLE"}, "evidence_images": [], "steps_needed": ""},
  "M8": {"stalled_initiatives": [], "distinction_note": "", "evidence_images": [], "steps_needed": ""},
  "Z5": {"run_progress": "", "open_tickets": [], "nested_sub_epic": "", "active_prs": [], "active_blocker": "", "total_steps_required": "", "evidence_images": [], "steps_needed": ""}
}
```
"""


LAYER2_RUBRIC = """\
Score each subject on each criterion below from 1 to 5, or `"n/a"` ONLY when none of the subject's captured stills depict a view relevant to that criterion.

Important `"n/a"` applicability rules:
- Multi-view operational boards (subjects with landing, secondary views, detail, and phone stills) MUST receive a numeric `1` to `5` score on EVERY criterion; an omitted or broken capability is `1` or `2`, NEVER `"n/a"`.
- Single-purpose reference views (1-2 stills of one screen):
  - Score `C7`/`C8` numerically only if the still displays a multi-item list, hierarchy, or graph of work items (at least 6 items); score `"n/a"` on single-initiative prose pages.
  - Score `C9` numerically only if the subject shows either multiple views/widths OR explicit collapsible headers/identifiers across hierarchy levels.
  - Score `M9` numerically only if the still depicts an initiative/portfolio rollup or initiative overview; score `"n/a"` on pure CI traces, queue metrics, flat workspace lists, or capacity grids with no initiative rollup.
  - Score `M10` numerically only if the still depicts dependencies, blockers, or critical-path ranking; otherwise `"n/a"`.
  - Score `M11` numerically only if the still depicts live agent/slot capacity, queues, or resource allocation; otherwise `"n/a"`.
  - Score `Z6` numerically only if the subject shows multi-level zoom (multiple views, collapsed-to-expanded hierarchy, or graph beside detail/action pane); score `"n/a"` on single flat lists or single summary cards.

Give ONE concise sentence of evidence per score that names the exact still filename(s) (e.g., `K-1.png`) and concrete visible elements.

Also populate `slop_flags` for each subject: a list of strings noting any decorative KPI tiles, redundant badge walls, gratuitous chrome, or ungrounded metrics that waste space without carrying operational truth (empty list `[]` if none).

### Criteria and behavioral anchors

| ID | Criterion | Anchors |
| --- | --- | --- |
| C7 | **Semantic grouping and containment clarity** | **1:** Flat interleaved list where sibling tickets, epics, and PRs from different initiatives mix with no visual containment or visible parent label. **3:** Groups exist by state, owner, or repo, or parent labels appear in muted text, or initiative membership appears only on a secondary tab. **5:** Related tickets, sub-issues, and PRs sit visibly together under initiative/epic headers with counts and parent-child containment directly on the primary landing view, without truncating item titles. *Cap:* state-only grouping on landing with containment buried in a secondary view caps at `3`; flat ungrouped landing caps at `2`. |
| C8 | **High-concurrency scannability and clutter control** | **1:** Under heavy concurrent load (10+ items), every row carries equal visual weight, idle or done items expand across the viewport, or repeated pills obscure titles. **3:** Active and waiting items are distinguishable, but quiet, done, or idle work still takes full height, or duplicate attention items repeat across adjacent panes without folding. **5:** Healthy, idle, and done work folds or recedes cleanly while attention-needing and failing groups open with counts intact, so high concurrency scans cleanly without visual overload. *Cap:* completed, idle, or closed rows kept expanded at full height beside active work, or duplicate Needs-you rows repeating card text without folding, cap at `3`. |
| C9 | **Progressive disclosure and cross-view structural consistency** | **1:** Switching views, layouts, or widths breaks grouping rules, hides headers/counts, drops context, or uses ambiguous identifiers (such as bare `#103` across multiple repos). **3:** The primary view has usable headers or disclosure, but secondary lists, narrow widths, or alternate views drop counts or revert to flat lists. **5:** Collapsed and expanded headers keep counts, alternate views/widths preserve one structural model, and repo-qualified item identifiers stay consistent across landing, detail, and narrow screens. |
| M9 | **Portfolio rollup, progress, and health legibility** | **1:** No portfolio-level initiative rows on landing, or progress relies on done-only percentages, stale manual fields, or counts blocked work as running. **3:** Some initiatives show progress bars or counts, or live state appears for only a single initiative, or rollups sit buried on a secondary view without derived health/stall signaling. **5:** Every active initiative sits in a scannable landing rollup showing state-split progress (done, running, blocked/waiting), derived health/momentum (including stalled initiatives), and live attention counts together. |
| M10 | **Bottleneck and critical-path legibility** | **1:** Blockers appear only as unranked cards or unlabelled edges; an operator cannot tell what a blocker holds without manual traversal. **3:** Direct unlocks, dependency links, or single-run critical paths exist, but transitive cross-item downstream impact is unranked, uncounted, or separated from the action that clears it. **5:** The highest-impact blocker, its downstream hold count (including cross-initiative chains), and the operator action that clears it are unmistakable on landing and traceable on the dependency view. |
| M11 | **Capacity and slot allocation clarity** | **1:** Capacity is absent, spend/hours-only, or a single misleading global number; an operator cannot tell where live slots go or why queued work waits. **3:** Live supply/demand counts or partial per-run slots appear separately, requiring manual arithmetic to reconcile occupied slots across initiatives and causes of waiting. **5:** Live slot supply vs cap, visibly reconciled per-initiative slot allocation accounting for every occupied slot, honest active-worker vs occupied-slot counts, waiting work split by cause (person, dependency, slot), and any account headroom read together at a glance. *Cap:* unreconciled partial run slots or labeling occupied slots as `"N running"` when fewer workers execute caps at `3`. |
| Z6 | **Semantic zoom continuity and attention preservation** | **1:** Portfolio, active lists, detail views, and dependency graph feel disconnected; drilling down loses context, the graph opens off-screen or flat, or meta chrome buries "Needs you" interrupts. **3:** Drill-down, collapsed groups, or graph trace exist, but transitions take multiple view switches/scrolls, collapsed nodes omit status counts, or narrow viewports push active work off-screen. **5:** Smooth semantic zoom connects portfolio rollup -> initiative detail -> ticket/PR/gate and collapsed-to-expanded graph with preserved context while keeping "Needs you" interrupts immediately reachable on desktop and phone. *Cap:* if opening the graph view leaves graph nodes off-screen on arrival, or if desktop landing clips open Needs-you cards or phone pushes active work below the fold with no direct jump, score caps at `3`. |
| N4 | **Every element has a job** (anti-slop non-regression guard) | **1:** Several elements, badges, or chips carry no information or repeat adjacent state; removing them loses nothing. **3:** One or two redundant elements or repeated labels. **5:** Every element earns its pixels; zero decorative or redundant chrome. |
| N5 | **Does not look like a generic AI dashboard** (anti-slop non-regression guard) | **1:** Generic card grid, soft shadows, pill badges everywhere, or decorative summary widgets with no operational point of view. **3:** Neutral and competent, utilitarian without distinctive operational craft. **5:** Purpose-built operational tool with disciplined density, restrained palette, and unmistakable hierarchy. |
"""


L2_CALIBRATION_CRITERIA = ["C7", "C8", "C9", "M9", "M10", "M11", "Z6", "N4", "N5"]
L2_CANDIDATE_CRITERIA = [
    "C7", "C8", "C9", "M9", "M10", "M11", "Z6",
    "U12", "U13", "P4", "P5", "P6", "N3", "N4", "N5",
    "R1", "R2", "R3", "R4", "R5", "R6", "G5",
]

LAYER2_CONDITION4_EXTRA_ROWS = """\
| U12 | **A still answers "what needs me"** (Condition 4 non-regression) | **1:** Cannot tell which items wait on the operator or what reply each wants. **3:** Can tell after reading most of the page. **5:** Reads every waiting decision and required reply off the top panel in seconds, urgent items first. |
| U13 | **Each panel has an obvious home** (Condition 4 non-regression) | **1:** Sections float, positions depend on content. **3:** Panels are clear but boundaries or titles are weak. **5:** Each panel's place and job are unmistakable across desktop and phone widths. |
| P4 | **Hierarchy** (Condition 4 non-regression) | **1:** Headings are weaker than content; everything has the same weight. **3:** Decisions stand out, but secondary items still compete. **5:** Eye goes to decisions, then active/attention work, then secondary status. |
| P5 | **Alignment and consistency** (Condition 4 non-regression) | **1:** Columns drift, rows wrap differently for the same fields. **3:** Mostly aligned, a few variances. **5:** Status, PR, count and age columns sit aligned across rows and desktop widths. |
| P6 | **Dark mode** (Condition 4 non-regression) | **1:** Inverted or muddy; boundaries vanish. **3:** Correct and readable. **5:** Designed for dark, with roles, surfaces and boundaries as clear as in light. |
| N3 | **No filler copy** (Condition 4 non-regression) | **1:** Labels explain the implementation or pad the page. **3:** Plain, a few strings say little. **5:** Every string is data, a label, or an instruction. |
| R1 | **Fixed chrome, scrolling middle** (Condition 4 non-regression) | **1:** Page scrolls as one undifferentiated document. **3:** Panels scroll, but some chrome scrolls away. **5:** Header, telemetry and panel titles stay fixed while lists scroll cleanly inside bounded panes. |
| R2 | **What needs a person is its own queue, with its count in the header** (Condition 4 non-regression) | **1:** Decisions mixed into everything else. **3:** Separate section, count buried. **5:** First-class queue whose count shows prominently in the header and navigation. |
| R3 | **Inputs and actions sit with the pane they act on** (Condition 4 non-regression) | **1:** Controls sit detached at the bottom of the page. **3:** Reachable but detached from context. **5:** Actions and reply controls sit directly with the items and panes they govern. |
| R4 | **Status by position first, then a small mark and a word, with a restrained palette** (Condition 4 non-regression) | **1:** A chip on everything, many hues. **3:** Restrained but not structured. **5:** Queue, group and position carry most status; a few quiet marks carry the rest. |
| R5 | **Rows are fixed-height, with age right-aligned and actions in the same place** (Condition 4 non-regression) | **1:** Rows vary widely in height and alignment. **3:** Mostly fixed, some variance. **5:** Consistent row geometry with right-aligned age/status and stable action placement. |
| R6 | **Detail opens beside or within the item, without a page jump** (Condition 4 non-regression) | **1:** Detail pushes the list away or forces a jarring jump. **3:** Inline disclosure that grows the list. **5:** Detail opens in place or beside the list with context and list position kept. |
| G5 | **Panels are told apart before they are read** (Condition 4 non-regression) | **1:** Every panel has the same surface and weight; the eye has nowhere to land. **3:** Panels are separable but Decisions does not lead. **5:** Decisions reads first, then active work; each panel's job is clear from its shape alone. |
"""

LAYER2_CONDITION4_APPLICABILITY = """\
- For the 13 additional Condition 4 non-regression criteria (`U12`, `U13`, `P4`, `P5`, `P6`, `N3`, `R1` to `R6`, `G5`):
  - Multi-view operational boards MUST receive a numeric `1` to `5` score on EVERY criterion (all 22 criteria total).
  - Single-purpose reference views score `"n/a"` on criteria their captured still(s) cannot depict (for example `P6` when only a light still is shown, `U12`/`R2` when no human-interrupt queue exists, or `R1`/`R3`/`R5`/`R6` when a single static view does not depict pane scrolling, inputs or detail opening).
"""


def _read_metrics(cur: Path) -> dict[str, Any]:
    p = cur / "metrics.json"
    return json.loads(p.read_text(encoding="utf-8")) if p.exists() else {}


def _graph_capture_costs(
    steps: Any,
    fallback: tuple[int, int, int],
) -> tuple[int, int, int]:
    """Derive (view_switches, scrolls, clicks) from recorded graph probe steps in metrics.json.
    Falls back to frozen calibration constants only when recorded steps are absent."""
    if not isinstance(steps, list) or not steps:
        return fallback
    sw = 0
    sc = 0
    cl = 0
    saw_explicit_scroll = False
    scrolled_main = False
    scrolled_graph = False
    for st in steps:
        if not isinstance(st, dict):
            continue
        if isinstance(st.get("view_switches"), int) and not isinstance(st.get("view_switches"), bool) and st["view_switches"] >= 0:
            sw += st["view_switches"]
        elif "open " in str(st.get("step", "")).lower():
            sw += 1
        if isinstance(st.get("scrolls"), int) and not isinstance(st.get("scrolls"), bool) and st["scrolls"] >= 0:
            sc += st["scrolls"]
            saw_explicit_scroll = True
        else:
            if st.get("scrolledMain"):
                scrolled_main = True
            if st.get("scrolledGraph"):
                scrolled_graph = True
        if isinstance(st.get("clicks"), int) and not isinstance(st.get("clicks"), bool) and st["clicks"] >= 0:
            cl += st["clicks"]
        elif "click " in str(st.get("step", "")).lower():
            cl += 1
    if not saw_explicit_scroll:
        sc = int(scrolled_main) + int(scrolled_graph)
    return sw, sc, cl


def _build_scripted_z5_path(
    layout: str,
    tier_kind: str,
    probes: dict[str, Any],
    source_prefix: str = "current/metrics.json",
    valid_capture_ids: set[str] | None = None,
) -> dict[str, Any]:
    """Build per-layout scripted Z1/Z5 navigation path metadata strictly from metrics.json.
    Landing-only tiers never reach Z5. Full tiers use an explicit z1-<layout> Playwright trace
    when present (including bound capture_ids); otherwise they preserve unverified fields."""
    if tier_kind == "landing":
        return {
            "layout": layout,
            "source": source_prefix,
            "recorded_z1_trace": False,
            "reachable": False,
            "view_switches": None,
            "scrolls": None,
            "clicks": None,
            "mentions_run": None,
            "selection_preserved": None,
            "capture_ids": None,
            "unverified_fields": ["recorded_z1_trace", "view_switches", "scrolls", "clicks", "mentions_run", "selection_preserved", "capture_ids"],
            "passes_z5_path_gate": False,
        }

    z1_key = f"z1-{layout}"
    if isinstance(probes.get(z1_key), dict):
        tr = probes[z1_key]

        def _nonneg_int(val: Any) -> int | None:
            return val if (isinstance(val, int) and not isinstance(val, bool) and val >= 0) else None

        def _strict_bool(val: Any) -> bool | None:
            return val if isinstance(val, bool) else None

        recorded_flag = tr.get("recorded_z1_trace", True) is True
        raw_caps = tr.get("capture_ids") if "capture_ids" in tr else tr.get("captures")
        capture_ids: list[str] | None = None
        if isinstance(raw_caps, list) and raw_caps and all(isinstance(x, str) and x.strip() for x in raw_caps):
            cleaned_caps = [Path(x.strip()).name for x in raw_caps]
            if valid_capture_ids is None or all(fn in valid_capture_ids for fn in cleaned_caps):
                capture_ids = cleaned_caps

        norm = {
            "reachable": _strict_bool(tr.get("reachable")),
            "view_switches": _nonneg_int(tr.get("view_switches")),
            "scrolls": _nonneg_int(tr.get("scrolls")),
            "clicks": _nonneg_int(tr.get("clicks")),
            "mentions_run": _strict_bool(tr.get("mentions_run")),
            "selection_preserved": _strict_bool(tr.get("selection_preserved")),
            "capture_ids": capture_ids,
        }
        unverified = ([] if recorded_flag else ["recorded_z1_trace"]) + [f for f, v in norm.items() if v is None]
        passes = (
            recorded_flag
            and not unverified
            and norm["reachable"] is True
            and norm["view_switches"] == 0
            and norm["clicks"] is not None and norm["clicks"] <= 2
            and norm["mentions_run"] is True
            and norm["selection_preserved"] is True
            and capture_ids is not None
        )
        return {
            "layout": layout,
            "source": f"{source_prefix}#probes.{z1_key}",
            "recorded_z1_trace": recorded_flag,
            "reachable": norm["reachable"],
            "view_switches": norm["view_switches"],
            "scrolls": norm["scrolls"],
            "clicks": norm["clicks"],
            "mentions_run": norm["mentions_run"],
            "selection_preserved": norm["selection_preserved"],
            "capture_ids": capture_ids,
            "unverified_fields": unverified,
            "passes_z5_path_gate": passes,
        }

    # No unified per-layout Z1 trace recorded yet: derive ONLY what this layout's own probes measured.
    if layout == "dispatch":
        graph_steps = probes.get("queue-runs-and-graph") or []
        drawer_steps = probes.get("ticket-drawer-widgets-103") or []
        member_steps = probes.get("run-1-members") or []
    else:
        graph_steps = probes.get("workspace-runs-and-graph") or []
        drawer_steps = probes.get("workspace-ticket-drawer-widgets-103") or []
        member_steps = probes.get("workspace-run-1-members") or []

    obs_switches = sum(1 for st in graph_steps if isinstance(st, dict) and "open " in str(st.get("step", "")).lower())
    obs_clicks = (
        sum(1 for st in graph_steps if isinstance(st, dict) and "click " in str(st.get("step", "")).lower())
        + sum(1 for st in drawer_steps if isinstance(st, dict) and "click " in str(st.get("step", "")).lower())
        + sum(1 for st in member_steps if isinstance(st, dict) and str(st.get("step", "")).strip())
    )
    scrolled_main = next((st.get("scrolledMain") for st in graph_steps if isinstance(st, dict) and "scrolledMain" in st), None)
    scrolled_graph = next((st.get("scrolledGraph") for st in graph_steps if isinstance(st, dict) and "scrolledGraph" in st), None)
    obs_scroll_containers = int(bool(scrolled_main)) + int(bool(scrolled_graph))
    raw_mr = (
        drawer_steps[0].get("mentionsRun")
        if (drawer_steps and isinstance(drawer_steps[0], dict) and "mentionsRun" in drawer_steps[0])
        else None
    )
    mentions_run = raw_mr if isinstance(raw_mr, bool) else None

    unverified = ["recorded_z1_trace", "view_switches", "scrolls", "clicks"]
    if mentions_run is None:
        unverified.append("mentions_run")
    unverified.extend(["selection_preserved", "capture_ids"])

    return {
        "layout": layout,
        "source": source_prefix,
        "recorded_z1_trace": False,
        "reachable": bool(graph_steps) if graph_steps else None,
        "view_switches": None,
        "scrolls": None,
        "clicks": None,
        "observed_probe_lower_bounds": {
            "view_switches": obs_switches,
            "scroll_containers": obs_scroll_containers,
            "clicks": obs_clicks,
            "scrolled_main_px": scrolled_main,
            "scrolled_graph_px": scrolled_graph,
        },
        "mentions_run": mentions_run,
        "selection_preserved": None,
        "capture_ids": None,
        "unverified_fields": unverified,
        "passes_z5_path_gate": False,
    }


def _build_l1_bundle_configs(
    bundle_dir: Path,
    tier_prefix: str = "",
    subject_role: str = "baseline",
    replay_frozen: bool = False,
) -> dict[str, dict[str, Any]]:
    metrics = _read_metrics(bundle_dir)
    probes = metrics.get("probes", {})
    source_prefix = f"{bundle_dir.name}/metrics.json"

    if replay_frozen:
        d_sw, d_sc, d_cl = (1, 2, 1)
        w_sw, w_sc, w_cl = (1, 2, 1)
    else:
        d_sw, d_sc, d_cl = _graph_capture_costs(probes.get("queue-runs-and-graph"), fallback=(1, 2, 1))
        w_sw, w_sc, w_cl = _graph_capture_costs(probes.get("workspace-runs-and-graph"), fallback=(1, 2, 1))

    d_caption = f"Dependency graph scrolled to a traced node with its detail drawer open (1440x900, light; {d_sw} view switch + {d_sc} scrolls + {d_cl} click)."
    w_caption = f"Dependency graph scrolled to a traced node with its detail drawer open (1440x900, light; {w_sw} nav switch + {w_sc} scrolls + {w_cl} click)."

    def _tname(base: str) -> str:
        return f"{tier_prefix}{base}" if tier_prefix else base

    return {
        _tname("dispatch-landing"): {
            "base_tier": "dispatch-landing",
            "subject_role": subject_role,
            "images": [
                (bundle_dir / "dispatch-dispatch-1440-light.webp", "S-1.png", "dispatch_desktop",
                 "Desktop landing view (1440x900), initial load before any scrolling or clicks (0 steps).",
                 "initial_viewport", 0, 0, 0, ["landing_desktop", "header", "cards_1_2", "ticket_running_header"]),
                (bundle_dir / "dispatch-dispatch-390-light.webp", "S-2.png", "dispatch_phone",
                 "Phone landing view (390x844), initial load before any scrolling (0 steps).",
                 "initial_viewport", 0, 0, 0, ["landing_phone", "cards_1_2"]),
            ],
            "slices": [],
            "z5_args": ("dispatch", "landing", probes, source_prefix),
        },
        _tname("workspace-landing"): {
            "base_tier": "workspace-landing",
            "subject_role": subject_role,
            "images": [
                (bundle_dir / "workspace-dispatch-1440-light.webp", "S-1.png", "workspace_desktop",
                 "Desktop landing view (1440x900), initial load before any scrolling or clicks (0 steps).",
                 "initial_viewport", 0, 0, 0, ["landing_desktop", "header", "cards_all_4"]),
                (bundle_dir / "workspace-dispatch-390-light.webp", "S-2.png", "workspace_phone",
                 "Phone landing view (390x844), initial load before any scrolling (0 steps).",
                 "initial_viewport", 0, 0, 0, ["landing_phone", "cards_1_2"]),
            ],
            "slices": [],
            "z5_args": ("workspace", "landing", probes, source_prefix),
        },
        _tname("dispatch-full"): {
            "base_tier": "dispatch-full",
            "subject_role": subject_role,
            "images": [
                (bundle_dir / "dispatch-dispatch-1440-light.webp", "S-1.png", "dispatch_desktop",
                 "Desktop landing view (1440x900, light), initial load (0 steps).",
                 "initial_viewport", 0, 0, 0, ["landing_desktop", "header", "cards_1_2", "ticket_running_header"]),
                (bundle_dir / "dispatch-queue-1440-light.webp", "S-2.png", "dispatch_desktop",
                 "Secondary queue and graph view (1440x900, light) on arrival (1 view switch, 0 scrolls).",
                 "scripted_click", 1, 0, 0, ["runs_rollup", "queue_counts"]),
                (bundle_dir / "probe-ticket-drawer-widgets-103.webp", "S-3.png", "dispatch_desktop",
                 "Detail drawer opened from one landing item (1440x900, light; 1 click from landing).",
                 "scripted_click", 0, 0, 1, ["blocker_direct_unlocks", "blocker_action"]),
                (bundle_dir / "probe-run-1-members.webp", "S-4.png", "dispatch_desktop",
                 "Expanded member list for one active run on the secondary view (1440x900, light; 1 view switch + 1 click).",
                 "scripted_click", 1, 0, 1, ["runs_rollup", "run_members"]),
                (bundle_dir / "probe-queue-runs-and-graph.webp", "S-5.png", "dispatch_desktop",
                 d_caption,
                 "scripted_scroll_and_click", d_sw, d_sc, d_cl,
                 ["graph_transitive_chain", "blocker_direct_unlocks", "blocker_action", "offline_lane", "nested_sub_epic"]),
                (bundle_dir / "dispatch-dispatch-390-light.webp", "S-6.png", "dispatch_phone",
                 "Phone landing view (390x844, light), initial load (0 steps).",
                 "initial_viewport", 0, 0, 0, ["landing_phone", "cards_1_2"]),
            ],
            "slices": [
                (bundle_dir / "dispatch-dispatch-390-light-full.webp", "S-7", "dispatch_phone",
                 "Full-page landing strip captures (390 px wide, light; fullPage viewport expansion sliced for legibility).",
                 {
                     1: ["cards_1_2", "card_3_merge", "card_4_launch"],
                     2: ["card_4_launch", "full_ticket_list", "active_tickets_running"],
                     3: ["full_ticket_list", "aged_idle_paused_tickets", "epic_watcher_100"],
                     4: ["aged_idle_paused_tickets", "active_prs"],
                     5: ["active_prs"],
                 }),
            ],
            "z5_args": ("dispatch", "full", probes, source_prefix),
        },
        _tname("workspace-full"): {
            "base_tier": "workspace-full",
            "subject_role": subject_role,
            "images": [
                (bundle_dir / "workspace-dispatch-1440-light.webp", "S-1.png", "workspace_desktop",
                 "Desktop landing view (1440x900, light), initial load (0 steps).",
                 "initial_viewport", 0, 0, 0, ["landing_desktop", "header", "cards_all_4"]),
                (bundle_dir / "workspace-queue-1440-light.webp", "S-2.png", "workspace_desktop",
                 "Secondary queue and graph view (1440x900, light) on arrival (1 nav switch, 0 scrolls).",
                 "scripted_click", 1, 0, 0, ["runs_rollup", "queue_counts"]),
                (bundle_dir / "probe-workspace-runs-and-graph.webp", "S-3.png", "workspace_desktop",
                 w_caption,
                 "scripted_scroll_and_click", w_sw, w_sc, w_cl,
                 ["graph_transitive_chain", "blocker_direct_unlocks", "blocker_action", "offline_lane", "nested_sub_epic"]),
                (bundle_dir / "workspace-dispatch-390-light.webp", "S-4.png", "workspace_phone",
                 "Phone landing view (390x844, light), initial load (0 steps).",
                 "initial_viewport", 0, 0, 0, ["landing_phone", "cards_1_2"]),
            ],
            "slices": [
                (bundle_dir / "workspace-dispatch-390-light-full.webp", "S-5", "workspace_phone",
                 "Full-page landing strip captures (390 px wide, light; fullPage viewport expansion sliced for legibility).",
                 {
                     1: ["cards_all_4", "card_3_merge", "card_4_launch"],
                     2: ["full_ticket_list", "active_tickets_running", "aged_idle_paused_tickets", "epic_watcher_100"],
                     3: ["aged_idle_paused_tickets", "active_prs"],
                     4: ["active_prs"],
                 }),
            ],
            "z5_args": ("workspace", "full", probes, source_prefix),
        },
    }


def _parse_mask_rects(raw: Any) -> list[tuple[int, int, int, int, int, int]] | None:
    if not isinstance(raw, list) or not raw:
        return None
    out: list[tuple[int, int, int, int, int, int]] = []
    for item in raw:
        if isinstance(item, list) and len(item) == 6 and all(isinstance(v, int) and not isinstance(v, bool) for v in item):
            out.append((item[0], item[1], item[2], item[3], item[4], item[5]))
    return out or None


def _build_l1_from_bundle_json(
    bundle_dir: Path,
    bundle: dict[str, Any],
    tier_prefix: str,
    subject_role: str,
) -> dict[str, dict[str, Any]]:
    """Load custom Layer 1 capture tiers and probe requirements from <candidate-dir>/bundle.json."""
    metrics = _read_metrics(bundle_dir)
    probes = metrics.get("probes", {})
    source_prefix = f"{bundle_dir.name}/metrics.json"
    out: dict[str, dict[str, Any]] = {}
    for base_tier, spec in (bundle.get("layer1") or {}).items():
        tname = f"{tier_prefix}{base_tier}" if tier_prefix else base_tier
        layout = "dispatch" if base_tier.startswith("dispatch") else "workspace"
        tier_kind = "landing" if base_tier.endswith("landing") else "full"
        imgs = []
        for entry in spec.get("images", []):
            imgs.append((
                bundle_dir / entry["file"],
                entry["name"],
                entry.get("mask_key"),
                entry["caption"],
                entry.get("capture_method", "initial_viewport"),
                int(entry.get("view_switches", 0)),
                int(entry.get("scrolls", 0)),
                int(entry.get("clicks", 0)),
                list(entry.get("evidence_tags", [])),
                _parse_mask_rects(entry.get("mask_rects")),
            ))
        slices = []
        for entry in spec.get("slices", []):
            stags = {int(k): list(v) for k, v in (entry.get("strip_tags") or {}).items()}
            slices.append((
                bundle_dir / entry["file"],
                entry["prefix"],
                entry.get("mask_key"),
                entry["caption"],
                stags,
                _parse_mask_rects(entry.get("mask_rects")),
            ))
        cfg: dict[str, Any] = {
            "base_tier": base_tier,
            "subject_role": subject_role,
            "images": imgs,
            "slices": slices,
            "z5_args": (layout, tier_kind, probes, source_prefix),
        }
        if isinstance(spec.get("probe_required_tags"), dict):
            cfg["probe_required_tags"] = spec["probe_required_tags"]
        if isinstance(spec.get("probe_allowed_images"), dict):
            cfg["probe_allowed_images"] = spec["probe_allowed_images"]
        out[tname] = cfg
    return out


def build_layer1(
    meta_dir: Path,
    out_dir: Path,
    baseline_dir: Path | None = None,
    candidate_dir: Path | None = None,
    candidate_label: str = "candidate",
    replay_frozen: bool = False,
) -> dict[str, Any]:
    cur = baseline_dir or (meta_dir / "current")
    l1_dir = out_dir / "layer1"
    configs = _build_l1_bundle_configs(cur, tier_prefix="", subject_role="baseline", replay_frozen=replay_frozen)
    if candidate_dir is not None:
        bjson = candidate_dir / "bundle.json"
        if bjson.exists():
            bundle = json.loads(bjson.read_text(encoding="utf-8"))
            configs.update(
                _build_l1_from_bundle_json(
                    candidate_dir,
                    bundle,
                    tier_prefix=f"{candidate_label}-",
                    subject_role="candidate",
                )
            )
        else:
            configs.update(
                _build_l1_bundle_configs(
                    candidate_dir,
                    tier_prefix=f"{candidate_label}-",
                    subject_role="candidate",
                    replay_frozen=False,
                )
            )

    manifest: dict[str, Any] = {}
    for name, cfg in configs.items():
        dest = l1_dir / name
        dest.mkdir(parents=True, exist_ok=True)
        lines = [
            "# Blind cold-reader comprehension battery",
            "",
            "You are an independent cold reader evaluating a software supervision UI for parallel coding work.",
            "Open every PNG file in this folder before answering.",
            "",
            "## Captured states in this folder",
            "",
        ]
        tier_images: dict[str, Any] = {}
        for img_entry in cfg["images"]:
            if len(img_entry) == 10:
                src, fname, mask_key, caption, method, sw, sc, cl, tags, mask_rects = img_entry
            else:
                src, fname, mask_key, caption, method, sw, sc, cl, tags = img_entry
                mask_rects = None
            w, h = process_image(src, dest / fname, mask_key=mask_key, mask_rects=mask_rects)
            lines.append(f"- `{fname}`: {caption}")
            tier_images[fname] = {
                "source": src.name,
                "dimensions": [w, h],
                "capture_method": method,
                "view_switches": sw,
                "scrolls": sc,
                "clicks": cl,
                "evidence_tags": tags,
            }
        for sl_entry in cfg["slices"]:
            if len(sl_entry) == 6:
                src, prefix, mask_key, caption, strip_tags, mask_rects = sl_entry
            else:
                src, prefix, mask_key, caption, strip_tags = sl_entry
                mask_rects = None
            parts = slice_tall_image(src, dest / prefix, mask_key=mask_key, mask_rects=mask_rects)
            names = ", ".join(f"`{p['filename']}`" for p in parts)
            lines.append(f"- {names}: {caption}")
            for idx, p in enumerate(parts, 1):
                tier_images[p["filename"]] = {
                    "source": src.name,
                    "y_bounds": p["y_bounds"],
                    "full_height": p["full_height"],
                    "viewport": p["viewport"],
                    "capture_method": "fullpage_slice_lower_bound",
                    "view_switches": 0,
                    "scroll_lower_bound": p["scroll_lower_bound"],
                    "clicks": 0,
                    "evidence_tags": strip_tags.get(idx, []),
                }
        lines.extend(["", LAYER1_QUESTIONS])
        (dest / "prompt.md").write_text("\n".join(lines), encoding="utf-8")
        layout, tier_kind, probes_map, src_pref = cfg["z5_args"]
        entry: dict[str, Any] = {
            "images": tier_images,
            "scripted_z5_path": _build_scripted_z5_path(
                layout,
                tier_kind,
                probes_map,
                source_prefix=src_pref,
                valid_capture_ids=set(tier_images.keys()),
            ),
        }
        if cfg["subject_role"] != "baseline" or cfg["base_tier"] != name:
            entry["base_tier"] = cfg["base_tier"]
            entry["subject_role"] = cfg["subject_role"]
        if "probe_required_tags" in cfg:
            entry["probe_required_tags"] = cfg["probe_required_tags"]
        if "probe_allowed_images" in cfg:
            entry["probe_allowed_images"] = cfg["probe_allowed_images"]
        manifest[name] = entry

    return manifest


def _board_layer2_entries(
    bundle_dir: Path,
    suffix: str = "",
    replay_frozen: bool = False,
    landing: dict[str, dict[int, str]] | None = None,
) -> dict[str, list[tuple[Path, str | None, str, list[tuple[int, int, int, int, int, int]] | None]]]:
    d_key = f"board_dispatch_{suffix}" if suffix else "board_dispatch"
    w_key = f"board_workspace_{suffix}" if suffix else "board_workspace"
    bjson = bundle_dir / "bundle.json"
    if bjson.exists() and not replay_frozen:
        bundle = json.loads(bjson.read_text(encoding="utf-8"))
        l2_cfg = bundle.get("layer2") or {}
        out: dict[str, list[tuple[Path, str | None, str, list[tuple[int, int, int, int, int, int]] | None]]] = {}
        for short_key, full_key in (("dispatch", d_key), ("workspace", w_key)):
            entries = []
            for item in l2_cfg.get(short_key, []):
                entries.append((
                    bundle_dir / item["file"],
                    item.get("mask_key"),
                    item["caption"],
                    _parse_mask_rects(item.get("mask_rects")),
                ))
                if landing is not None and item.get("landing") in ("dark", "light"):
                    landing.setdefault(full_key, {})[len(entries)] = item["landing"]
            if entries:
                out[full_key] = entries
        if out:
            return out

    probes = _read_metrics(bundle_dir).get("probes", {})
    if replay_frozen:
        d_sw, d_sc, d_cl = (1, 2, 1)
        w_sw, w_sc, w_cl = (1, 2, 1)
    else:
        d_sw, d_sc, d_cl = _graph_capture_costs(probes.get("queue-runs-and-graph"), fallback=(1, 2, 1))
        w_sw, w_sc, w_cl = _graph_capture_costs(probes.get("workspace-runs-and-graph"), fallback=(1, 2, 1))
    if landing is not None:
        landing.update({d_key: {1: "light", 2: "dark"}, w_key: {1: "light", 2: "dark"}})
    return {
        d_key: [
            (bundle_dir / "dispatch-dispatch-1440-light.webp", "dispatch_desktop",
             "Landing view, desktop 1440x900 light (0 steps).", None),
            (bundle_dir / "dispatch-dispatch-1440-dark.webp", "dispatch_desktop",
             "Landing view, desktop 1440x900 dark (0 steps).", None),
            (bundle_dir / "dispatch-queue-1440-light.webp", "dispatch_desktop",
             "Secondary view on arrival, desktop 1440x900 light (1 view switch, 0 scrolls).", None),
            (bundle_dir / "probe-run-1-members.webp", "dispatch_desktop",
             "Expanded list state on secondary view, desktop 1440x900 light (1 view switch + 1 click).", None),
            (bundle_dir / "probe-queue-runs-and-graph.webp", "dispatch_desktop",
             f"Graph and detail drawer view, desktop 1440x900 light ({d_sw} view switch + {d_sc} scrolls + {d_cl} click).", None),
            (bundle_dir / "dispatch-dispatch-390-light.webp", "dispatch_phone",
             "Landing view, phone 390x844 light (0 steps).", None),
        ],
        w_key: [
            (bundle_dir / "workspace-dispatch-1440-light.webp", "workspace_desktop",
             "Landing view, desktop 1440x900 light (0 steps).", None),
            (bundle_dir / "workspace-dispatch-1440-dark.webp", "workspace_desktop",
             "Landing view, desktop 1440x900 dark (0 steps).", None),
            (bundle_dir / "workspace-queue-1440-light.webp", "workspace_desktop",
             "Secondary view on arrival, desktop 1440x900 light (1 nav switch, 0 scrolls).", None),
            (bundle_dir / "probe-workspace-runs-and-graph.webp", "workspace_desktop",
             f"Graph and detail drawer view, desktop 1440x900 light ({w_sw} nav switch + {w_sc} scrolls + {w_cl} click).", None),
            (bundle_dir / "workspace-dispatch-390-light.webp", "workspace_phone",
             "Landing view, phone 390x844 light (0 steps).", None),
        ],
    }


def _render_layer2_rubric_and_schema(criteria: list[str]) -> tuple[str, str]:
    is_full = (criteria != L2_CALIBRATION_CRITERIA)
    if is_full:
        rubric_text = LAYER2_RUBRIC.replace(
            "Give ONE concise sentence of evidence",
            f"{LAYER2_CONDITION4_APPLICABILITY}\nGive ONE concise sentence of evidence",
        ) + LAYER2_CONDITION4_EXTRA_ROWS
    else:
        rubric_text = LAYER2_RUBRIC
    schema_rows = ",\n".join(
        f'      "{c}": [<1-5 or "n/a">, "<one-sentence evidence naming still(s)>"]'
        for c in criteria
    )
    schema = (
        "```json\n"
        "{\n"
        '  "scores": {\n'
        '    "<letter>": {\n'
        f"{schema_rows},\n"
        '      "slop_flags": []\n'
        "    }\n"
        "  }\n"
        "}\n"
        "```"
    )
    return rubric_text, schema


def build_layer2(
    meta_dir: Path,
    out_dir: Path,
    judges: list[str],
    seed: int | None,
    replay_key: dict[str, dict[str, str]] | None = None,
    baseline_dir: Path | None = None,
    candidate_dir: Path | None = None,
    candidate_label: str = "candidate",
    refs_dir: Path | None = None,
    replay_frozen: bool = False,
    criteria: list[str] | None = None,
    extras: dict[str, Any] | None = None,
) -> tuple[dict[str, dict[str, str]], dict[str, int], list[str]]:
    cur = baseline_dir or (meta_dir / "current")
    refs = refs_dir or (meta_dir / "references")
    l2_dir = out_dir / "layer2"
    active_criteria = list(criteria) if criteria is not None else (
        L2_CANDIDATE_CRITERIA if candidate_dir is not None else L2_CALIBRATION_CRITERIA
    )

    subjects: dict[str, list[tuple[Path, str | None, str, list[tuple[int, int, int, int, int, int]] | None]]] = {}
    landing: dict[str, dict[int, str]] = {}
    subjects.update(_board_layer2_entries(cur, suffix="", replay_frozen=replay_frozen, landing=landing))
    if candidate_dir is not None:
        subjects.update(_board_layer2_entries(candidate_dir, suffix=candidate_label, replay_frozen=False, landing=landing))
    subjects.update({
        "github_projects": [
            (refs / "github-projects-hierarchy-view.webp", None,
             "Table view, desktop dark.", None),
        ],
        "paradev": [
            (refs / "paradev-workspaces-list-grouped-by-state.webp", None,
             "Workspaces list view, desktop dark.", None),
        ],
        "devin": [
            (refs / "devin-all-bots-list-grouped-by-bot.webp", None,
             "Sessions list view, desktop light.", None),
        ],
        "buildkite": [
            (refs / "buildkite-canvas-groups-auto-expanded.webp", None,
             "Execution graph view, desktop light.", None),
            (refs / "buildkite-queue-metrics.webp", None,
             "Queue metrics view, desktop light.", None),
        ],
        "linear": [
            (refs / "linear-initiatives-list.webp", None,
             "Initiatives list view, desktop dark.", None),
            (refs / "linear-timeline-project-dependencies.webp", None,
             "Timeline view, desktop dark.", None),
        ],
        "plane": [
            (refs / "plane-initiative-overview.webp", None,
             "Initiative overview, desktop light.", None),
        ],
        "github_copilot": [
            (refs / "github-copilot-app-project-overview.webp", None,
             "Project overview pane, dark.", None),
        ],
        "datadog": [
            (refs / "datadog-ci-critical-path-dashboard.webp", None,
             "Dashboard view, desktop light.", None),
            (refs / "datadog-ci-critical-path-trace.webp", "datadog_trace",
             "Execution trace view, desktop light.", None),
        ],
        "jira_plans": [
            (refs / "jira-plans-program-board.webp", "jira_plans",
             "Program board view, desktop light.", None),
        ],
        "airflow": [
            (refs / "airflow-hitl-required-action.webp", "airflow_hitl",
             "Graph and task detail view, desktop light.", None),
        ],
        "dagster": [
            (refs / "dagster-asset-lineage-collapsed-groups.webp", "dagster_lineage",
             "Dependency graph view, desktop light.", None),
            (refs / "dagster-catalog-group-by-health.webp", None,
             "Asset catalog view, desktop light.", None),
        ],
    })

    presenting = extras is not None and bool(extras.get("presentation"))
    marked_specs = _resolve_marks(subjects, extras, landing) if presenting else {}

    rng = random.Random(seed) if seed is not None else random.SystemRandom()
    alphabet = list("BCDFGHJKMNPQRSTVWXZ")
    key: dict[str, dict[str, str]] = {}

    if replay_key is not None:
        judge_list = list(replay_key.keys())
        expected_subjects = set(subjects.keys())
        for j, mapping in replay_key.items():
            if set(mapping.values()) != expected_subjects:
                raise SystemExit(
                    f"Replay key for judge {j!r} has subjects {sorted(mapping.values())}, "
                    f"expected {sorted(expected_subjects)}"
                )
    else:
        judge_list = judges

    rubric_text, schema_text = _render_layer2_rubric_and_schema(active_criteria)

    for judge in judge_list:
        if replay_key is not None:
            pairs = list(replay_key[judge].items())
        else:
            letters = rng.sample(alphabet, len(subjects))
            order = list(subjects.keys())
            rng.shuffle(order)
            pairs = list(zip(letters, order))

        dest = l2_dir / judge
        dest.mkdir(parents=True, exist_ok=True)
        key[judge] = {}
        subj_lines: list[str] = []
        marked_lines: dict[str, list[tuple[str, str]]] = {}
        for letter, name in pairs:
            key[judge][letter] = name
            subj_lines.append(f"## Subject {letter}\n")
            for idx, (src, mask_key, caption, mask_rects) in enumerate(subjects[name], 1):
                fname = f"{letter}-{idx}.png"
                process_image(src, dest / fname, mask_key=mask_key, mask_rects=mask_rects)
                subj_lines.append(f"- `{fname}`: {caption}")
            for extra_idx, (orig_idx, marks) in enumerate(marked_specs.get(name, []), len(subjects[name]) + 1):
                fname = f"{letter}-{extra_idx}.png"
                with Image.open(subjects[name][orig_idx - 1][0]) as orig, Image.open(dest / f"{letter}-{orig_idx}.png") as shown:
                    scale = shown.width / orig.width
                pp.draw_marks(dest / f"{letter}-{orig_idx}.png", dest / fname, marks, scale)
                subj_lines.append(f"- `{fname}`: Same view as `{letter}-{orig_idx}.png` with numbered region marks ({_mark_ranges(marks)}).")
                marked_lines.setdefault(letter, []).append((f"{letter}-{orig_idx}.png", fname))
            subj_lines.append("")

        judge_rubric, judge_schema = rubric_text, schema_text
        if presenting:
            judge_pairs = pp.board_pairs(key[judge])
            extras.setdefault("pairs", {})[judge] = judge_pairs
            anchor_names = pp.write_negative_anchors(dest, extras.get("anchors") or [])
            judge_rubric = pp.presentation_section(judge_pairs, marked_lines, anchor_names, extras.get("anchors") or []) + "\n" + rubric_text
            judge_schema = schema_text.replace('{\n  "scores"', "{\n" + pp.presentation_schema(bool(judge_pairs)) + '  "scores"', 1)

        body = f"""# Blind comparative UX judging: meta-work organization and visibility

You are one of three independent judges from distinct model families evaluating software interfaces for supervising concurrent engineering work across multiple initiatives.

Rules:
- Read ONLY the files in this folder (`judge.md` and the PNG stills). Do not inspect any repository files, JSON files, or parent directories.
- Open every PNG still in this folder before scoring.
- Judge ONLY what the stills visibly show. Do not guess product names, and do not reward or penalize any subject for brand reputation.
- Every subject is assigned a random letter in random order.

{judge_rubric}
Reply with JSON only, no prose before or after, in this exact shape:
{judge_schema}

{chr(10).join(subj_lines)}"""
        (dest / "judge.md").write_text(body, encoding="utf-8")

    still_counts = {name: len(entries) + len(marked_specs.get(name, [])) for name, entries in subjects.items()}
    return key, still_counts, active_criteria


def _mark_ranges(marks: list[dict[str, Any]]) -> str:
    parts = []
    for kind, word in (("pane", "panes"), ("card", "cards")):
        ids = [m["id"] for m in marks if m["kind"] == kind]
        if ids:
            parts.append(f"{ids[0]}-{ids[-1]} are {word}" if len(ids) > 1 else f"{ids[0]} is a {kind}")
    return ", ".join(parts)


def _resolve_marks(
    subjects: dict[str, list[tuple[Path, str | None, str, list[tuple[int, int, int, int, int, int]] | None]]],
    extras: dict[str, Any],
    landing: dict[str, dict[int, str]],
) -> dict[str, list[tuple[int, list[dict[str, Any]]]]]:
    recorded: dict[str, dict[str, list[dict[str, Any]]]] = extras.get("replay_marks") or {}
    perception = extras.get("perception")
    resolved: dict[str, dict[str, list[dict[str, Any]]]] = {}
    specs: dict[str, list[tuple[int, list[dict[str, Any]]]]] = {}
    for name, entries in subjects.items():
        if not pp.is_board(name):
            continue
        if not landing.get(name):
            raise SystemExit(
                f"No landing stills for {name}: give its desktop landing captures \"landing\": \"light\" or \"dark\" "
                "in bundle.json layer2"
            )
        for idx, (src, _mk, _caption, _mr) in enumerate(entries, 1):
            theme = landing[name].get(idx)
            if theme is None:
                continue
            marks = recorded.get(name, {}).get(str(idx))
            if marks is None and perception is not None:
                with Image.open(src) as im:
                    marks = pp.marks_from_perception(perception, name, im.size, theme)
            if not marks:
                raise SystemExit(
                    f"No region marks for {name} still {idx} ({src.name}): pass --perception with a {theme} landing "
                    "view of this layout at the still's size for both the candidate and the baseline"
                )
            resolved.setdefault(name, {})[str(idx)] = marks
            specs.setdefault(name, []).append((idx, marks))
    extras["marks"] = resolved
    return specs


def prepare_out_dir(out_dir: Path, force: bool, is_replay: bool = False) -> None:
    if out_dir.exists() and any(out_dir.iterdir()):
        existing_replies = sorted(
            p.name for p in out_dir.iterdir()
            if p.is_file() and (p.name.startswith("layer1-") or p.name.startswith("layer2-")) and p.suffix == ".json"
        )
        if existing_replies and not is_replay:
            raise SystemExit(
                f"Refusing to overwrite {out_dir}: scored reply files exist "
                f"({', '.join(existing_replies[:4])}{'...' if len(existing_replies) > 4 else ''}). "
                "A randomized rebuild would mismatch key.json against existing replies; use a fresh output directory."
            )
        if not force:
            raise SystemExit(
                f"Output directory {out_dir} already exists and is non-empty. "
                "Use a fresh directory (or pass --force to wipe stale packets first)."
            )
        for sub in ("layer1", "layer2", "glance"):
            p = out_dir / sub
            if p.exists():
                shutil.rmtree(p)
        for fname in ("key.json", "manifest.json"):
            p = out_dir / fname
            if p.exists():
                p.unlink()
    out_dir.mkdir(parents=True, exist_ok=True)


def _round_extras(args: argparse.Namespace, replay_round: dict[str, Any] | None, has_candidate: bool) -> dict[str, Any]:
    extras: dict[str, Any] = {"presentation": has_candidate}
    if has_candidate:
        if replay_round is not None:
            extras["replay_marks"] = replay_round.get("marks") or {}
        elif args.perception is None:
            raise SystemExit("A candidate round under the #525 panel needs --perception for its region marks (see calibration/README.md)")
        if args.perception is not None:
            extras["perception"] = json.loads(args.perception.read_text(encoding="utf-8"))
        recorded = (replay_round or {}).get("negative_anchors_spec")
        if args.negative_anchors is not None:
            spec = args.negative_anchors
        elif recorded:
            spec = args.meta_dir / recorded
        else:
            spec = Path(__file__).resolve().parent / "negative-anchors.json"
        extras["anchors"] = pp.load_negative_anchors(args.meta_dir, spec)
        extras["anchors_spec"] = spec
    if replay_round is not None and replay_round.get("glance") and args.g1_dir is None:
        raise SystemExit("This round has a glance tier: pass the same --g1-dir to replay it")
    if args.g1_dir is not None:
        extras["g1"] = pp.g1_truth(args.g1_dir)
        extras["glance"] = pp.build_glance(args.g1_dir, args.out_dir, extras["g1"])
    return extras


def _rel(path: Path, meta_dir: Path) -> str:
    try:
        return str(path.resolve().relative_to(meta_dir.resolve()))
    except ValueError:
        return str(path)


def _round_record(args: argparse.Namespace, extras: dict[str, Any], judges: list[str], replay_round: dict[str, Any] | None) -> dict[str, Any]:
    if replay_round is not None and replay_round.get("panel"):
        seats = replay_round["panel"]
    else:
        seats = panel.round_panel(judges)
    record: dict[str, Any] = {"protocol": panel.PROTOCOL, "panel": seats}
    if extras.get("marks"):
        record["marks"] = extras["marks"]
    if extras.get("pairs"):
        record["pairs"] = extras["pairs"]
    if extras.get("anchors"):
        record["negative_anchors_spec"] = _rel(extras["anchors_spec"], args.meta_dir)
        record["negative_anchors"] = [{"still": a["still"], "layout": a["layout"]} for a in extras["anchors"]]
    if extras.get("g1"):
        g1 = extras["g1"]
        record["g1"] = {
            "first": g1.get("first"),
            "seed": g1.get("seed"),
            "cutoff_s": panel.G1_CUTOFF_S,
            "layouts": {layout: {"waiting": g1["layouts"][layout]["waiting"]} for layout in ("dispatch", "workspace")},
        }
        record["glance"] = extras["glance"]
    return record


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("meta_dir", type=Path)
    parser.add_argument("out_dir", type=Path)
    parser.add_argument("--judges", nargs="+", default=panel.seat_ids(panel.LAYER2_SEATS))
    parser.add_argument("--seed", type=int, default=None)
    parser.add_argument("--key", type=Path, default=None, help="Replay exact judge letter assignments from an existing key.json")
    parser.add_argument("--candidate-dir", type=Path, default=None, help="Optional candidate capture directory for same-round baseline-vs-candidate judging")
    parser.add_argument("--candidate-label", type=str, default="candidate", help="Identifier suffix/prefix for candidate subjects (default: candidate)")
    parser.add_argument("--round-manifest", type=Path, default=None, help="Optional JSON manifest with baseline_dir, candidate_dir, candidate_label, and references_dir")
    parser.add_argument("--full-condition4", action="store_true", help="Emit all 22 Condition 4 criteria in Layer 2 judge packets even without --candidate-dir")
    parser.add_argument("--force", action="store_true", help="Remove existing layer1/layer2/glance/key/manifest in out_dir before writing (refused if reply JSONs exist for a randomized round)")
    parser.add_argument("--perception", type=Path, default=None, help="perception.json from perception.py; its landing views give the Layer 2 region marks")
    parser.add_argument("--g1-dir", type=Path, default=None, help="G1 stills (<layout>-1920-dark.webp) and the truth.json g1_variant.py wrote, for the glance tier and the owner's look")
    parser.add_argument("--negative-anchors", type=Path, default=None, help="Owner-failed G1 stills and words pinned in every judge packet (default: calibration/negative-anchors.json)")
    args = parser.parse_args()

    if args.key is not None and args.seed is not None:
        raise SystemExit("Cannot combine --key and --seed.")
    if args.key is None and sorted(args.judges) != sorted(panel.seat_ids(panel.LAYER2_SEATS)):
        raise SystemExit(f"A new round seats the #525 Layer 2 panel {panel.seat_ids(panel.LAYER2_SEATS)}, not {args.judges}")

    baseline_dir: Path | None = None
    candidate_dir: Path | None = args.candidate_dir
    candidate_label: str = args.candidate_label.strip() or "candidate"
    refs_dir: Path | None = None
    if args.round_manifest is not None:
        rm = json.loads(args.round_manifest.read_text(encoding="utf-8"))
        base_parent = args.round_manifest.parent
        if rm.get("baseline_dir"):
            p = Path(rm["baseline_dir"])
            baseline_dir = p if p.is_absolute() else (base_parent / p)
        if rm.get("candidate_dir"):
            p = Path(rm["candidate_dir"])
            candidate_dir = p if p.is_absolute() else (base_parent / p)
        if rm.get("candidate_label"):
            candidate_label = str(rm["candidate_label"]).strip() or "candidate"
        if rm.get("references_dir"):
            p = Path(rm["references_dir"])
            refs_dir = p if p.is_absolute() else (base_parent / p)

    replay_key: dict[str, dict[str, str]] | None = None
    replay_round: dict[str, Any] | None = None
    if args.key is not None:
        replay_key = json.loads(args.key.read_text(encoding="utf-8"))
        sibling = args.key.parent / "manifest.json"
        if sibling.exists():
            replay_round = json.loads(sibling.read_text(encoding="utf-8")).get("_round")
    legacy = replay_key is not None and replay_round is None
    if args.round_manifest is not None:
        rm_paths = json.loads(args.round_manifest.read_text(encoding="utf-8"))
        rm_perception, rm_g1 = rm_paths.get("perception"), rm_paths.get("g1_dir")
        if rm_perception and args.perception is None:
            p = Path(rm_perception)
            args.perception = p if p.is_absolute() else (args.round_manifest.parent / p)
        if rm_g1 and args.g1_dir is None:
            p = Path(rm_g1)
            args.g1_dir = p if p.is_absolute() else (args.round_manifest.parent / p)
    if legacy and (args.perception or args.g1_dir or args.negative_anchors):
        raise SystemExit("This key replays a round built before the #525 panel; --perception, --g1-dir and --negative-anchors do not apply")

    replay_frozen = legacy and candidate_dir is None and baseline_dir is None and not args.full_condition4
    prepare_out_dir(args.out_dir, args.force, is_replay=(replay_key is not None))
    manifest = build_layer1(
        args.meta_dir,
        args.out_dir,
        baseline_dir=baseline_dir,
        candidate_dir=candidate_dir,
        candidate_label=candidate_label,
        replay_frozen=replay_frozen,
    )
    want_criteria = L2_CANDIDATE_CRITERIA if (candidate_dir is not None or args.full_condition4) else L2_CALIBRATION_CRITERIA
    extras = None if legacy else _round_extras(args, replay_round, candidate_dir is not None)
    key, l2_still_counts, active_criteria = build_layer2(
        args.meta_dir,
        args.out_dir,
        args.judges,
        args.seed,
        replay_key=replay_key,
        baseline_dir=baseline_dir,
        candidate_dir=candidate_dir,
        candidate_label=candidate_label,
        refs_dir=refs_dir,
        replay_frozen=replay_frozen,
        criteria=want_criteria,
        extras=extras,
    )
    l2_meta: dict[str, Any] = {"subject_still_counts": l2_still_counts}
    if active_criteria != L2_CALIBRATION_CRITERIA:
        l2_meta["criteria"] = active_criteria
    manifest["_layer2"] = l2_meta
    if extras is not None:
        manifest["_round"] = _round_record(args, extras, sorted(key.keys()), replay_round)
    (args.out_dir / "key.json").write_text(json.dumps(key, indent=2) + "\n", encoding="utf-8")
    (args.out_dir / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    print(f"Built Layer 1 and Layer 2 packets in {args.out_dir} ({len(active_criteria)} Layer 2 criteria)")


if __name__ == "__main__":
    main()
