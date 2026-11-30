#!/usr/bin/env python3
"""Audit all 12 Iteration 1 Automated Gates + non-regression checks on mockup captures
and emit metrics.json, gates.json, and bundle.json for build_packets.py."""

from __future__ import annotations

import itertools
import json
import sys
from pathlib import Path
from typing import Any


def count_switches(seq: list[str]) -> int:
    return sum(1 for a, b in itertools.pairwise(seq) if a != b)


def count_pieces(seq: list[str]) -> dict[str, int]:
    pieces: dict[str, int] = {}
    prev = None
    for x in seq:
        if x != prev:
            pieces[x] = pieces.get(x, 0) + 1
        prev = x
    return pieces


def brand_mask_rect(brand_box: dict[str, int] | None, pad: int = 3) -> list[list[int]]:
    if not brand_box:
        return []
    x0 = max(0, brand_box["x"] - pad)
    y0 = max(0, brand_box["y"] - pad)
    x1 = brand_box["x"] + brand_box["w"] + pad
    y1 = brand_box["y"] + brand_box["h"] + pad
    sx = x1 + 4
    sy = y0 + max(2, (y1 - y0) // 2)
    return [[x0, y0, x1, y1, sx, sy]]


def main() -> None:
    out_dir = Path(sys.argv[1])
    report = json.loads((out_dir / "report.json").read_text(encoding="utf-8"))
    stills = report["stills"]
    probes = report["probes"]

    gates: dict[str, dict[str, Any]] = {}
    all_pass = True

    for layout in ("dispatch", "workspace"):
        s1440l = stills[f"{layout}-dispatch-1440-light"]
        s1440d = stills[f"{layout}-dispatch-1440-dark"]
        s1280l = stills[f"{layout}-dispatch-1280-light"]
        s390l = stills[f"{layout}-dispatch-390-light"]
        q1440l = stills[f"{layout}-queue-1440-light"]
        q1280l = stills[f"{layout}-queue-1280-light"]
        z1 = probes[f"z1-{layout}"]
        p390 = probes[f"phone-issues-{layout}"]
        gr = probes[f"graph-{layout}"]

        t_sw = count_switches(s1440l["tickets"]["initOrderAll"])
        t_pieces = count_pieces(s1440l["tickets"]["initOrderAll"])
        pr_sw = count_switches(s1440l["prs"]["initOrderAll"])
        pr_pieces = count_pieces(s1440l["prs"]["initOrderAll"])

        c1_pass = (t_sw <= 5 and all(v == 1 for v in t_pieces.values()) and pr_sw <= 5 and all(v == 1 for v in pr_pieces.values()))
        c2_pass = (
            s1440l["tickets"]["parentChipsInDom"] == 6
            and s1440l["tickets"]["parentChipsShown"] >= 4
            and z1.get("expanded_parent_chips_shown") == 6
            and s1440l["prs"]["allRepoQualified"] is True
        )
        c3_pass = all(z1["groupby_row_counts"].get(k) == 13 for k in ("initiative", "state", "repo"))
        c4_pass = (
            s1440l["tickets"]["groupsShown"] == 6
            and z1["expanded_groups_tickets_shown"] == 13
            and z1.get("fold_healthy_preserves_interrupt_groups") is True
        )
        c5_pass = (
            s1440l["tickets"]["groupsShown"] == stills["dispatch-dispatch-1440-light"]["tickets"]["groupsShown"]
            and s1440l["initiatives"]["rows"] == stills["dispatch-dispatch-1440-light"]["initiatives"]["rows"]
            and s1440l["tickets"]["parentChipsShown"] == stills["dispatch-dispatch-1440-light"]["tickets"]["parentChipsShown"]
            and z1.get("expanded_parent_chips_shown") == 6
        )
        m1_pass = (s1440l["initiatives"]["rows"] == 6 and s1440l["initiatives"]["inView"] == 6)
        m2_pass = (
            "widgets#103" in s1440l["bottleneckText"]
            and "5 direct" in s1440l["bottleneckText"]
            and "6 total" in s1440l["bottleneckText"]
            and "ledger#58" in s1440l["bottleneckText"]
            and s1440l["cards"]["labels"][0] == "widgets#103"
        )
        m3_pass = (
            "13/14 slots (1 free)" in s1440l["telemetry"]
            and "6 running" in s1440l["telemetry"]
            and "13 running" not in s1440l["telemetry"]
            and "13/14" in s1440l["initiatives"]["slotLegend"]
            and "4 person" in s1440l["waitingText"]
            and "11 dep" in s1440l["waitingText"]
            and "12 slot" in s1440l["waitingText"]
        )
        off = s1440l["initiatives"].get("offlineMode") or {}
        m4_pass = (
            off.get("shown") is True
            and off.get("inView") is True
            and "Offline mode" in (off.get("nameText") or "")
            and "Stalled" in (off.get("healthText") or "")
            and "6h" in (off.get("healthText") or "")
            and "no card" in (off.get("attentionText") or "").lower()
            and off.get("hasOpenCard") is False
        )
        z1_pass = (
            z1["recorded_z1_trace"] is True
            and z1["reachable"] is True
            and z1["view_switches"] == 0
            and z1["clicks"] <= 2
            and z1["mentions_run"] is True
            and z1["selection_preserved"] is True
        )
        z2_pass = (
            (q1440l["graph"]["summaryInView"] if q1440l.get("graph") else 0) >= 6
            and (q1280l["graph"]["summaryInView"] if q1280l.get("graph") else 0) >= 6
            and len(gr["trace"]["downstreamNodes"]) == 6
        )
        z3_pass = (
            s1440l["cards"]["inView"] == 4
            and s1280l["cards"]["inView"] == 4
            and s390l["cards"]["inView"] == 4
            and z1["needs_you_reachable_in_detail"] is True
            and p390["taps"] <= 1
            and p390["ticketsInView"] > 0
            and not s390l["sideways"]
        )
        u1_pass = (
            not s1440l["pageScroll"] and not s1440l["sideways"]
            and not s1440d["pageScroll"] and not s1440d["sideways"]
            and not s1280l["pageScroll"] and not s1280l["sideways"]
        )
        n1_pass = (
            s1440l["n1"]["gradients"] == 0 and s1440l["n1"]["shadows"] == 0
            and s1440d["n1"]["gradients"] == 0 and s1440d["n1"]["shadows"] == 0
        )
        g11_pass = (
            s1440l["contrast"]["min"] >= 4.5
            and s1440d["contrast"]["min"] >= 4.5
        )
        csp_pass = (
            len(report["consoleErrors"]) == 0
            and len(report["externalRequests"]) == 0
        )

        lg = {
            "C1": {"pass": c1_pass, "ticketSwitches": t_sw, "ticketPieces": t_pieces, "prSwitches": pr_sw, "prPieces": pr_pieces},
            "C2": {"pass": c2_pass, "parentChipsShown": s1440l["tickets"]["parentChipsShown"], "allPrsRepoQualified": s1440l["prs"]["allRepoQualified"]},
            "C3": {"pass": c3_pass, "groupbyRowCounts": z1["groupby_row_counts"]},
            "C4": {"pass": c4_pass, "groupsShown": s1440l["tickets"]["groupsShown"], "expandedTickets": z1["expanded_groups_tickets_shown"]},
            "C5": {"pass": c5_pass, "groupsShown": s1440l["tickets"]["groupsShown"], "initiativeRows": s1440l["initiatives"]["rows"]},
            "M1": {"pass": m1_pass, "initiativeRowsInView": s1440l["initiatives"]["inView"]},
            "M2": {"pass": m2_pass, "firstCard": s1440l["cards"]["labels"][0], "bottleneckText": s1440l["bottleneckText"]},
            "M3": {"pass": m3_pass, "telemetry": s1440l["telemetry"], "waiting": s1440l["waitingText"], "slotLegend": s1440l["initiatives"]["slotLegend"]},
            "M4": {"pass": m4_pass, "offlineMode": off},
            "Z1": {"pass": z1_pass, "trace": z1},
            "Z2": {"pass": z2_pass, "summaryInView1440": q1440l["graph"]["summaryInView"], "summaryInView1280": q1280l["graph"]["summaryInView"], "traceDownstreamCount": len(gr["trace"]["downstreamNodes"])},
            "Z3": {"pass": z3_pass, "cardsInView1440": s1440l["cards"]["inView"], "cardsInView1280": s1280l["cards"]["inView"], "cardsInView390": s390l["cards"]["inView"], "phone1TapTicketsInView": p390["ticketsInView"], "needsYouJumps": z1.get("needs_you_jumps")},
            "non_regression": {
                "U1_desktop_no_scroll": u1_pass,
                "N1_no_gradients_or_shadows": n1_pass,
                "G11_min_contrast_aa": g11_pass,
                "contrast_light": s1440l["contrast"],
                "contrast_dark": s1440d["contrast"],
                "CSP_zero_errors_zero_external": csp_pass,
            },
        }
        gates[layout] = lg
        if not (all(lg[k]["pass"] for k in ("C1", "C2", "C3", "C4", "C5", "M1", "M2", "M3", "M4", "Z1", "Z2", "Z3")) and u1_pass and n1_pass and g11_pass and csp_pass):
            all_pass = False

    (out_dir / "gates.json").write_text(json.dumps({"all_pass": all_pass, "layouts": gates}, indent=2) + "\n", encoding="utf-8")

    # Write metrics.json compatible with build_packets.py
    metrics = {
        "probes": {
            "z1-dispatch": probes["z1-dispatch"],
            "z1-workspace": probes["z1-workspace"],
            "queue-runs-and-graph": probes["graph-dispatch"]["steps"],
            "workspace-runs-and-graph": probes["graph-workspace"]["steps"],
        }
    }
    (out_dir / "metrics.json").write_text(json.dumps(metrics, indent=2) + "\n", encoding="utf-8")

    # Write bundle.json describing candidate Layer 1 & Layer 2 stills + surgical brand masks
    d_desk_mask = brand_mask_rect(stills["dispatch-dispatch-1440-light"]["brandBox"])
    d_phone_mask = brand_mask_rect(stills["dispatch-dispatch-390-light"]["brandBox"])
    w_desk_mask = brand_mask_rect(stills["workspace-dispatch-1440-light"]["brandBox"])
    w_phone_mask = brand_mask_rect(stills["workspace-dispatch-390-light"]["brandBox"])

    def _l1_landing_spec(layout: str, desk_mask: list[list[int]], phone_mask: list[list[int]]) -> dict[str, Any]:
        return {
            "images": [
                {
                    "file": f"{layout}-dispatch-1440-light.webp",
                    "name": "S-1.png",
                    "mask_rects": desk_mask,
                    "caption": "Desktop landing view (1440x900, light), initial load before any scrolling or clicks (0 steps).",
                    "capture_method": "initial_viewport",
                    "view_switches": 0, "scrolls": 0, "clicks": 0,
                    "evidence_tags": [
                        "landing_desktop", "header", "cards_all_4", "initiatives_rollup",
                        "bottleneck_callout", "grouped_tickets", "grouped_prs", "stalled_offline",
                    ],
                },
                {
                    "file": f"{layout}-dispatch-390-light.webp",
                    "name": "S-2.png",
                    "mask_rects": phone_mask,
                    "caption": "Phone landing view (390x844, light), initial load before any scrolling (0 steps).",
                    "capture_method": "initial_viewport",
                    "view_switches": 0, "scrolls": 0, "clicks": 0,
                    "evidence_tags": ["landing_phone", "cards_phone"],
                },
            ],
            "probe_required_tags": {
                "Z4": [["cards_all_4"]],
                "C6": [["landing_desktop"]],
                "M5": [["landing_desktop"]],
                "M6": [["landing_desktop"]],
                "M7": [["header"]],
                "M8": [["landing_desktop"]],
                "Z5": [["landing_desktop"]],
            },
            "probe_allowed_images": {p: ["S-1.png", "S-2.png"] for p in ("Z4", "C6", "M5", "M6", "M7", "M8", "Z5")},
        }

    def _l1_full_spec(layout: str, desk_mask: list[list[int]], phone_mask: list[list[int]]) -> dict[str, Any]:
        all_full = ["S-1.png", "S-2.png", "S-3.png", "S-4.png", "S-5.png", "S-6.png", "S-7.png"]
        return {
            "images": [
                {
                    "file": f"{layout}-dispatch-1440-light.webp",
                    "name": "S-1.png",
                    "mask_rects": desk_mask,
                    "caption": "Desktop landing view (1440x900, light), initial load (0 steps).",
                    "capture_method": "initial_viewport",
                    "view_switches": 0, "scrolls": 0, "clicks": 0,
                    "evidence_tags": [
                        "landing_desktop", "header", "cards_all_4", "initiatives_rollup",
                        "bottleneck_callout", "grouped_tickets", "grouped_prs", "stalled_offline",
                    ],
                },
                {
                    "file": f"probe-{layout}-focus-sync.webp",
                    "name": "S-2.png",
                    "mask_rects": desk_mask,
                    "caption": "Detail overlay opened from landing (1440x900, light; 0 view switches, 0 scrolls, 1 click).",
                    "capture_method": "scripted_click",
                    "view_switches": 0, "scrolls": 0, "clicks": 1,
                    "evidence_tags": [
                        "initiative_focus", "runs_rollup", "blocker_action", "nested_sub_epic", "active_prs",
                    ],
                },
                {
                    "file": f"probe-{layout}-drawer-103.webp",
                    "name": "S-3.png",
                    "mask_rects": desk_mask,
                    "caption": "Item detail view opened from the overlay (1440x900, light; 0 view switches, 0 scrolls, 2 clicks total).",
                    "capture_method": "scripted_click",
                    "view_switches": 0, "scrolls": 0, "clicks": 1,
                    "evidence_tags": [
                        "item_inspector", "blocker_direct_unlocks", "blocker_action", "graph_transitive_chain",
                    ],
                },
                {
                    "file": f"{layout}-queue-1440-light.webp",
                    "name": "S-4.png",
                    "mask_rects": desk_mask,
                    "caption": "Secondary view on arrival (1440x900, light; 1 view switch, 0 scrolls).",
                    "capture_method": "scripted_click",
                    "view_switches": 1, "scrolls": 0, "clicks": 0,
                    "evidence_tags": ["graph_grouped", "queue_counts", "offline_lane"],
                },
                {
                    "file": f"probe-{layout}-graph-trace.webp",
                    "name": "S-5.png",
                    "mask_rects": desk_mask,
                    "caption": "Secondary view after clicking a group node (1440x900, light; 1 view switch, 0 scrolls, 1 click).",
                    "capture_method": "scripted_click",
                    "view_switches": 1, "scrolls": 0, "clicks": 1,
                    "evidence_tags": ["graph_transitive_chain", "nested_sub_epic", "blocker_direct_unlocks"],
                },
                {
                    "file": f"{layout}-dispatch-390-light.webp",
                    "name": "S-6.png",
                    "mask_rects": phone_mask,
                    "caption": "Phone landing view (390x844, light), initial load (0 steps).",
                    "capture_method": "initial_viewport",
                    "view_switches": 0, "scrolls": 0, "clicks": 0,
                    "evidence_tags": ["landing_phone", "cards_phone"],
                },
                {
                    "file": f"probe-{layout}-phone-issues.webp",
                    "name": "S-7.png",
                    "mask_rects": phone_mask,
                    "caption": "Phone secondary section tab (390x844, light; 0 view switches, 1 tap).",
                    "capture_method": "scripted_click",
                    "view_switches": 0, "scrolls": 0, "clicks": 1,
                    "evidence_tags": ["phone_issues", "grouped_tickets"],
                },
            ],
            "probe_required_tags": {
                "Z4": [["cards_all_4"]],
                "C6": [["grouped_tickets", "initiatives_rollup"]],
                "M5": [["initiatives_rollup"]],
                "M6": [["bottleneck_callout", "graph_transitive_chain", "blocker_direct_unlocks"]],
                "M7": [["header"]],
                "M8": [["stalled_offline", "offline_lane"]],
                "Z5": [["initiatives_rollup", "initiative_focus"]],
            },
            "probe_allowed_images": {
                "Z4": ["S-1.png", "S-2.png", "S-3.png", "S-6.png"],
                "C6": ["S-1.png", "S-2.png", "S-4.png", "S-5.png", "S-7.png"],
                "M5": ["S-1.png", "S-2.png", "S-4.png"],
                "M6": ["S-1.png", "S-2.png", "S-3.png", "S-4.png", "S-5.png"],
                "M7": ["S-1.png", "S-2.png", "S-4.png"],
                "M8": ["S-1.png", "S-4.png", "S-7.png"],
                "Z5": ["S-1.png", "S-2.png", "S-3.png", "S-4.png", "S-5.png"],
            },
        }

    bundle = {
        "layer1": {
            "dispatch-landing": _l1_landing_spec("dispatch", d_desk_mask, d_phone_mask),
            "workspace-landing": _l1_landing_spec("workspace", w_desk_mask, w_phone_mask),
            "dispatch-full": _l1_full_spec("dispatch", d_desk_mask, d_phone_mask),
            "workspace-full": _l1_full_spec("workspace", w_desk_mask, w_phone_mask),
        },
        "layer2": {
            "dispatch": [
                {"file": "dispatch-dispatch-1440-light.webp", "mask_rects": d_desk_mask, "caption": "Landing view, desktop 1440x900 light (0 steps)."},
                {"file": "dispatch-dispatch-1440-dark.webp", "mask_rects": d_desk_mask, "caption": "Landing view, desktop 1440x900 dark (0 steps)."},
                {"file": "probe-dispatch-focus-sync.webp", "mask_rects": d_desk_mask, "caption": "Detail overlay opened from landing, desktop 1440x900 light (0 view switches, 1 click)."},
                {"file": "dispatch-queue-1440-light.webp", "mask_rects": d_desk_mask, "caption": "Secondary view on arrival, desktop 1440x900 light (1 view switch, 0 scrolls)."},
                {"file": "probe-dispatch-graph-trace.webp", "mask_rects": d_desk_mask, "caption": "Secondary view after clicking a group node, desktop 1440x900 light (1 view switch, 0 scrolls, 1 click)."},
                {"file": "dispatch-dispatch-390-light.webp", "mask_rects": d_phone_mask, "caption": "Landing view, phone 390x844 light (0 steps)."},
            ],
            "workspace": [
                {"file": "workspace-dispatch-1440-light.webp", "mask_rects": w_desk_mask, "caption": "Landing view, desktop 1440x900 light (0 steps)."},
                {"file": "workspace-dispatch-1440-dark.webp", "mask_rects": w_desk_mask, "caption": "Landing view, desktop 1440x900 dark (0 steps)."},
                {"file": "probe-workspace-focus-sync.webp", "mask_rects": w_desk_mask, "caption": "Detail overlay opened from landing, desktop 1440x900 light (0 nav switches, 1 click)."},
                {"file": "workspace-queue-1440-light.webp", "mask_rects": w_desk_mask, "caption": "Secondary view on arrival, desktop 1440x900 light (1 nav switch, 0 scrolls)."},
                {"file": "probe-workspace-graph-trace.webp", "mask_rects": w_desk_mask, "caption": "Secondary view after clicking a group node, desktop 1440x900 light (1 nav switch, 0 scrolls, 1 click)."},
                {"file": "workspace-dispatch-390-light.webp", "mask_rects": w_phone_mask, "caption": "Landing view, phone 390x844 light (0 steps)."},
            ],
        },
    }
    (out_dir / "bundle.json").write_text(json.dumps(bundle, indent=2) + "\n", encoding="utf-8")

    # Print summary
    for layout, lg in gates.items():
        passes = sum(1 for k in ("C1", "C2", "C3", "C4", "C5", "M1", "M2", "M3", "M4", "Z1", "Z2", "Z3") if lg[k]["pass"])
        nr = lg["non_regression"]
        print(
            f"[{layout}] Automated gates: {passes}/12 | "
            f"U1={nr['U1_desktop_no_scroll']} N1={nr['N1_no_gradients_or_shadows']} "
            f"G11={nr['G11_min_contrast_aa']} (L:{nr['contrast_light']['min']} D:{nr['contrast_dark']['min']}) "
            f"CSP={nr['CSP_zero_errors_zero_external']} | "
            f"groups1440={stills[f'{layout}-dispatch-1440-light']['tickets']['groupsInView']}/6 "
            f"cards390={stills[f'{layout}-dispatch-390-light']['cards']['inView']}/4"
        )
        for k in ("C1", "C2", "C3", "C4", "C5", "M1", "M2", "M3", "M4", "Z1", "Z2", "Z3"):
            if not lg[k]["pass"]:
                print(f"  FAIL {k}: {lg[k]}")
        if not nr["G11_min_contrast_aa"]:
            print(f"  CONTRAST LIGHT: {nr['contrast_light']}")
            print(f"  CONTRAST DARK:  {nr['contrast_dark']}")
    if not all_pass:
        sys.exit(1)


if __name__ == "__main__":
    main()
