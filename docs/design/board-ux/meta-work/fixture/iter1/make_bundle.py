import json
import sys
from pathlib import Path
from typing import Any

DESKTOP_MASK = {
    "dispatch": [[6, 6, 134, 50, 136, 24]],
    "workspace": [[8, 8, 176, 48, 180, 24], [269, 66, 290, 82, 267, 74]],
}
ZOOM_MASK = {
    "dispatch": [[6, 6, 134, 50, 136, 24]],
    "workspace": [[8, 8, 176, 48, 180, 24], [399, 66, 420, 82, 397, 74]],
}
PHONE_MASK = {
    "dispatch": [[4, 4, 44, 44, 50, 24]],
    "workspace": [[4, 4, 44, 44, 50, 24], [25, 156, 46, 173, 23, 164]],
}

LANDING_TAGS = [
    "landing_desktop", "header", "cards_all_4", "initiatives_rollup",
    "bottleneck_callout", "grouped_tickets", "grouped_prs", "stalled_offline",
]
PHONE_TAGS = ["landing_phone", "cards_phone"]

LANDING_REQUIRED = {
    "Z4": [["cards_all_4"]], "C6": [["landing_desktop"]], "M5": [["landing_desktop"]],
    "M6": [["landing_desktop"]], "M7": [["header"]], "M8": [["landing_desktop"]],
    "Z5": [["landing_desktop"]],
}
FULL_REQUIRED = {
    "Z4": [["cards_all_4"]],
    "C6": [["grouped_tickets", "initiatives_rollup"]],
    "M5": [["initiatives_rollup"]],
    "M6": [["bottleneck_callout", "graph_transitive_chain", "blocker_direct_unlocks"]],
    "M7": [["header"]],
    "M8": [["stalled_offline", "offline_lane"]],
    "Z5": [["initiatives_rollup", "initiative_focus"]],
}
FULL_ALLOWED = {
    "Z4": ["S-1.png", "S-2.png", "S-3.png", "S-6.png"],
    "C6": ["S-1.png", "S-2.png", "S-4.png", "S-5.png", "S-7.png"],
    "M5": ["S-1.png", "S-2.png", "S-4.png"],
    "M6": ["S-1.png", "S-2.png", "S-3.png", "S-4.png", "S-5.png"],
    "M7": ["S-1.png", "S-2.png", "S-4.png"],
    "M8": ["S-1.png", "S-4.png", "S-7.png"],
    "Z5": ["S-1.png", "S-2.png", "S-3.png", "S-4.png", "S-5.png"],
}


def image(file: str, name: str, mask: list[list[int]], caption: str, method: str,
          switches: int, scrolls: int, clicks: int, tags: list[str]) -> dict[str, Any]:
    return {
        "file": file, "name": name, "mask_rects": mask, "caption": caption,
        "capture_method": method, "view_switches": switches, "scrolls": scrolls,
        "clicks": clicks, "evidence_tags": tags,
    }


def scrolled(layout: str, slices: int) -> list[dict[str, Any]]:
    return [
        image(f"{layout}-tix-scroll-{k}.webp", f"S-{7 + k}.png", DESKTOP_MASK[layout],
              f"Desktop landing view (1440x900, light) with the Issues in progress list scrolled to slice {k} of {slices}, "
              f"each slice starting at the first row the one before cut off (0 view switches, {k} scroll{'s' if k != 1 else ''}, 0 clicks).",
              "scripted_scroll", 0, k, 0, [*LANDING_TAGS[1:], "scrolled_tickets"])
        for k in range(1, slices + 1)
    ]


def layer1(layout: str, slices: int) -> dict[str, Any]:
    d, z, p = DESKTOP_MASK[layout], ZOOM_MASK[layout], PHONE_MASK[layout]
    landing = [
        image(f"{layout}-1440-light.webp", "S-1.png", d,
              "Desktop landing view (1440x900, light), initial load before any scrolling or clicks (0 steps).",
              "initial_viewport", 0, 0, 0, LANDING_TAGS),
        image(f"{layout}-390-light.webp", "S-2.png", p,
              "Phone landing view (390x844, light), initial load before any scrolling (0 steps).",
              "initial_viewport", 0, 0, 0, PHONE_TAGS),
    ]
    full = [
        image(f"{layout}-1440-light.webp", "S-1.png", d,
              "Desktop landing view (1440x900, light), initial load (0 steps).",
              "initial_viewport", 0, 0, 0, LANDING_TAGS),
        image(f"{layout}-zoom-initiative.webp", "S-2.png", z,
              "Detail overlay opened from landing (1440x900, light; 0 view switches, 0 scrolls, 1 click).",
              "scripted_click", 0, 0, 1,
              ["initiative_focus", "runs_rollup", "blocker_action", "nested_sub_epic", "active_prs"]),
        image(f"{layout}-zoom-item.webp", "S-3.png", z,
              "Item detail view opened from the overlay (1440x900, light; 0 view switches, 0 scrolls, 2 clicks).",
              "scripted_click", 0, 0, 2,
              ["item_inspector", "blocker_direct_unlocks", "blocker_action", "graph_transitive_chain"]),
        image(f"{layout}-queue.webp", "S-4.png", d,
              "Secondary view on arrival (1440x900, light; 1 view switch, 0 scrolls).",
              "scripted_click", 1, 0, 0, ["graph_grouped", "queue_counts", "offline_lane"]),
        image(f"{layout}-queue-expanded.webp", "S-5.png", d,
              "Secondary view after clicking a group node (1440x900, light; 1 view switch, 0 scrolls, 1 click).",
              "scripted_click", 1, 0, 1,
              ["graph_transitive_chain", "nested_sub_epic", "blocker_direct_unlocks"]),
        image(f"{layout}-390-light.webp", "S-6.png", p,
              "Phone landing view (390x844, light), initial load (0 steps).",
              "initial_viewport", 0, 0, 0, PHONE_TAGS),
        image(f"{layout}-390-issues.webp", "S-7.png", p,
              "Phone secondary section tab (390x844, light; 0 view switches, 1 tap).",
              "scripted_click", 0, 0, 1, ["phone_issues", "grouped_tickets"]),
        *scrolled(layout, slices),
    ]
    slice_names = [x["name"] for x in full[7:]]

    return {
        f"{layout}-landing": {
            "images": landing, "probe_required_tags": LANDING_REQUIRED,
            "probe_allowed_images": {probe: ["S-1.png", "S-2.png"] for probe in LANDING_REQUIRED},
        },
        f"{layout}-full": {
            "images": full, "probe_required_tags": FULL_REQUIRED,
            "probe_allowed_images": {probe: names + slice_names for probe, names in FULL_ALLOWED.items()},
        },
    }


def layer2(layout: str) -> list[dict[str, Any]]:
    d, z, p = DESKTOP_MASK[layout], ZOOM_MASK[layout], PHONE_MASK[layout]
    nav = "view switch" if layout == "dispatch" else "nav switch"
    return [
        {"file": f"{layout}-1440-light.webp", "mask_rects": d,
         "caption": "Landing view, desktop 1440x900 light (0 steps).", "landing": "light"},
        {"file": f"{layout}-1440-dark.webp", "mask_rects": d,
         "caption": "Landing view, desktop 1440x900 dark (0 steps).", "landing": "dark"},
        {"file": f"{layout}-zoom-initiative.webp", "mask_rects": z,
         "caption": f"Detail overlay opened from landing, desktop 1440x900 light (0 {nav}es, 1 click)."},
        {"file": f"{layout}-queue.webp", "mask_rects": d,
         "caption": f"Secondary view on arrival, desktop 1440x900 light (1 {nav}, 0 scrolls)."},
        {"file": f"{layout}-queue-expanded.webp", "mask_rects": d,
         "caption": f"Secondary view after clicking a group node, desktop 1440x900 light (1 {nav}, 0 scrolls, 1 click)."},
        {"file": f"{layout}-390-light.webp", "mask_rects": p,
         "caption": "Landing view, phone 390x844 light (0 steps)."},
    ]


def z1_trace(report: dict[str, Any], gates: dict[str, Any], layout: str) -> dict[str, Any]:
    zoom = report["zoom"][layout]
    checks = gates["layouts"][layout]["zoom"]["Z1"]["checks"]
    before, init, item, closed = zoom["before"], zoom["init"], zoom["item"], zoom["closed"]
    same_view = init["view"] == before["view"] and item["view"] == before["view"]
    return {
        "recorded_z1_trace": True,
        "source": f"captures/report.json#zoom.{layout}",
        "reachable": bool(init["open"] and item["open"]),
        "view_switches": 0 if same_view else 1,
        "scrolls": 0,
        "clicks": 2,
        "mentions_run": bool(checks["mentionsRun"]),
        "selection_preserved": bool(checks["restored"] and not closed["open"]),
        "restore_probe": {
            "before": {"view": before["view"], "openScrollTop": before["open"], "prsScrollTop": before["prs"]},
            "z1_gate_checks": checks,
        },
        "needs_you_reachable_in_detail": init["needJump"] == "Needs you 4" and item["needJump"] == "Needs you 4",
        "capture_ids": ["S-1.png", "S-2.png", "S-3.png"],
    }


def main() -> None:
    captures = Path(sys.argv[1])
    report = json.loads((captures / "report.json").read_text(encoding="utf-8"))
    gates = json.loads((captures / "gates.json").read_text(encoding="utf-8"))
    slices = {lay: len(report.get("tixScroll", {}).get(lay, {}).get("slices", [])) for lay in ("dispatch", "workspace")}
    bundle = {"layer1": {**layer1("dispatch", slices["dispatch"]), **layer1("workspace", slices["workspace"])},
              "layer2": {"dispatch": layer2("dispatch"), "workspace": layer2("workspace")}}
    metrics = {"probes": {f"z1-{lay}": z1_trace(report, gates, lay) for lay in ("dispatch", "workspace")}}
    (captures / "bundle.json").write_text(json.dumps(bundle, indent=2) + "\n", encoding="utf-8")
    (captures / "metrics.json").write_text(json.dumps(metrics, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
