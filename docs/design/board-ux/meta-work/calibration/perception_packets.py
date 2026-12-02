"""#525 additions to the judging packets: glance tier, region marks,
visual-presentation questions, pairwise choices, owner rules and negative
anchors. build_packets.py calls this module only for rounds under the #525
panel, so a replay of a round built before it stays byte for byte the same.
"""

from __future__ import annotations

import json
import re
from pathlib import Path
from typing import Any

from PIL import Image, ImageDraw, ImageFont

import panel

G1_MASKS: dict[str, list[tuple[int, int, int, int, int, int]]] = {
    "dispatch": [(6, 6, 134, 50, 136, 24)],
    "workspace": [(8, 8, 176, 48, 180, 24), (268, 64, 291, 82, 300, 60)],
}

REGION_ACCEPT = [r"needs\s*you"]
ACTION_ACCEPT_EXTRA = [r"\breply\b", r"\banswer\b"]

PRESENTATION_QUESTIONS = [
    ("first_look", "Where does the eye land first, and is that where the decisions waiting on the operator are?"),
    ("density", "How dense is each marked region? Rate each pane mark 1 (sparse) to 5 (packed) and name the mark that holds the most text."),
    ("hard_to_look_at", "Which text is hard to look at: too small, too faint, too long, or crowded?"),
    ("read_twice", "What has to be read twice before it makes sense?"),
]

OWNER_RULES = [
    ("O1", "One ticket number per card: each card in the decisions region shows exactly one ticket or issue number, and no second number competes with it."),
    ("O2", "The reply is the card's single action: one control answers the card, and nothing else on the card looks like its action."),
    ("O3", "The prompt fits one line: each card's question or instruction reads on a single line at this size."),
    ("O4", "No unexplained reference: a card never points at something it does not show or explain, such as \"per the checklist\" with no checklist."),
]

PAIRWISE_ASK = {
    "first_look": "Which subject puts the eye on the waiting decisions first?",
    "density": "Which subject is easier to scan for its density?",
    "hard_to_look_at": "Which subject has less text that is hard to look at?",
    "read_twice": "Which subject needs less read twice?",
}


def is_board(subject: str) -> bool:
    return subject.startswith("board_dispatch") or subject.startswith("board_workspace")


def layout_of(subject: str) -> str:
    return "dispatch" if subject.startswith("board_dispatch") else "workspace"


def is_candidate(subject: str) -> bool:
    return is_board(subject) and subject not in ("board_dispatch", "board_workspace")


def _find_g1_still(g1_dir: Path, layout: str) -> Path:
    for ext in ("webp", "png"):
        p = g1_dir / f"{layout}-1920-dark.{ext}"
        if p.exists():
            return p
    raise SystemExit(f"No G1 still for {layout} in {g1_dir} (expected {layout}-1920-dark.webp or .png)")


def _mask(im: Image.Image, rects: list[tuple[int, int, int, int, int, int]]) -> Image.Image:
    draw = ImageDraw.Draw(im)
    w, h = im.size
    for x0, y0, x1, y1, sx, sy in rects:
        if sx < w and sy < h and x1 <= w and y1 <= h:
            draw.rectangle([x0, y0, x1, y1], fill=im.getpixel((sx, sy)))
    return im


def g1_truth(g1_dir: Path) -> dict[str, Any]:
    path = g1_dir / "truth.json"
    if not path.exists():
        raise SystemExit(f"Missing {path}: write the G1 variants with g1_variant.py first")
    truth: dict[str, Any] = json.loads(path.read_text(encoding="utf-8"))
    for layout in ("dispatch", "workspace"):
        entry = truth.get("layouts", {}).get(layout)
        if not entry or not entry.get("waiting"):
            raise SystemExit(f"{path} has no waiting list for {layout}")
        options = sorted({o for w in entry["waiting"] for o in (w.get("options") or [w["reply"]])})
        entry.setdefault("decisions_waiting", len(entry["waiting"]))
        entry.setdefault("region_accept", list(REGION_ACCEPT))
        entry.setdefault("action_accept", [re.escape(o) for o in options] + ACTION_ACCEPT_EXTRA)
    return truth


GLANCE_PROMPT = """# Glance read

You are reading one still of a software supervision UI, shown at a reduced size. Open `G-1.png` and answer from the image as it is. Do not zoom, crop or enhance it, and do not use any tool that does.

Rules:
- Read ONLY `G-1.png` in this folder. Do not inspect any other file or folder.
- Do not guess. When you cannot read something, put what you could not read in `unsure` instead of inventing it.
- Reply with JSON only, no prose before or after.

Questions:
1. Which tickets are waiting on the operator right now, and what reply does each one want?
2. How many decisions wait on the operator?
3. Which region of the screen holds them? Say where it is and what heading it carries.
4. On one of those cards, which control is its action?

Reply in this exact shape:

```json
{
  "waiting": [{"ticket": "<ticket as shown>", "reply": "<reply it wants>"}],
  "unsure": ["<anything you could not read>"],
  "decisions_waiting": <integer or "UNANSWERABLE">,
  "region": "<where the decisions are and the heading over them>",
  "action_control": "<the control that acts on a card>"
}
```
"""


def build_glance(g1_dir: Path, out_dir: Path, truth: dict[str, Any]) -> dict[str, Any]:
    root = out_dir / "glance"
    packets: dict[str, Any] = {}
    for layout in ("dispatch", "workspace"):
        src = _find_g1_still(g1_dir, layout)
        rects = truth["layouts"][layout].get("mask_rects") or G1_MASKS[layout]
        base = _mask(Image.open(src).convert("RGB"), [tuple(r) for r in rects])
        for rung, div in panel.GLANCE_RUNGS:
            w, h = base.width // div, round(base.height / div)
            small = base.resize((w, h), Image.Resampling.LANCZOS)
            for seat in panel.seat_ids(panel.GLANCE_SEATS):
                name = f"{seat}-{layout}-{rung}"
                dest = root / name
                dest.mkdir(parents=True, exist_ok=True)
                small.save(dest / "G-1.png", format="PNG", optimize=True)
                (dest / "prompt.md").write_text(GLANCE_PROMPT, encoding="utf-8")
                packets[name] = {"seat": seat, "layout": layout, "rung": rung, "size": [w, h]}
    return {
        "rungs": [r for r, _ in panel.GLANCE_RUNGS],
        "packets": packets,
        "truth": {layout: truth["layouts"][layout] for layout in ("dispatch", "workspace")},
    }


def marks_from_perception(perception: dict[str, Any], subject: str, still_size: tuple[int, int], theme: str) -> list[dict[str, Any]] | None:
    role = "candidate" if is_candidate(subject) else "baseline"
    layout = layout_of(subject)
    views = perception.get("subjects", {}).get(role, {})
    match = [
        v for v in views.values()
        if v.get("fixture") == "landing" and v.get("layout") == layout and v.get("theme") == theme
        and list(v.get("viewport") or []) == list(still_size)
    ]
    if not match:
        return None
    view = match[0]
    panes = sorted((g for g in view["regions"] if g["kind"] == "pane"), key=lambda g: (g["box"][1], g["box"][0]))
    marks: list[dict[str, Any]] = []
    for g in panes:
        marks.append({
            "id": len(marks) + 1, "kind": "pane", "region": g["id"], "box": g["box"],
            "chars": g.get("chars"), "text_density": g.get("text_density"),
            "clutter_fc": g.get("clutter_fc"),
        })
    for c in sorted(view.get("cards", []), key=lambda c: c["index"]):
        if c.get("box"):
            marks.append({
                "id": len(marks) + 1, "kind": "card", "region": c.get("region"), "box": c["box"],
                "card": c["index"], "prompt_lines": c.get("prompt_lines"),
                "identifier_count": c.get("identifier_count"),
                "chars_before_action": c.get("chars_before_action"),
            })
    return marks


def _font(size: int) -> ImageFont.ImageFont:
    for name in ("DejaVuSans-Bold.ttf", "Arial Bold.ttf", "LiberationSans-Bold.ttf"):
        try:
            return ImageFont.truetype(name, size)
        except OSError:
            continue
    return ImageFont.load_default()


def draw_marks(src_png: Path, dst: Path, marks: list[dict[str, Any]], scale: float = 1.0) -> None:
    im = Image.open(src_png).convert("RGB")
    draw = ImageDraw.Draw(im)
    font = _font(15)
    for m in marks:
        x0, y0, x1, y1 = (round(v * scale) for v in m["box"])
        color = (255, 212, 0) if m["kind"] == "pane" else (0, 200, 255)
        draw.rectangle([x0 + 1, y0 + 1, x1 - 2, y1 - 2], outline=color, width=3 if m["kind"] == "pane" else 2)
        label = str(m["id"])
        tx0, ty0, tx1, ty1 = draw.textbbox((0, 0), label, font=font)
        bw, bh = tx1 - tx0 + 10, ty1 - ty0 + 8
        lx = x0 + 2 if m["kind"] == "pane" else max(x1 - bw - 3, x0)
        ly = y0 + 2
        draw.rectangle([lx, ly, lx + bw, ly + bh], fill=color)
        draw.text((lx + 5 - tx0, ly + 4 - ty0), label, fill=(0, 0, 0), font=font)
    im.save(dst, format="PNG", optimize=True)


def board_pairs(mapping: dict[str, str]) -> dict[str, dict[str, Any]]:
    by_subject = {s: letter for letter, s in mapping.items()}
    pairs: dict[str, dict[str, Any]] = {}
    for layout in ("dispatch", "workspace"):
        base = by_subject.get(f"board_{layout}")
        if base is None:
            continue
        cands = sorted(s for s in by_subject if is_candidate(s) and layout_of(s) == layout)
        for cand in cands:
            letters = sorted([base, by_subject[cand]])
            pairs[f"P{len(pairs) + 1}"] = {"layout": layout, "letters": letters}
    return pairs


def load_negative_anchors(meta_dir: Path, spec_path: Path) -> list[dict[str, Any]]:
    spec = json.loads(spec_path.read_text(encoding="utf-8"))
    anchors = []
    for a in spec["anchors"]:
        src = (meta_dir / a["still"]).resolve()
        if not src.exists():
            raise SystemExit(f"Negative anchor still {src} is missing")
        anchors.append({"still": a["still"], "layout": a["layout"], "words": a["words"], "src": src})
    return anchors


def write_negative_anchors(dest: Path, anchors: list[dict[str, Any]]) -> list[str]:
    names = []
    for i, a in enumerate(anchors, 1):
        im = _mask(Image.open(a["src"]).convert("RGB"), G1_MASKS[a["layout"]])
        if im.width > 1600:
            im = im.resize((1600, round(im.height * 1600 / im.width)), Image.Resampling.LANCZOS)
        name = f"anchor-{i}.png"
        im.save(dest / name, format="PNG", optimize=True)
        names.append(name)
    return names


def presentation_section(
    pairs: dict[str, dict[str, Any]],
    marked: dict[str, list[tuple[str, str]]],
    anchor_names: list[str],
    anchors: list[dict[str, Any]],
) -> str:
    lines = ["## Visual presentation, before any score", ""]
    lines.append(
        "Answer this section first. It is about how each board subject looks to a person meeting it on a 1920x1080 or 1440x900 screen, not about what its text says."
    )
    lines.append("")
    if anchor_names:
        lines.append("### Negative anchors")
        lines.append("")
        lines.append(
            "These stills are NOT subjects and get no scores. They show a board that its operator could not read at a glance: asked which tickets wait on them and what reply each wants, they could not answer with confidence. Their words follow each still. Treat what they describe as the low end of visual presentation."
        )
        lines.append("")
        for name, a in zip(anchor_names, anchors):
            lines.append(f"- `{name}`: \"{a['words']}\"")
        lines.append("")
    lines.append("### Region marks")
    lines.append("")
    lines.append(
        "Some subjects carry marked copies of their landing stills. Yellow numbered boxes mark panes, and blue numbered boxes mark cards in the decisions region. Cite a mark as `<still>#<number>`, for example `K-7.png#3`. Every answer below cites at least one mark."
    )
    lines.append("")
    for letter, stills in sorted(marked.items()):
        lines.append(f"- Subject {letter}: " + ", ".join(f"`{m}` marks `{o}`" for o, m in stills))
    lines.append("")
    lines.append("### Questions for every subject with a marked still")
    lines.append("")
    for i, (_, q) in enumerate(PRESENTATION_QUESTIONS, 1):
        lines.append(f"{i}. {q}")
    lines.append("")
    lines.append("### Owner rules, pass or fail, for every subject with a marked still")
    lines.append("")
    for rid, text in OWNER_RULES:
        lines.append(f"- `{rid}`: {text}")
    lines.append("")
    lines.append("A rule fails when any card breaks it. Cite the card marks that break it, or the marks you checked when it passes.")
    lines.append("")
    if pairs:
        lines.append("### Pairwise choices")
        lines.append("")
        lines.append("For each pair, pick one subject per question. There is no tie.")
        lines.append("")
        for pid, p in pairs.items():
            a, b = p["letters"]
            lines.append(f"- Pair `{pid}`: Subject {a} and Subject {b}")
        lines.append("")
        for key, ask in PAIRWISE_ASK.items():
            lines.append(f"- `{key}`: {ask}")
        lines.append("")
    return "\n".join(lines)


def presentation_schema(has_pairs: bool) -> str:
    pres = (
        '  "presentation": {\n'
        '    "<letter>": {\n'
        '      "first_look": {"marks": ["<still>#<n>"], "answer": "<one sentence>"},\n'
        '      "density": {"per_mark": {"<still>#<n>": <1-5>}, "most_text": "<still>#<n>", "answer": "<one sentence>"},\n'
        '      "hard_to_look_at": [{"mark": "<still>#<n>", "text": "<the text>", "why": "<small, faint, long or crowded>"}],\n'
        '      "read_twice": [{"mark": "<still>#<n>", "text": "<the text>", "why": "<one sentence>"}]\n'
        '    }\n'
        '  },\n'
        '  "rules": {\n'
        '    "<letter>": {"O1": ["pass" or "fail", "<evidence citing marks>"], "O2": [...], "O3": [...], "O4": [...]}\n'
        '  },\n'
    )
    if has_pairs:
        pres += (
            '  "pairwise": {\n'
            '    "<pair id>": {"first_look": "<letter>", "density": "<letter>", "hard_to_look_at": "<letter>", "read_twice": "<letter>"}\n'
            '  },\n'
        )
    return pres
