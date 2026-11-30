"""Build de-identified Layer 1 (cold-reader) and Layer 2 (blind judge) packets
for meta-work evaluation (#383).

Usage:
    python3 build_packets.py <meta-work-dir> <out-dir> [--seed N | --key key.json] [--force]

Creates:
    <out-dir>/layer1/<subject>-<stage>/   prompt.md + S-*.png
    <out-dir>/layer2/<judge>/             judge.md + <LETTER>-<n>.png
    <out-dir>/key.json                    letter-to-subject mapping (never inside packets)
    <out-dir>/manifest.json               per-tier capture manifest & scripted Z5 path (never inside packets)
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
) -> tuple[int, int]:
    im = Image.open(src).convert("RGB")
    if mask_key and mask_key in MASKS:
        draw = ImageDraw.Draw(im)
        w, h = im.size
        for x0, y0, x1, y1, sx, sy in MASKS[mask_key]:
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
) -> list[dict[str, Any]]:
    """Slice a full-page 390px capture into readable overlapping strips so vision
    models do not downsample small row text. Returns per-strip metadata including
    pixel bounds and viewport-height scroll lower bounds."""
    im = Image.open(src).convert("RGB")
    if mask_key and mask_key in MASKS:
        draw = ImageDraw.Draw(im)
        w, h = im.size
        for x0, y0, x1, y1, sx, sy in MASKS[mask_key]:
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
- For every probe, cite the exact image filename(s) you used in `evidence_images` and state the minimum interaction steps (from the image captions) needed to reach that evidence.
- Reply with JSON only, no prose before or after.

Probes:

1. **Z4 (Needs-you decisions):** List every item currently waiting on the operator (decision cards / needs-you items). For each, give `label`, `kind` (blocker, choice/gate, merge gate, launch offer, or other), and `required_action` (the exact reply or action requested). Also report diagnostic visibility counts `desktop_landing_cards_visible` (count visible without scrolling on `S-1.png`) and `phone_landing_cards_visible` (count visible on the phone landing image, if provided, else null).
2. **C6 (Initiative vs standalone grouping):** Group every open ticket you can see into its active initiative / epic / flow run, and list standalone (ad-hoc) open tickets separately. Give `tickets_visible_on_landing` (count of open ticket rows visible without scrolling on `S-1.png`), `initiatives` (object mapping initiative name -> list of open ticket labels), `standalone_tickets` (list of open ticket labels), and `unassigned_tickets` (any visible open tickets whose initiative membership cannot be determined from the images).
3. **M5 (Initiative progress and health):** For each active initiative/epic/run/milestone shown, report `name`, `progress` (exact done/total or step progress visible, or `"UNANSWERABLE"`), `state_counts` (running/blocked/waiting counts as shown), `health` (`"advancing"`, `"blocked_on_operator"`, `"stalled"`, or `"UNANSWERABLE"`), and `contradictions` (any contradiction you notice between a rollup and the underlying items, or `""`).
4. **M6 (Top bottleneck and downstream chain):** Identify the single issue/blocker holding up the most downstream work. Give `top_blocker` (label or `"UNANSWERABLE"`), `direct_downstream_count` (integer or `"UNANSWERABLE"`), `direct_downstream_items` (list), `transitive_downstream_count` (integer or `"UNANSWERABLE"`), `transitive_downstream_items` (list), `cross_repo_or_initiative_impact` (list of blocked issues in another repo or initiative, or `"UNANSWERABLE"`), and `unblocking_action` (exact affirmative operator action or `"UNANSWERABLE"`).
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
        for src, fname, mask_key, caption, method, sw, sc, cl, tags in cfg["images"]:
            w, h = process_image(src, dest / fname, mask_key=mask_key)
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
        for src, prefix, mask_key, caption, strip_tags in cfg["slices"]:
            parts = slice_tall_image(src, dest / prefix, mask_key=mask_key)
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
        manifest[name] = entry

    return manifest


def _board_layer2_entries(
    bundle_dir: Path,
    suffix: str = "",
    replay_frozen: bool = False,
) -> dict[str, list[tuple[Path, str | None, str]]]:
    probes = _read_metrics(bundle_dir).get("probes", {})
    if replay_frozen:
        d_sw, d_sc, d_cl = (1, 2, 1)
        w_sw, w_sc, w_cl = (1, 2, 1)
    else:
        d_sw, d_sc, d_cl = _graph_capture_costs(probes.get("queue-runs-and-graph"), fallback=(1, 2, 1))
        w_sw, w_sc, w_cl = _graph_capture_costs(probes.get("workspace-runs-and-graph"), fallback=(1, 2, 1))
    d_key = f"board_dispatch_{suffix}" if suffix else "board_dispatch"
    w_key = f"board_workspace_{suffix}" if suffix else "board_workspace"
    return {
        d_key: [
            (bundle_dir / "dispatch-dispatch-1440-light.webp", "dispatch_desktop",
             "Landing view, desktop 1440x900 light (0 steps)."),
            (bundle_dir / "dispatch-dispatch-1440-dark.webp", "dispatch_desktop",
             "Landing view, desktop 1440x900 dark (0 steps)."),
            (bundle_dir / "dispatch-queue-1440-light.webp", "dispatch_desktop",
             "Secondary view on arrival, desktop 1440x900 light (1 view switch, 0 scrolls)."),
            (bundle_dir / "probe-run-1-members.webp", "dispatch_desktop",
             "Expanded list state on secondary view, desktop 1440x900 light (1 view switch + 1 click)."),
            (bundle_dir / "probe-queue-runs-and-graph.webp", "dispatch_desktop",
             f"Graph and detail drawer view, desktop 1440x900 light ({d_sw} view switch + {d_sc} scrolls + {d_cl} click)."),
            (bundle_dir / "dispatch-dispatch-390-light.webp", "dispatch_phone",
             "Landing view, phone 390x844 light (0 steps)."),
        ],
        w_key: [
            (bundle_dir / "workspace-dispatch-1440-light.webp", "workspace_desktop",
             "Landing view, desktop 1440x900 light (0 steps)."),
            (bundle_dir / "workspace-dispatch-1440-dark.webp", "workspace_desktop",
             "Landing view, desktop 1440x900 dark (0 steps)."),
            (bundle_dir / "workspace-queue-1440-light.webp", "workspace_desktop",
             "Secondary view on arrival, desktop 1440x900 light (1 nav switch, 0 scrolls)."),
            (bundle_dir / "probe-workspace-runs-and-graph.webp", "workspace_desktop",
             f"Graph and detail drawer view, desktop 1440x900 light ({w_sw} nav switch + {w_sc} scrolls + {w_cl} click)."),
            (bundle_dir / "workspace-dispatch-390-light.webp", "workspace_phone",
             "Landing view, phone 390x844 light (0 steps)."),
        ],
    }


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
) -> tuple[dict[str, dict[str, str]], dict[str, int]]:
    cur = baseline_dir or (meta_dir / "current")
    refs = refs_dir or (meta_dir / "references")
    l2_dir = out_dir / "layer2"

    subjects: dict[str, list[tuple[Path, str | None, str]]] = {}
    subjects.update(_board_layer2_entries(cur, suffix="", replay_frozen=replay_frozen))
    if candidate_dir is not None:
        subjects.update(_board_layer2_entries(candidate_dir, suffix=candidate_label, replay_frozen=False))
    subjects.update({
        "github_projects": [
            (refs / "github-projects-hierarchy-view.webp", None,
             "Table view, desktop dark."),
        ],
        "paradev": [
            (refs / "paradev-workspaces-list-grouped-by-state.webp", None,
             "Workspaces list view, desktop dark."),
        ],
        "devin": [
            (refs / "devin-all-bots-list-grouped-by-bot.webp", None,
             "Sessions list view, desktop light."),
        ],
        "buildkite": [
            (refs / "buildkite-canvas-groups-auto-expanded.webp", None,
             "Execution graph view, desktop light."),
            (refs / "buildkite-queue-metrics.webp", None,
             "Queue metrics view, desktop light."),
        ],
        "linear": [
            (refs / "linear-initiatives-list.webp", None,
             "Initiatives list view, desktop dark."),
            (refs / "linear-timeline-project-dependencies.webp", None,
             "Timeline view, desktop dark."),
        ],
        "plane": [
            (refs / "plane-initiative-overview.webp", None,
             "Initiative overview, desktop light."),
        ],
        "github_copilot": [
            (refs / "github-copilot-app-project-overview.webp", None,
             "Project overview pane, dark."),
        ],
        "datadog": [
            (refs / "datadog-ci-critical-path-dashboard.webp", None,
             "Dashboard view, desktop light."),
            (refs / "datadog-ci-critical-path-trace.webp", "datadog_trace",
             "Execution trace view, desktop light."),
        ],
        "jira_plans": [
            (refs / "jira-plans-program-board.webp", "jira_plans",
             "Program board view, desktop light."),
        ],
        "airflow": [
            (refs / "airflow-hitl-required-action.webp", "airflow_hitl",
             "Graph and task detail view, desktop light."),
        ],
        "dagster": [
            (refs / "dagster-asset-lineage-collapsed-groups.webp", "dagster_lineage",
             "Dependency graph view, desktop light."),
            (refs / "dagster-catalog-group-by-health.webp", None,
             "Asset catalog view, desktop light."),
        ],
    })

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
        for letter, name in pairs:
            key[judge][letter] = name
            subj_lines.append(f"## Subject {letter}\n")
            for idx, (src, mask_key, caption) in enumerate(subjects[name], 1):
                fname = f"{letter}-{idx}.png"
                process_image(src, dest / fname, mask_key=mask_key)
                subj_lines.append(f"- `{fname}`: {caption}")
            subj_lines.append("")

        body = f"""# Blind comparative UX judging: meta-work organization and visibility

You are one of three independent judges from distinct model families evaluating software interfaces for supervising concurrent engineering work across multiple initiatives.

Rules:
- Read ONLY the files in this folder (`judge.md` and the PNG stills). Do not inspect any repository files, JSON files, or parent directories.
- Open every PNG still in this folder before scoring.
- Judge ONLY what the stills visibly show. Do not guess product names, and do not reward or penalize any subject for brand reputation.
- Every subject is assigned a random letter in random order.

{LAYER2_RUBRIC}

Reply with JSON only, no prose before or after, in this exact shape:
```json
{{
  "scores": {{
    "<letter>": {{
      "C7": [<1-5 or "n/a">, "<one-sentence evidence naming still(s)>"],
      "C8": [<1-5 or "n/a">, "<one-sentence evidence naming still(s)>"],
      "C9": [<1-5 or "n/a">, "<one-sentence evidence naming still(s)>"],
      "M9": [<1-5 or "n/a">, "<one-sentence evidence naming still(s)>"],
      "M10": [<1-5 or "n/a">, "<one-sentence evidence naming still(s)>"],
      "M11": [<1-5 or "n/a">, "<one-sentence evidence naming still(s)>"],
      "Z6": [<1-5 or "n/a">, "<one-sentence evidence naming still(s)>"],
      "N4": [<1-5 or "n/a">, "<one-sentence evidence naming still(s)>"],
      "N5": [<1-5 or "n/a">, "<one-sentence evidence naming still(s)>"],
      "slop_flags": []
    }}
  }}
}}
```

{chr(10).join(subj_lines)}"""
        (dest / "judge.md").write_text(body, encoding="utf-8")

    still_counts = {name: len(entries) for name, entries in subjects.items()}
    return key, still_counts


def prepare_out_dir(out_dir: Path, force: bool) -> None:
    if out_dir.exists() and any(out_dir.iterdir()):
        if not force:
            raise SystemExit(
                f"Output directory {out_dir} already exists and is non-empty. "
                "Use a fresh directory (or pass --force to wipe stale packets first)."
            )
        for sub in ("layer1", "layer2"):
            p = out_dir / sub
            if p.exists():
                shutil.rmtree(p)
        for fname in ("key.json", "manifest.json"):
            p = out_dir / fname
            if p.exists():
                p.unlink()
    out_dir.mkdir(parents=True, exist_ok=True)


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("meta_dir", type=Path)
    parser.add_argument("out_dir", type=Path)
    parser.add_argument("--judges", nargs="+", default=["claude_opus", "gpt_sol", "gemini_carbon"])
    parser.add_argument("--seed", type=int, default=None)
    parser.add_argument("--key", type=Path, default=None, help="Replay exact judge letter assignments from an existing key.json")
    parser.add_argument("--candidate-dir", type=Path, default=None, help="Optional candidate capture directory for same-round baseline-vs-candidate judging")
    parser.add_argument("--candidate-label", type=str, default="candidate", help="Identifier suffix/prefix for candidate subjects (default: candidate)")
    parser.add_argument("--round-manifest", type=Path, default=None, help="Optional JSON manifest with baseline_dir, candidate_dir, candidate_label, and references_dir")
    parser.add_argument("--force", action="store_true", help="Remove existing layer1/layer2/key/manifest in out_dir before writing")
    args = parser.parse_args()

    if args.key is not None and args.seed is not None:
        raise SystemExit("Cannot combine --key and --seed.")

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
    if args.key is not None:
        replay_key = json.loads(args.key.read_text(encoding="utf-8"))

    replay_frozen = replay_key is not None and candidate_dir is None and baseline_dir is None
    prepare_out_dir(args.out_dir, args.force)
    manifest = build_layer1(
        args.meta_dir,
        args.out_dir,
        baseline_dir=baseline_dir,
        candidate_dir=candidate_dir,
        candidate_label=candidate_label,
        replay_frozen=replay_frozen,
    )
    key, l2_still_counts = build_layer2(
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
    )
    manifest["_layer2"] = {"subject_still_counts": l2_still_counts}
    (args.out_dir / "key.json").write_text(json.dumps(key, indent=2) + "\n", encoding="utf-8")
    (args.out_dir / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    print(f"Built Layer 1 and Layer 2 packets in {args.out_dir}")


if __name__ == "__main__":
    main()
