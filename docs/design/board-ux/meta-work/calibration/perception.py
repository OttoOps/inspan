"""Turn perception.js reports into the measured perception checks (#525).

Usage:
    python3 perception.py <out.json> <subject>=<capture-dir> [<subject>=<capture-dir> ...]
        [--monitor DIAG_IN,WIDTH_PX,HEIGHT_PX --distance-cm CM] [--no-clutter]

Each <capture-dir> holds the report.json that perception.js returned and the
stills it took. <subject> is `candidate`, `baseline` or `reference` (the
failed round 2 board). perception.js also takes `<view>-bg.png` with every
glyph made transparent. Text whose background is painted by an image,
gradient, filter or blend keeps its CSS colour and is measured against every
colour covering at least 1% of its box in that capture, the worst pair
counting; text neither method resolves fails the 1.4.3 gate. The
output feeds score_calibration.py, which gates WCAG 1.4.3 and reports
everything else.
"""

from __future__ import annotations

import argparse
import json
import math
import re
import statistics
from pathlib import Path
from typing import Any

from PIL import Image

WCAG_TEXT_MIN = 4.5
WCAG_LARGE_TEXT_MIN = 3.0
WCAG_NON_TEXT_MIN = 3.0
X_HEIGHT_FLOOR_DEG = 0.2

IDENT_RE = re.compile(
    r"(?P<pr>\bPR\s+\d+\s*/\s*\d+\b)|(?:[\w.-]+/)?(?:[\w.-]+)?#(?P<num>\d+)\b"
)


def _lin(c: float) -> float:
    c /= 255
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def luminance(rgb: list[float]) -> float:
    r, g, b = (_lin(v) for v in rgb[:3])
    return 0.2126 * r + 0.7152 * g + 0.0722 * b


def wcag_ratio(fg: list[float], bg: list[float]) -> float:
    a, b = luminance(fg), luminance(bg)
    return float((max(a, b) + 0.05) / (min(a, b) + 0.05))


def apca_lc(fg: list[float], bg: list[float]) -> float:
    def y(c: list[float]) -> float:
        v = 0.2126729 * (c[0] / 255) ** 2.4 + 0.7151522 * (c[1] / 255) ** 2.4 + 0.0721750 * (c[2] / 255) ** 2.4
        return float(v if v > 0.022 else v + (0.022 - v) ** 1.414)

    yt, yb = y(fg), y(bg)
    if abs(yb - yt) < 0.0005:
        return 0.0
    if yb > yt:
        sapc = (yb ** 0.56 - yt ** 0.57) * 1.14
        out = 0.0 if sapc < 0.1 else sapc - 0.027
    else:
        sapc = (yb ** 0.65 - yt ** 0.62) * 1.14
        out = 0.0 if sapc > -0.1 else sapc + 0.027
    return out * 100


def is_large(size_px: float, weight: int) -> bool:
    return size_px >= 24 or (size_px >= 18.66 and weight >= 700)


def identifiers(text: str) -> list[str]:
    found: list[str] = []
    for m in IDENT_RE.finditer(text or ""):
        tok = re.sub(r"\s+", " ", m.group("pr")) if m.group("pr") else f"#{m.group('num')}"
        if tok not in found:
            found.append(tok)
    return found


def degrees(px: float, px_cm: float | None, distance_cm: float | None) -> float | None:
    if px_cm is None or distance_cm is None:
        return None
    return round(math.degrees(2 * math.atan(px * px_cm / (2 * distance_cm))), 3)


def _rnd(v: float | None, n: int = 2) -> float | None:
    return None if v is None else round(v, n)


def over(top: list[float], under: list[float]) -> list[float]:
    a = top[3] if len(top) > 3 else 1.0
    return [top[i] * a + under[i] * (1 - a) for i in range(3)]


def sampled_ratio(bg_still: Any, box: list[int], fg_raw: list[float] | None) -> tuple[float, list[float], list[float]] | None:
    x0, y0, x1, y1 = box
    if bg_still is None or fg_raw is None or x1 - x0 < 2 or y1 - y0 < 2:
        return None
    crop = bg_still.crop((x0, y0, min(x1, bg_still.width), min(y1, bg_still.height))).convert("RGB")
    total = crop.width * crop.height
    colors = crop.getcolors(maxcolors=total) or []
    backgrounds = [list(c) for n, c in colors if n >= 0.01 * total]
    if not backgrounds:
        return None
    worst = min(((wcag_ratio(over(fg_raw, bg), bg), over(fg_raw, bg), bg) for bg in backgrounds), key=lambda x: x[0])
    return worst


def score_view(view: dict[str, Any], px_cm: float | None, distance_cm: float | None, bg_still: Any = None) -> dict[str, Any]:
    texts = [t for t in view.get("text", []) if not t.get("inactive")]
    failures, ratios, lcs, unresolved = [], [], [], []
    sampled = 0
    for t in texts:
        fg, bg = t["fg"], t["bg"]
        if t.get("bg_unresolved"):
            fg_raw = t.get("fg_raw")
            if fg_raw is not None and not t.get("fg_effects_unresolved"):
                fg_raw = [*fg_raw[:3], (fg_raw[3] if len(fg_raw) > 3 else 1.0) * float(t.get("fg_opacity", 1.0))]
            sample = None if t.get("fg_effects_unresolved") else sampled_ratio(bg_still, t["box"], fg_raw)
            if sample is None:
                unresolved.append({"el": t["el"], "text": t["text"], "region": t.get("region")})
                continue
            _, fg, bg = sample
            sampled += 1
        r = wcag_ratio(fg, bg)
        need = WCAG_LARGE_TEXT_MIN if is_large(t["size_px"], t["weight"]) else WCAG_TEXT_MIN
        ratios.append(r)
        lcs.append(abs(apca_lc(fg, bg)))
        if r < need:
            failures.append({"el": t["el"], "text": t["text"], "region": t.get("region"),
                             "ratio": round(r, 2), "required": need,
                             "sampled": bool(t.get("bg_unresolved"))})

    ctl_ratios, below, state_ratios, state_below, state_unstyled = [], [], [], [], []
    text_only = 0
    for c in view.get("controls", []):
        if not c.get("author_styled", True):
            continue
        all_cues = [(q["cue"], wcag_ratio(q["color"], q["against"])) for q in c.get("cues", [])]
        cue_r = [x for x in all_cues if x[0] != "text"]
        if c.get("state"):
            wanted = set(c.get("state_cues") or [])
            if not wanted:
                state_unstyled.append({"el": c["el"], "label": c.get("label"), "state": c["state"]})
            for state_cue, r in all_cues:
                if state_cue not in wanted:
                    continue
                state_ratios.append(r)
                if r < WCAG_NON_TEXT_MIN:
                    state_below.append({"el": c["el"], "label": c.get("label"), "region": c.get("region"),
                                        "state": c["state"],
                                        "cue": state_cue, "ratio": round(r, 2)})
        if not cue_r:
            text_only += 1
            continue
        cue, best = max(cue_r, key=lambda x: x[1])
        ctl_ratios.append(best)
        if best < WCAG_NON_TEXT_MIN:
            below.append({"el": c["el"], "label": c.get("label"), "region": c.get("region"),
                          "cue": cue, "ratio": round(best, 2)})

    xh = [t["x_height_px"] for t in texts if t.get("x_height_px")]
    xh_deg = [d for d in (degrees(v, px_cm, distance_cm) for v in xh) if d is not None]

    regions = []
    for g in view.get("regions", []):
        inside = [t for t in texts if t.get("region") == g["id"]]
        x0, y0, x1, y1 = g["box"]
        area = max((x1 - x0) * (y1 - y0), 1)
        text_area = sum(t["area"] for t in inside)
        regions.append({
            "id": g["id"], "kind": g["kind"], "label": g.get("label"), "box": g["box"],
            "chars": sum(t["chars"] for t in inside),
            "text_area_px": text_area,
            "area_px": area,
            "text_density": round(text_area / area, 4),
            "chars_per_10k_px": round(10000 * sum(t["chars"] for t in inside) / area, 2),
        })

    cards = []
    for c in view.get("cards", []):
        ids = identifiers(c.get("text", ""))
        cards.append({
            "index": c["index"], "region": c.get("region"), "box": c.get("box"),
            "prompt_lines": c.get("prompt_lines"),
            "identifiers": ids, "identifier_count": len(ids),
            "action": c.get("action"),
            "chars_before_action": c.get("chars_before_action"),
        })

    return {
        "still": view.get("still"),
        "fixture": view.get("fixture"),
        "layout": view.get("layout"),
        "theme": view.get("theme"),
        "viewport": view.get("viewport"),
        "wcag_1_4_3": {
            "pass": not failures and not unresolved and bool(texts),
            "checked": len(texts),
            "sampled_from_pixels": sampled,
            "min_ratio": _rnd(min(ratios)) if ratios else None,
            "failures": failures,
            "unresolved": unresolved,
        },
        "wcag_1_4_11": {
            "status": "reported",
            "checked": len(ctl_ratios),
            "text_only_controls": text_only,
            "min_ratio": _rnd(min(ctl_ratios)) if ctl_ratios else None,
            "below_3": below,
            "state_cues_checked": len(state_ratios),
            "state_cue_min_ratio": _rnd(min(state_ratios)) if state_ratios else None,
            "state_cues_below_3": state_below,
            "state_without_cue_change": state_unstyled,
        },
        "apca": {
            "min_abs_lc": _rnd(min(lcs), 1) if lcs else None,
            "median_abs_lc": _rnd(statistics.median(lcs), 1) if lcs else None,
        },
        "x_height": {
            "min_px": _rnd(min(xh)) if xh else None,
            "median_px": _rnd(statistics.median(xh)) if xh else None,
            "min_deg": min(xh_deg) if xh_deg else None,
            "median_deg": _rnd(statistics.median(xh_deg), 3) if xh_deg else None,
            "below_floor": sum(1 for d in xh_deg if d < X_HEIGHT_FLOOR_DEG) if xh_deg else None,
            "floor_deg": X_HEIGHT_FLOOR_DEG,
        },
        "cards": cards,
        "regions": regions,
    }


def add_clutter(scored: dict[str, Any], still: Path) -> None:
    import clutter

    boxes = {g["id"]: tuple(g["box"]) for g in scored["regions"] if g["kind"] == "pane"}
    try:
        result = clutter.measure(still, boxes)
    except ImportError as exc:
        scored["clutter"] = {"measured": False, "reason": f"visual-clutter unavailable: {exc}"}
        return
    scored["clutter"] = {"measured": True, "feature_congestion": result["feature_congestion"],
                         "subband_entropy": result["subband_entropy"]}
    for g in scored["regions"]:
        g["clutter_fc"] = result["regions"].get(g["id"])


def load_report(path: Path) -> dict[str, Any]:
    data = json.loads(path.read_text(encoding="utf-8"))
    if isinstance(data, str):
        data = json.loads(data)
    if not isinstance(data, dict):
        raise SystemExit(f"{path} is not a perception.js report")
    return data


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("out", type=Path)
    parser.add_argument("captures", nargs="+", help="<subject>=<capture-dir>")
    parser.add_argument("--monitor", default=None, help="DIAG_IN,WIDTH_PX,HEIGHT_PX of the owner's monitor")
    parser.add_argument("--distance-cm", type=float, default=None)
    parser.add_argument("--no-clutter", action="store_true")
    args = parser.parse_args()

    px_cm = None
    monitor = None
    if args.monitor:
        diag, w, h = (float(v) for v in args.monitor.split(","))
        px_cm = diag * 2.54 / math.hypot(w, h)
        monitor = {"diagonal_in": diag, "width_px": int(w), "height_px": int(h),
                   "px_cm": round(px_cm, 5), "distance_cm": args.distance_cm}

    out: dict[str, Any] = {"monitor": monitor, "subjects": {}}
    for spec in args.captures:
        subject, _, folder = spec.partition("=")
        if subject not in ("candidate", "baseline", "reference") or not folder:
            raise SystemExit(f"Expected candidate=<dir>, baseline=<dir> or reference=<dir>, got {spec!r}")
        cap = Path(folder)
        report = load_report(cap / "report.json")
        views: dict[str, Any] = {}
        for name, view in report.get("views", {}).items():
            bg_path = cap / view.get("bg_still", "")
            if view.get("bg_still") and bg_path.exists():
                with Image.open(bg_path) as im:
                    scored = score_view(view, px_cm, args.distance_cm, im.convert("RGB"))
            else:
                scored = score_view(view, px_cm, args.distance_cm)
            if not args.no_clutter:
                add_clutter(scored, cap / view["still"])
            else:
                scored["clutter"] = {"measured": False, "reason": "--no-clutter"}
            views[name] = scored
        out["subjects"].setdefault(subject, {}).update(views)
    args.out.write_text(json.dumps(out, indent=2) + "\n", encoding="utf-8")
    print(f"Wrote {args.out}: " + ", ".join(f"{s} {len(v)} views" for s, v in out["subjects"].items()))


if __name__ == "__main__":
    main()
