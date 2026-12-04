"""Write fresh G1 fixture variants for the owner's timed look (#525).

Usage:
    python3 g1_variant.py <live-state.json> <out-dir> --first dispatch|workspace [--seed N] [--avoid DIR ...]

Each layout gets its own variant of the #67 live state: every issue and pull
request number is replaced by a fresh one, free-text replies are replaced by
phrases from a pool, and the decision cards are shuffled. The two layouts
share no number or reply, so the first look cannot answer the second.
Each --avoid directory holds earlier rounds: every issue or pull request
number and pool reply in its JSON and Markdown files is left out of the draw.

Creates:
    <out-dir>/dispatch/state.json
    <out-dir>/workspace/state.json
    <out-dir>/truth.json    ground truth per layout (each ask's ticket, replies and
                            target, and every ticket label the still shows),
                            the seed and the first layout
"""

from __future__ import annotations

import argparse
import json
import random
import re
from pathlib import Path
from typing import Any

LAYOUTS = ("dispatch", "workspace")
STOCK_REPLIES = {"merge", "hold", "skip", "launch", "retry", "dismiss"}
REPLY_POOL = [
    "signing ready", "certs ready", "keys ready", "go ahead", "proceed",
    "unblock", "resume", "accounts ready", "vendor ready", "docs ready",
    "quota ready", "access ready",
]
NUMBER_RE = re.compile(r"(#|/issues/|/pull/)(\d+)\b")


def numbers_in(text: str) -> set[int]:
    return {int(m.group(2)) for m in NUMBER_RE.finditer(text)}


def fresh_numbers(rng: random.Random, originals: set[int], taken: set[int]) -> dict[int, int]:
    pool = [n for n in range(100, 1000) if n not in originals and n not in taken]
    picks = rng.sample(pool, len(originals))
    return dict(zip(sorted(originals), picks))


def renumber(obj: Any, mapping: dict[int, int]) -> Any:
    if isinstance(obj, str):
        return NUMBER_RE.sub(lambda m: f"{m.group(1)}{mapping[int(m.group(2))]}", obj)
    if isinstance(obj, list):
        return [renumber(v, mapping) for v in obj]
    if isinstance(obj, dict):
        return {k: renumber(v, mapping) for k, v in obj.items()}
    return obj


def replace_replies(state: dict[str, Any], rng: random.Random, taken: set[str]) -> dict[str, str]:
    free = sorted({
        o for c in state.get("cards", []) for o in (c.get("options") or [])
        if o.lower() not in STOCK_REPLIES
    })
    pool = [p for p in REPLY_POOL if p not in free and p not in taken]
    picks = rng.sample(pool, len(free))
    mapping = dict(zip(free, picks))
    for card in state.get("cards", []):
        card["options"] = [mapping.get(o, o) for o in card.get("options") or []]
        text = card.get("text", "")
        for old, new in mapping.items():
            text = text.replace(f'"{old}"', f'"{new}"')
        card["text"] = text
    return mapping


def make_variant(
    state: dict[str, Any], rng: random.Random, taken_numbers: set[int], taken_replies: set[str]
) -> tuple[dict[str, Any], dict[int, int], dict[str, str]]:
    originals = numbers_in(json.dumps(state))
    mapping = fresh_numbers(rng, originals, taken_numbers)
    variant = renumber(state, mapping)
    replies = replace_replies(variant, rng, taken_replies)
    rng.shuffle(variant["cards"])
    return variant, mapping, replies


TARGET_RE = re.compile(r"https://github\.com/([\w.-]+/[\w.-]+)/(pull|issues)/(\d+)")


def target_for(card: dict[str, Any]) -> str | None:
    m = TARGET_RE.search(card.get("text") or "")
    return f"{m[1]} {'PR' if m[2] == 'pull' else 'issue'} #{m[3]}" if m else None


def truth_for(state: dict[str, Any]) -> list[dict[str, Any]]:
    return [
        {"ticket": c["label"], "reply": (c.get("options") or [""])[0], "options": c.get("options") or [], "target": target_for(c)}
        for c in state.get("cards", [])
    ]


def visible_for(state: dict[str, Any]) -> list[str]:
    labels = {c.get("label") for c in state.get("cards", [])}
    labels |= {t.get("label") for t in state.get("tree", [])}
    return sorted(x for x in labels if x)


def avoided(dirs: list[Path]) -> tuple[set[int], set[str]]:
    text = "\n".join(
        f.read_text(encoding="utf-8", errors="ignore")
        for d in dirs for f in sorted(d.rglob("*")) if f.suffix in (".json", ".md")
    )
    return numbers_in(text), {p for p in REPLY_POOL if p in text}


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("state", type=Path)
    parser.add_argument("out_dir", type=Path)
    parser.add_argument("--first", choices=LAYOUTS, required=True,
                        help="Layout the owner looks at first; alternate it from the previous round")
    parser.add_argument("--seed", type=int, default=None)
    parser.add_argument("--avoid", type=Path, action="append", default=[],
                        help="Directory of earlier rounds whose numbers and replies the draw leaves out")
    args = parser.parse_args()

    seed = args.seed if args.seed is not None else random.SystemRandom().randrange(1 << 30)
    rng = random.Random(seed)
    base = json.loads(args.state.read_text(encoding="utf-8"))
    original_numbers = numbers_in(json.dumps(base))
    taken_numbers, taken_replies = avoided(args.avoid)
    truth: dict[str, Any] = {"seed": seed, "first": args.first, "source": args.state.name,
                             "avoid": [d.as_posix() for d in args.avoid], "layouts": {}}
    for layout in LAYOUTS:
        variant, mapping, replies = make_variant(json.loads(json.dumps(base)), rng, taken_numbers, taken_replies)
        taken_numbers |= set(mapping.values()) | original_numbers
        taken_replies |= set(replies.values())
        dest = args.out_dir / layout
        dest.mkdir(parents=True, exist_ok=True)
        (dest / "state.json").write_text(json.dumps(variant, indent=1) + "\n", encoding="utf-8")
        truth["layouts"][layout] = {"waiting": truth_for(variant), "visible": visible_for(variant)}
    (args.out_dir / "truth.json").write_text(json.dumps(truth, indent=2) + "\n", encoding="utf-8")
    print(f"Wrote G1 variants for {', '.join(LAYOUTS)} in {args.out_dir} (seed {seed}, first {args.first})")


if __name__ == "__main__":
    main()
