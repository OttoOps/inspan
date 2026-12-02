"""Seats for a #383 judging round under the #525 panel.

Every seat names its family, exact model and effort. `round_panel()` is what
`build_packets.py` writes into the round manifest, and `score_calibration.py`
checks the replies it finds against it.
"""

from __future__ import annotations

from typing import Any

PROTOCOL = "525"

LAYER1_SEATS: list[dict[str, str]] = [
    {"seat": "claude_sonnet", "family": "claude", "model": "claude-sonnet-5-5", "effort": "high"},
    {"seat": "gpt_sol", "family": "gpt", "model": "gpt-6.1-sol", "effort": "high"},
    {
        "seat": "gemini_flash",
        "family": "gemini",
        "model": "gemini-4-neon",
        "effort": "high",
        "baseline_model": "gemini-3.8-flash",
    },
]

LAYER2_SEATS: list[dict[str, str]] = [
    {"seat": "claude_fable", "family": "claude", "model": "claude-fable-5-2", "effort": "xhigh"},
    {"seat": "gpt_astra", "family": "gpt", "model": "gpt-6.2-astra", "effort": "xhigh"},
    {"seat": "gemini_neon", "family": "gemini", "model": "gemini-4-neon", "effort": "xhigh"},
]

GLANCE_SEATS: list[dict[str, str]] = [dict(s) for s in LAYER2_SEATS]

LEGACY_LAYER2_SEATS: list[dict[str, str]] = [
    {"seat": "claude_opus", "family": "claude", "model": "claude-opus-5-5", "effort": "high"},
    {"seat": "gpt_sol", "family": "gpt", "model": "gpt-6.2-sol", "effort": "high"},
    {"seat": "gemini_carbon", "family": "gemini", "model": "gemini-4-carbon", "effort": "high"},
]

GLANCE_RUNGS: list[tuple[str, int]] = [("1-2", 2), ("1-3", 3), ("1-4", 4)]

G1_CUTOFF_S = 60.0


def seat_ids(seats: list[dict[str, str]]) -> list[str]:
    return [s["seat"] for s in seats]


def round_panel(layer2: list[str] | None = None) -> dict[str, Any]:
    by_id = {s["seat"]: s for s in LAYER2_SEATS + LEGACY_LAYER2_SEATS}
    if layer2 is None:
        l2 = [dict(s) for s in LAYER2_SEATS]
    else:
        unknown = [j for j in layer2 if j not in by_id]
        if unknown:
            raise SystemExit(
                f"Unknown Layer 2 seat(s) {unknown}: add each to panel.py with its family, model and effort"
            )
        l2 = [dict(by_id[j]) for j in layer2]
    return {
        "layer1": [dict(s) for s in LAYER1_SEATS],
        "layer2": l2,
        "glance": [dict(s) for s in GLANCE_SEATS],
    }


def panel_problems(panel: Any) -> list[str]:
    problems: list[str] = []
    if not isinstance(panel, dict):
        return ["panel missing from the round manifest"]
    for layer in ("layer1", "layer2", "glance"):
        seats = panel.get(layer)
        if not isinstance(seats, list) or not seats:
            problems.append(f"{layer}: no seats recorded")
            continue
        families = set()
        for s in seats:
            if not isinstance(s, dict):
                problems.append(f"{layer}: seat entry is not an object")
                continue
            for field in ("seat", "family", "model", "effort"):
                if not isinstance(s.get(field), str) or not s[field].strip():
                    problems.append(f"{layer}: seat {s.get('seat')!r} has no {field}")
            families.add(s.get("family"))
        if len(families) < 3:
            problems.append(f"{layer}: {len(families)} model families, need 3")
    return problems
