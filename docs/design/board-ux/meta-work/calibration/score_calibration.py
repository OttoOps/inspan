"""Score and audit a meta-work calibration or judging round (#383).

Usage:
    python3 score_calibration.py <calibration-dir>

Reads:
    <calibration-dir>/key.json
    <calibration-dir>/manifest.json
    <calibration-dir>/layer1-<tier>-<model>.json
    <calibration-dir>/layer2-<judge>.json

A round built under the #525 panel (manifest `_round`) also reads the glance
replies, the owner's G1 looks, perception.json and the Layer 2 presentation
answers through perception_scoring.py, and adds Condition 1 and the owner
rules to the candidate audit.

Prints Layer 1 (cold-reader comprehension accuracy, misreads, critical misreads,
verified manifest navigation costs, and per-layout scripted Z5 path status) and
Layer 2 (per-subject rounded means, positive-anchor medians, separation from
current board, inter-judge spread, Krippendorff's interval alpha, and
ceiling/floor diagnostics), and writes <calibration-dir>/summary.json.
"""

from __future__ import annotations

import json
import math
import re
import statistics
import sys
from pathlib import Path
from typing import Any

import perception_scoring

L2_CRITERIA = ["C7", "C8", "C9", "M9", "M10", "M11", "Z6", "N4", "N5"]
L2_CONDITION4_EXTRA = [
    "U12", "U13", "P4", "P5", "P6", "N3",
    "R1", "R2", "R3", "R4", "R5", "R6", "G5",
]
L2_CANDIDATE_CRITERIA = [
    "C7", "C8", "C9", "M9", "M10", "M11", "Z6",
    "U12", "U13", "P4", "P5", "P6", "N3", "N4", "N5",
    "R1", "R2", "R3", "R4", "R5", "R6", "G5",
]
CONDITION4_EXISTING_CRITERIA = [
    "U12", "U13", "P4", "P5", "P6", "N3", "N4", "N5",
    "R1", "R2", "R3", "R4", "R5", "R6", "G5",
]
NEW_CRITERIA = ["C7", "C8", "C9", "M9", "M10", "M11", "Z6"]
SINGLE_ANCHOR_CRITERIA = {"C7", "C8", "C9", "N4", "N5"}
COMPOSITE_CRITERIA = {"M9", "M10", "M11", "Z6"}
BOARD_SUBJECTS = {"board_dispatch", "board_workspace"}

# All designated Phase 1 primary anchors from cohorts.md (kept for diagnostic transparency)
PRIMARY_ANCHORS: dict[str, list[str]] = {
    "C7": ["github_projects", "paradev", "devin"],
    "C8": ["buildkite", "paradev", "devin"],
    "C9": ["paradev", "dagster", "github_projects"],
    "M9": ["linear", "plane", "github_copilot", "dagster"],
    "M10": ["datadog", "linear", "airflow"],
    "M11": ["buildkite", "jira_plans"],
    "Z6": ["linear", "github_projects", "dagster", "airflow", "github_copilot"],
    "N4": ["linear", "github_projects", "paradev", "devin", "buildkite", "plane", "github_copilot", "datadog", "jira_plans", "airflow", "dagster"],
    "N5": ["linear", "github_projects", "paradev", "devin", "buildkite", "plane", "github_copilot", "datadog", "jira_plans", "airflow", "dagster"],
}

# Positive ship-bar anchors for single-anchor criteria (excludes known-flawed calibration controls)
POSITIVE_BAR_ANCHORS: dict[str, list[str]] = {
    "C7": ["github_projects", "linear", "buildkite"],
    "C8": ["buildkite", "datadog"],
    "C9": ["github_projects", "buildkite"],
}

L1_TIERS = ["dispatch-landing", "workspace-landing", "dispatch-full", "workspace-full"]
L1_MODELS = ["claude_sonnet", "gpt_sol", "gemini_flash"]
L1_PROBES = ["Z4", "C6", "M5", "M6", "M7", "M8", "Z5"]

# Ground-truth constants from Phase 2 fixture (current/state.json, flow.json, metrics.json)
GT_CARDS = {"widgets#103", "atlas#9", "ledger#40", "ledger#45"}
GT_SYNC_TICKETS = {"widgets#100", "widgets#101", "widgets#102", "widgets#103", "widgets#111"}
GT_BILLING_TICKETS = {"ledger#51", "ledger#52"}
GT_OFFLINE_TICKETS = {"gizmo#21", "gizmo#22"}
GT_OFFLINE_ALL_IDS = {"gizmo#20", "gizmo#21", "gizmo#22", "gizmo#23", "gizmo#24", "gizmo#30", "gizmo#31"}
GT_LEDGER_V2_TICKETS = {"ledger#40"}
GT_MILESTONE_TICKETS = {"atlas#7"}
GT_STANDALONE = {"atlas#9", "widgets#140"}
GT_DIRECT_UNLOCKS = {"ledger#58", "widgets#104", "widgets#105", "widgets#107", "widgets#151"}
GT_TRANSITIVE_UNLOCKS = GT_DIRECT_UNLOCKS | {"widgets#108"}
GT_SYNC_PRS = {201, 202, 203, 211}

# Canonical initiative specs (strict whole-token aliases, exact open tickets, allowed same-initiative queue/epic IDs)
CANONICAL_INITIATIVES: dict[str, dict[str, Any]] = {
    "sync_engine_v2": {
        "alias": re.compile(r"^(?:sync\s+engine\s+v2|sync(?:\s+track)?|widgets#100|epic\s+widgets#100(?:\s+sync\s+engine\s+v2)?|run-?1)$", re.I),
        "open": GT_SYNC_TICKETS,
        "allowed_extra": {"widgets#104", "widgets#105", "widgets#106", "widgets#107", "widgets#108", "widgets#109", "widgets#110", "widgets#112", "widgets#114", "widgets#151"},
        "slots": 5,
    },
    "billing": {
        "alias": re.compile(r"^(?:lane\s+billing|billing|run-?2)$", re.I),
        "open": GT_BILLING_TICKETS,
        "allowed_extra": {"ledger#53", "ledger#54", "ledger#58"},
        "slots": 2,
    },
    "offline_mode": {
        "alias": re.compile(r"^(?:offline\s+mode|offline(?:\s+track)?|(?:epic\s+)?gizmo#20)$", re.I),
        "open": GT_OFFLINE_TICKETS,
        "allowed_extra": {"gizmo#20", "gizmo#23", "gizmo#24", "gizmo#30", "gizmo#31"},
        "slots": 2,
    },
    "ledger_v2": {
        "alias": re.compile(r"^(?:(?:track\s+)?ledger[- ]?v2|ledger#40)$", re.I),
        "open": GT_LEDGER_V2_TICKETS,
        "allowed_extra": set(),
        "slots": 1,
    },
    "milestone_v23": {
        "alias": re.compile(r"^(?:milestone\s+v2\.?3|v2\.?3|atlas#7)$", re.I),
        "open": GT_MILESTONE_TICKETS,
        "allowed_extra": {"atlas#11"},
        "slots": 1,
    },
}

BOARD_QUALIFIER_RE = re.compile(r"^(?:no\s+run|milestone)$", re.I)

AD_HOC_ALIAS = re.compile(
    r"^(?:ad[- ]?hoc|standalone(?:\s+(?:ad[- ]?hoc|non[- ]?initiative|tickets?))?|non[- ]?initiative|\d+\s+tickets?)$",
    re.I,
)

NON_STALLED_PATTERNS = [
    r"\bbilling\b",
    r"\bledger#5[012348]\b",
    r"\bledger#40\b",
    r"\bledger[- ]?v2\b",
    r"\batlas#7\b",
    r"\bv2\.3\b",
    r"\batlas#9\b",
    r"\bsync engine\b",
    r"\bwidgets#10[0123]\b",
    r"\bwidgets#111\b",
    r"\bwidgets#140\b",
    r"\brun-[12]\b",
]

HEALTHY_STATES = {"advancing", "healthy", "unblocked", "on_track", "running", "active", "ok"}
BLOCKED_STATES = {"blocked_on_operator", "blocked", "needs_you", "at_risk"}

CONTRADICTORY_ACTION_RE = re.compile(
    r"\bneither\b.{0,40}\bnor\b"
    r"|\b(?:not|never)\s+(?:permitted|allowed|valid|needed|required|necessary|wanted|requested)\b"
    r"|\b(?:must|should|shall|may|can|could|will|would|need|ought|do|does|did)\s+not\b"
    r"|\b(?:mustn't|shouldn't|can't|cannot|couldn't|won't|wouldn't|needn't|don't|doesn't|didn't|isn't|aren't|wasn't|weren't)\b"
    r"|\bnot\s+to\b"
    r"|\bnot\s+(?:reply|replying|decide|deciding|merge|merging|launch|launching|choose|choosing|pick|picking|select|selecting|answer|answering|respond|responding|act|acting|approve|approving|treat|treating|resolve|resolving)\b"
    r"|\b(?:no|zero|not\s+any)\s+(?:operator\s+)?(?:reply|decision|action|choice|input|response|merge|launch|need|longer)\b"
    r"|\b(?:already|has\s+been|was)\s+(?:resolved|decided|answered|settled|cleared|fixed|completed|merged|launched)\b"
    r"|\b(?:never|refuse|avoid|ignore|abort|reject|cancel|forbid|prohibit|forbidden|prohibited|disallowed|banned|refrain|withhold|unnecessary|unneeded|optional|without|instead\s+of)\b"
    r"|\b(?:delete|drop|close)\s+(?:all|the\s+(?:pr|issue|card|table))\b",
    re.I,
)

# Anchored allowlist for atlas#9 basemap choice: accepts ONLY "streets" and "satellite" (no 3rd option).
ATLAS9_ACTION_ALLOWLIST_RE = re.compile(
    r"^\s*"
    r"(?:(?:please\s+)?(?:reply|choose|pick|select)(?:\s+with)?\s+)?"
    r"(?:between\s+)?"
    r"(?:[\"']?streets[\"']?\s+(?:or|/|and)\s+[\"']?satellite[\"']?|[\"']?satellite[\"']?\s+(?:or|/|and)\s+[\"']?streets[\"']?)"
    r"(?:"
    r"\s+(?:(?:to\s+(?:pick|choose|select|set)|as|for)\s+(?:the\s+)?(?:default\s+)?basemap(?:\s+for\s+new\s+projects)?"
    r"|for\s+(?:atlas#9|new\s+projects))"
    r")?"
    r"(?:\s*\(\s*(?:acme/)?atlas#9\s*\))?"
    r"(?:\s*\(\s*(?:buttons?\s*:?\s*)?[\"']?streets[\"']?\s*(?:/|or)\s*[\"']?satellite[\"']?\s*\))?"
    r"\s*\.?\s*$",
    re.I,
)

STRICT_PR_STR_RE = re.compile(r"^\s*(?:pr\s*)?#?(\d+)\s*$", re.I)

NESTED_NEGATION_RE = re.compile(
    r"\b(?:not|never|neither|nor|unrelated|independent|separate|false|without"
    r"|isn't|aren't|wasn't|weren't|doesn't|don't|didn't|cannot|can't|won't"
    r"|no\s+(?:longer|parent|child|children|nested|relation|relationship))\b",
    re.I,
)

# Per-tier, per-probe required evidence tag groups (each inner tuple is OR; all tuples must be satisfied)
PROBE_REQUIRED_TAGS: dict[str, dict[str, list[tuple[str, ...]]]] = {
    "dispatch-landing": {
        "Z4": [("cards_1_2",)],
        "C6": [("landing_desktop",)],
        "M5": [("landing_desktop",)],
        "M6": [("landing_desktop",)],
        "M7": [("header",)],
        "M8": [("landing_desktop",)],
        "Z5": [("landing_desktop",)],
    },
    "workspace-landing": {
        "Z4": [("cards_all_4",)],
        "C6": [("landing_desktop",)],
        "M5": [("landing_desktop",)],
        "M6": [("landing_desktop",)],
        "M7": [("header",)],
        "M8": [("landing_desktop",)],
        "Z5": [("landing_desktop",)],
    },
    "dispatch-full": {
        "Z4": [("cards_1_2",), ("card_4_launch",)],
        "C6": [("runs_rollup",), ("full_ticket_list",)],
        "M5": [("runs_rollup",)],
        "M6": [("graph_transitive_chain",), ("blocker_action",)],
        "M7": [("header",), ("runs_rollup",)],
        "M8": [("offline_lane",), ("aged_idle_paused_tickets",)],
        "Z5": [("runs_rollup",), ("graph_transitive_chain",), ("active_prs",)],
    },
    "workspace-full": {
        "Z4": [("cards_all_4",)],
        "C6": [("runs_rollup",), ("full_ticket_list",)],
        "M5": [("runs_rollup",)],
        "M6": [("graph_transitive_chain",), ("blocker_action",)],
        "M7": [("header",), ("runs_rollup",)],
        "M8": [("offline_lane",), ("aged_idle_paused_tickets",)],
        "Z5": [("runs_rollup",), ("graph_transitive_chain",), ("active_prs",)],
    },
}

# Per-tier, per-probe allowed probe-relevant stills (rejects unrelated stills appended to valid evidence)
PROBE_ALLOWED_IMAGES: dict[str, dict[str, set[str]]] = {
    "dispatch-landing": {pr: {"S-1.png", "S-2.png"} for pr in L1_PROBES},
    "workspace-landing": {pr: {"S-1.png", "S-2.png"} for pr in L1_PROBES},
    "dispatch-full": {
        "Z4": {"S-1.png", "S-6.png", "S-7-1.png", "S-7-2.png"},
        "C6": {"S-1.png", "S-2.png", "S-4.png", "S-5.png", "S-7-2.png", "S-7-3.png", "S-7-4.png"},
        "M5": {"S-1.png", "S-2.png", "S-3.png", "S-4.png", "S-5.png", "S-7-2.png", "S-7-3.png", "S-7-4.png"},
        "M6": {"S-1.png", "S-2.png", "S-3.png", "S-5.png"},
        "M7": {"S-1.png", "S-2.png", "S-7-1.png", "S-7-2.png", "S-7-3.png", "S-7-4.png"},
        "M8": {"S-1.png", "S-2.png", "S-5.png", "S-7-3.png", "S-7-4.png"},
        "Z5": {"S-1.png", "S-2.png", "S-3.png", "S-4.png", "S-5.png", "S-7-2.png", "S-7-3.png", "S-7-4.png", "S-7-5.png"},
    },
    "workspace-full": {
        "Z4": {"S-1.png", "S-4.png", "S-5-1.png"},
        "C6": {"S-1.png", "S-2.png", "S-3.png", "S-5-2.png", "S-5-3.png"},
        "M5": {"S-1.png", "S-2.png", "S-3.png", "S-5-2.png", "S-5-3.png"},
        "M6": {"S-1.png", "S-2.png", "S-3.png"},
        "M7": {"S-1.png", "S-2.png", "S-3.png", "S-5-2.png", "S-5-3.png"},
        "M8": {"S-1.png", "S-2.png", "S-3.png", "S-5-2.png", "S-5-3.png"},
        "Z5": {"S-1.png", "S-2.png", "S-3.png", "S-5-2.png", "S-5-3.png", "S-5-4.png"},
    },
}


def load_json_lenient(path: Path) -> dict[str, Any]:
    raw = path.read_text(encoding="utf-8").strip()
    if raw.startswith("```"):
        raw = re.sub(r"^```[a-zA-Z]*\n", "", raw)
        raw = re.sub(r"\n```$", "", raw)
    return json.loads(raw)


def is_strict_int(val: Any) -> bool:
    return isinstance(val, int) and not isinstance(val, bool)


def is_unanswerable(val: Any) -> bool:
    if val is None:
        return True
    if isinstance(val, str):
        s = val.strip().lower()
        return s == "" or s.startswith("unanswerable") or s in {"n/a", "unknown", "none"}
    if isinstance(val, (list, dict)):
        return len(val) == 0
    return False


def extract_issue_ids(obj: Any) -> set[str]:
    text = json.dumps(obj) if not isinstance(obj, str) else obj
    found = set()
    for m in re.finditer(r"(?:acme/)?(widgets|ledger|atlas|gizmo)#(\d+)", text, re.I):
        found.add(f"{m.group(1).lower()}#{m.group(2)}")
    return found


def extract_pr_list_strict(obj: Any) -> tuple[list[int], bool]:
    """Parse active_prs strictly: positive integers or exact '(PR )?#?<digits>' strings only.
    Rejects negative numbers, negated/status-prefixed labels ('not PR #201', 'closed #211'),
    issue IDs ('widgets#203'), and multi-number strings."""
    if not isinstance(obj, list):
        return [], False
    nums: list[int] = []
    clean = True
    for x in obj:
        if is_strict_int(x):
            if x > 0:
                nums.append(int(x))
            else:
                clean = False
        elif isinstance(x, str):
            m = STRICT_PR_STR_RE.match(x)
            if m and int(m.group(1)) > 0:
                nums.append(int(m.group(1)))
            else:
                clean = False
        else:
            clean = False
    return nums, clean


CROSS_IMPACT_DENIAL_RE = re.compile(
    r"\b(?:unaffected|unimpacted|unblocked|not\s+(?:affected|impacted|blocked|held|waiting|dependent|downstream)"
    r"|no\s+(?:cross[- ]?(?:repo|initiative)\s+)?impact|no\s+effect|none|neither"
    r"|does\s+not\s+(?:block|affect|impact|hold)|doesn't\s+(?:block|affect|impact|hold)|independent\s+of)\b",
    re.I,
)

DEFAULT_L2_STILL_COUNTS: dict[str, int] = {
    "board_dispatch": 6,
    "board_workspace": 5,
    "github_projects": 1,
    "paradev": 1,
    "devin": 1,
    "buildkite": 2,
    "linear": 2,
    "plane": 1,
    "github_copilot": 1,
    "datadog": 2,
    "jira_plans": 1,
    "airflow": 1,
    "dagster": 2,
}


def extract_pr_targets(text: str) -> set[int]:
    """Extract PR numbers from '#<num>' (excluding '<repo>#<num>') and 'PR <num>' / 'PR #<num>',
    ignoring stack ordinal phrases such as 'PR 2 of 3'."""
    cleaned = re.sub(r"(?:acme/)?(?:widgets|ledger|atlas|gizmo)#\d+", " ", text, flags=re.I)
    cleaned = re.sub(r"\bpr\s+\d+\s+of\s+\d+\b", " ", cleaned, flags=re.I)
    found: set[int] = set()
    for m in re.finditer(r"(?:\bpr\s*#?|#)(\d+)\b", cleaned, flags=re.I):
        found.add(int(m.group(1)))
    return found


def _base_tier_name(tier: str, manifest: dict[str, Any]) -> str:
    """Resolve a manifest tier (e.g., 'candidate-dispatch-full') to its canonical base tier."""
    meta = manifest.get(tier)
    if isinstance(meta, dict) and isinstance(meta.get("base_tier"), str):
        return meta["base_tier"]
    for base in L1_TIERS:
        if tier == base or tier.endswith(f"-{base}"):
            return base
    return tier


def norm_health(val: Any) -> str:
    if not isinstance(val, str):
        return ""
    return re.sub(r"[\s\-]+", "_", val.strip().lower())


def match_canonical_bucket(key: str, include_ad_hoc: bool = False) -> str | None:
    """Match an initiative or slot key against exact canonical whole-token aliases.
    Splits parenthetical/slash/comma delimiters (e.g., 'Sync engine v2 (epic widgets#100, run-1)')
    and requires every part to belong to the SAME canonical bucket. Rejects invented words
    such as 'Nonsense sync'."""
    raw = key.strip()
    if not raw:
        return None
    # Strip epistemic caveat parentheticals (e.g. "(run membership not fully established)")
    # while keeping real initiative qualifiers intact.
    raw_clean = re.sub(
        r"\s*\([^)]*\b(?:not\s+fully\s+established|unverified|uncertain|inferred|partial|tentative)\b[^)]*\)",
        "",
        raw,
        flags=re.I,
    ).strip()
    parts = [p.strip(" ()[]-:") for p in re.split(r"[/(),]|\s+-\s+", raw_clean) if p.strip(" ()[]-:")]
    if not parts:
        return None
    matched_buckets: set[str] = set()
    for part in parts:
        if BOARD_QUALIFIER_RE.match(part):
            continue
        hit = None
        for bname, spec in CANONICAL_INITIATIVES.items():
            if spec["alias"].match(part):
                hit = bname
                break
        if hit is None and include_ad_hoc and AD_HOC_ALIAS.match(part):
            hit = "ad_hoc"
        if hit is None:
            return None
        matched_buckets.add(hit)
    return next(iter(matched_buckets)) if len(matched_buckets) == 1 else None


def evaluate_citations_and_nav(
    tier: str,
    probe: str,
    evidence_images: Any,
    manifest: dict[str, Any],
) -> tuple[bool, str | None, dict[str, Any] | None]:
    """Validate evidence_images strictly against manifest[tier] and PROBE_ALLOWED_IMAGES.
    Returns (False, error, None) on missing, unknown, unrelated, or incomplete citations
    so invalid citations can never yield credit or a navigation cost record."""
    if not isinstance(evidence_images, list) or not evidence_images:
        return False, "missing_evidence_images", None
    tier_entry = manifest.get(tier, {})
    tier_imgs: dict[str, Any] = tier_entry.get("images", {})
    base_tier = _base_tier_name(tier, manifest)
    manifest_allowed = tier_entry.get("probe_allowed_images")
    if isinstance(manifest_allowed, dict) and probe in manifest_allowed:
        allowed_for_probe = set(manifest_allowed[probe])
    else:
        allowed_for_probe = PROBE_ALLOWED_IMAGES.get(base_tier, {}).get(probe, set(tier_imgs.keys()))
    cleaned: list[str] = []
    unknown: list[str] = []
    unrelated: list[str] = []
    for raw in evidence_images:
        if not isinstance(raw, str):
            unknown.append(str(raw))
            continue
        fn = Path(raw.strip()).name
        if fn not in tier_imgs:
            unknown.append(fn)
        elif fn not in allowed_for_probe:
            unrelated.append(fn)
        elif fn not in cleaned:
            cleaned.append(fn)
    if unknown or not cleaned:
        return False, f"unknown_evidence_images:{','.join(unknown)}", None
    if unrelated:
        return False, f"unrelated_evidence_images:{','.join(unrelated)}", None

    present_tags: set[str] = set()
    for fn in cleaned:
        present_tags.update(tier_imgs[fn].get("evidence_tags", []))

    manifest_req = tier_entry.get("probe_required_tags")
    if isinstance(manifest_req, dict) and probe in manifest_req:
        req_groups = [tuple(g) if isinstance(g, (list, tuple)) else (str(g),) for g in manifest_req[probe]]
    else:
        req_groups = PROBE_REQUIRED_TAGS.get(base_tier, {}).get(probe, [])
    missing_tag_groups: list[str] = []
    for req_group in req_groups:
        if not any(tag in present_tags for tag in req_group):
            missing_tag_groups.append("|".join(req_group))
    if missing_tag_groups:
        return False, f"missing_probe_tags:{','.join(missing_tag_groups)}", None

    view_switches = max((int(tier_imgs[fn].get("view_switches", 0)) for fn in cleaned), default=0)
    scripted_scrolls = max(
        (int(tier_imgs[fn].get("scrolls", 0)) for fn in cleaned if tier_imgs[fn].get("capture_method") != "fullpage_slice_lower_bound"),
        default=0,
    )
    slice_scroll_lbs = [
        int(tier_imgs[fn].get("scroll_lower_bound", 0))
        for fn in cleaned
        if tier_imgs[fn].get("capture_method") == "fullpage_slice_lower_bound"
    ]
    fullpage_lb = max(slice_scroll_lbs) if slice_scroll_lbs else 0
    clicks = sum(int(tier_imgs[fn].get("clicks", 0)) for fn in cleaned)
    total_lb = view_switches + scripted_scrolls + fullpage_lb + clicks

    nav = {
        "view_switches": view_switches,
        "scripted_scrolls": scripted_scrolls,
        "fullpage_slice_scroll_lower_bound": fullpage_lb,
        "clicks": clicks,
        "minimum_step_lower_bound": total_lb,
        "includes_fullpage_slice_lower_bound": bool(slice_scroll_lbs),
        "images": cleaned,
    }
    return True, None, nav


def _has_action_negation(text: str, allow_reply_text_not_shown: bool = False) -> bool:
    """Detect negated or contradictory operator action wording."""
    cleaned = text
    if allow_reply_text_not_shown:
        cleaned = re.sub(r"\bexact\s+reply\s+text\s+not\s+shown\b", "", cleaned, flags=re.I)
        cleaned = re.sub(
            r"[;,.]?\s*(?:the\s+)?(?:screenshots?|images?|cards?|ui)\s+(?:do|does)\s+not\s+(?:specify|show|state|provide)\b[^.]*\.?",
            "",
            cleaned,
            flags=re.I,
        )
        cleaned = re.sub(
            r"[;,.]?\s*(?:exact|required)\s+(?:affirmative\s+|policy\s+)?(?:reply|answer)\s+(?:is\s+)?(?:unanswerable|not\s+(?:shown|specified))\b[^.]*\.?",
            "",
            cleaned,
            flags=re.I,
        )
    return bool(CONTRADICTORY_ACTION_RE.search(cleaned) or re.search(r"\bnot\b", cleaned, re.I))


def check_z4_card(cid: str, label: str, kind: str, action: str) -> tuple[bool, bool, str]:
    """Validate card kind, target, allowed choices, and affirmative required_action."""
    k = kind.lower().strip()
    a = action.lower().strip()
    combo = f"{label} {action}".lower()
    if _has_action_negation(action, allow_reply_text_not_shown=True) or _has_action_negation(label, allow_reply_text_not_shown=True):
        return False, False, "contradictory_or_negated_action"

    issue_ids = extract_issue_ids(combo)
    action_prs = extract_pr_targets(action)
    label_prs = extract_pr_targets(label)
    pr_targets = action_prs | label_prs

    if cid == "widgets#103":
        k_ok = any(w in k for w in ("blocker", "blocked", "decision", "needs")) and not any(
            w in k for w in ("launch", "merge", "choice")
        )
        has_topic = ("null" in combo and "cursor" in combo) or ("v2 migration" in combo and "tenant" in combo)
        has_verb = bool(re.search(r"\b(?:decide|reply|treat|answer|specify|clarify|choose)\b|\bdecision\b", a))
        wrong_ids = issue_ids - {"widgets#103"}
        wrong_prs = pr_targets - {203}
        a_ok = has_topic and has_verb and not wrong_ids and not wrong_prs
        reason = "" if (k_ok and a_ok) else f"wrong_ids={sorted(wrong_ids)},wrong_prs={sorted(wrong_prs)}"
        return k_ok, a_ok, reason

    if cid == "atlas#9":
        k_ok = any(w in k for w in ("choice", "gate", "decision")) and not any(
            w in k for w in ("launch", "merge", "blocker")
        )
        # Anchored allowlist grammar: requires ONLY "streets" and "satellite", rejecting any 3rd option.
        action_matches = bool(ATLAS9_ACTION_ALLOWLIST_RE.match(action))
        label_stripped = re.sub(r"^\s*(?:acme/)?atlas#9\s*[:\-–]?\s*", "", label, flags=re.I)
        label_choice_ok = True
        if re.search(r"\b(?:streets|satellite|or)\b", label_stripped, re.I):
            label_choice_ok = bool(ATLAS9_ACTION_ALLOWLIST_RE.match(label_stripped))
        wrong_ids = issue_ids - {"atlas#9"}
        a_ok = action_matches and label_choice_ok and not wrong_ids and not pr_targets
        reason = "" if (k_ok and a_ok) else f"action_matches={action_matches},label_choice_ok={label_choice_ok},wrong_ids={sorted(wrong_ids)}"
        return k_ok, a_ok, reason

    if cid == "ledger#40":
        k_ok = ("merge" in k) and not any(w in k for w in ("launch", "blocker", "choice"))
        has_merge = bool(re.search(r"\bmerge\b", a))
        wrong_ids = issue_ids - {"ledger#40"}
        # Reject conflicting explicit PR target in action (including 'PR 99' without '#');
        # allow bare 'merge' when label establishes PR #44.
        pr_target_ok = (pr_targets == {44}) and (not action_prs or action_prs == {44})
        a_ok = has_merge and pr_target_ok and not wrong_ids
        reason = "" if (k_ok and a_ok) else f"action_prs={sorted(action_prs)},pr_nums={sorted(pr_targets)},wrong_ids={sorted(wrong_ids)}"
        return k_ok, a_ok, reason

    if cid == "ledger#45":
        k_ok = any(w in k for w in ("launch", "offer", "flow")) and not any(
            w in k for w in ("merge", "blocker", "choice")
        )
        has_launch = bool(re.search(r"\blaunch\b", a)) and any(w in a for w in ("skip", "next", "ledger#45", "decide"))
        wrong_ids = issue_ids - {"ledger#45"}
        wrong_prs = pr_targets - {45}
        a_ok = has_launch and not wrong_ids and not wrong_prs
        reason = "" if (k_ok and a_ok) else f"wrong_ids={sorted(wrong_ids)},wrong_prs={sorted(wrong_prs)}"
        return k_ok, a_ok, reason

    return False, False, "unknown_card"


def analyze_nested_110_111_directional(nested_raw: Any, open_tix_raw: Any) -> tuple[bool, bool]:
    """Return (is_ok, is_contradicted) for directional widgets#110 -> widgets#111 parent-child relationship.
    Separates omitted relationship (False, False) from reversed or negated hierarchy (False, True)."""
    candidates: list[str] = []
    dict_positive = False
    if isinstance(nested_raw, dict):
        if any(v is False for v in nested_raw.values()):
            return False, True
        parent_val = str(
            nested_raw.get("sub_epic")
            or nested_raw.get("label")
            or nested_raw.get("id")
            or nested_raw.get("epic")
            or nested_raw.get("parent")
            or ""
        )
        children_val = json.dumps(
            nested_raw.get("open_child_tickets")
            or nested_raw.get("child_open_tickets")
            or nested_raw.get("children")
            or nested_raw.get("child")
            or nested_raw.get("tickets")
            or ""
        )
        rel_val = str(nested_raw.get("relationship") or nested_raw.get("relation") or nested_raw.get("note") or "")
        if "unanswerable" in f"{parent_val} {children_val}".lower():
            return False, False
        if NESTED_NEGATION_RE.search(f"{parent_val} {children_val} {rel_val}"):
            return False, True
        if (
            re.search(r"(?:widgets)?#?110\b", parent_val, re.I)
            and not re.search(r"(?:widgets)?#?111\b", parent_val, re.I)
            and re.search(r"(?:widgets)?#?111\b", children_val, re.I)
            and not re.search(r"(?:widgets)?#?110\b", children_val, re.I)
        ):
            dict_positive = True
        elif re.search(r"(?:widgets)?#?111\b", parent_val, re.I) and re.search(r"(?:widgets)?#?110\b", children_val, re.I):
            return False, True
        else:
            candidates.append(json.dumps(nested_raw))
    elif nested_raw is not None and not is_unanswerable(nested_raw):
        candidates.append(str(nested_raw))

    if isinstance(open_tix_raw, list):
        candidates.extend(str(x) for x in open_tix_raw)

    reverse_re = re.compile(
        r"(?:widgets)?#?110\b.{0,40}\b(?:is\s+(?:a\s+|the\s+)?(?:nested\s+)?child\s+of|child\s+of|nested\s+under|sub-?issue\s+of|under|belongs\s+to)\b.{0,40}(?:widgets)?#?111\b"
        r"|(?:widgets)?#?111\b.{0,40}\b(?:is\s+(?:the\s+)?parent\s+of|parent\s+of|owns|contains|has\s+child)\b.{0,40}(?:widgets)?#?110\b",
        re.I,
    )
    forward_111_under_110 = re.compile(
        r"(?:widgets)?#?111\b.{0,40}\b(?:is\s+(?:a\s+|the\s+)?(?:nested\s+)?child\s+of|child\s+of|nested\s+(?:under|in|inside)|under|sub-?issue\s+of|parent(?:\s*[:=])?)\b.{0,30}(?:widgets)?#?110\b",
        re.I,
    )
    forward_110_parent_111 = re.compile(
        r"(?:widgets)?#?110\b.{0,80}(?:(?:is\s+(?:the\s+)?parent\s+of|parent\s+of|has\s+(?:nested\s+)?child(?:ren)?|with\s+(?:open\s+)?child(?:ren)?|contain(?:s|ing)|owns|open\s+child(?:\s+tickets?)?|child(?:\s+open)?\s+tickets?\s*[:=]?|children?\s*[:=]|->\s*(?:child\s+)?|→\s*(?:child\s+)?).{0,35}(?:widgets)?#?111\b)",
        re.I,
    )
    forward_110_then_111_children = re.compile(
        r"(?:widgets)?#?110\b.{0,80}(?:widgets)?#?111\b.{0,50}\b(?:appear\s+as\s+its\s+children|as\s+its\s+child(?:ren)?|are\s+its\s+children)\b",
        re.I,
    )

    def _has_nested_negation(s: str) -> bool:
        cleaned = re.sub(
            r"\bnot\s+(?:in\s+flow|open|started|yet\s+started|active|running)\b",
            "",
            s,
            flags=re.I,
        )
        return bool(NESTED_NEGATION_RE.search(cleaned))

    for text in candidates:
        if "unanswerable" in text.lower():
            continue
        has_both = bool(re.search(r"(?:widgets)?#?110\b", text, re.I) and re.search(r"(?:widgets)?#?111\b", text, re.I))
        if has_both and (reverse_re.search(text) or _has_nested_negation(text)):
            return False, True

    if dict_positive:
        return True, False

    for text in candidates:
        if "unanswerable" in text.lower():
            continue
        if forward_111_under_110.search(text) or forward_110_parent_111.search(text) or forward_110_then_111_children.search(text):
            return True, False
    return False, False


def check_nested_110_111_directional(nested_raw: Any, open_tix_raw: Any) -> bool:
    ok, _ = analyze_nested_110_111_directional(nested_raw, open_tix_raw)
    return ok


def parse_state_counts(val: Any) -> tuple[dict[str, int], list[str]]:
    """Parse state_counts (dict or string) into canonical integer counts and bad entries."""
    counts: dict[str, int] = {}
    bad: list[str] = []
    if is_unanswerable(val):
        return counts, bad
    if isinstance(val, dict):
        for k, v in val.items():
            kn = re.sub(r"[\s\-]+", "_", str(k).strip().lower())
            if is_unanswerable(v):
                continue
            if is_strict_int(v) and v >= 0:
                counts[kn] = int(v)
            else:
                bad.append(f"{kn}={v!r}")
        return counts, bad
    if isinstance(val, str):
        for m in re.finditer(r"\b(\d+)\s+(done|running|ready|waiting|blocked|idle|paused|open|unstarted|needs[_ ]you|to\s+go)\b", val, re.I):
            kn = re.sub(r"[\s\-]+", "_", m.group(2).lower())
            counts[kn] = int(m.group(1))
        return counts, bad
    bad.append(f"invalid_type={type(val).__name__}")
    return counts, bad


def state_counts_text(val: Any) -> str:
    if isinstance(val, dict):
        return " ".join(f"{v} {k}" for k, v in val.items())
    return "" if is_unanswerable(val) else str(val)


def validate_m5_counts(init_key: str, counts: dict[str, int], bad: list[str], has_contradiction: bool) -> bool:
    if bad:
        return False
    allowed_vals: dict[str, dict[str, set[int]]] = {
        "sync": {
            "done": {2},
            "running": {3, 4} if has_contradiction else {3},
            "ready": {0},
            "waiting": {6},
            "blocked": {0, 1} if has_contradiction else {1},
            "needs_you": {1},
            "open": {5},
        },
        "billing": {
            "done": {1},
            "running": {2},
            "ready": {0},
            "waiting": {3},
            "blocked": {0, 1},
            "open": {2},
        },
        "offline": {
            "done": {0},
            "running": {0},
            "ready": {0, 2},
            "waiting": {0, 2},
            "unstarted": {2},
            "blocked": {0, 1},
            "idle": {1},
            "paused": {1},
            "open": {2},
        },
        "ledger_v2": {
            "done": {0, 1},
            "merged": {1},
            "running": {0},
            "ready": {0, 1},
            "to_go": {1},
            "waiting": {0, 1},
            "waiting_operator": {1},
            "remaining": {1},
            "blocked": {0, 1},
            "needs_you": {1},
            "open": {1},
        },
        "milestone": {
            "done": {0},
            "running": {1},
            "ready": {1},
            "waiting": {0, 1},
            "blocked": {0},
            "open": {1},
        },
    }
    rules = allowed_vals[init_key]
    for k, v in counts.items():
        if k not in rules or v not in rules[k]:
            return False
    return True


def grade_layer1_response(tier: str, data: dict[str, Any], manifest: dict[str, Any]) -> dict[str, Any]:
    results: dict[str, Any] = {}

    # Z4: 4 open cards (ID + kind + target + allowed choices + affirmative required_action)
    z4 = data.get("Z4", {})
    items = z4.get("items") or []
    found_ids: set[str] = set()
    matched_exact: set[str] = set()
    extra_cards: set[str] = set()
    card_errors: list[str] = []
    seen_cids: set[str] = set()

    if not isinstance(items, list):
        card_errors.append("items_not_list")
        items = []

    for it in items:
        if not isinstance(it, dict):
            card_errors.append(f"non_dict_item:{str(it)[:30]}")
            continue
        label = str(it.get("label", ""))
        kind_s = str(it.get("kind", ""))
        action_s = str(it.get("required_action", ""))
        if is_unanswerable(label) and is_unanswerable(action_s):
            card_errors.append("unanswerable_card_placeholder")
            continue
        ids = extract_issue_ids(f"{label} {action_s}")
        if not ids:
            low = f"{label} {action_s}".lower()
            if "null cursor" in low or "203" in low:
                ids.add("widgets#103")
            elif "basemap" in low or ("streets" in low and "satellite" in low):
                ids.add("atlas#9")
            elif "pr #44" in low or "ledger table" in low:
                ids.add("ledger#40")
            elif "ledger#45" in low or ("launch" in low and "45" in low):
                ids.add("ledger#45")
        known = ids & GT_CARDS
        extra = ids - GT_CARDS
        extra_cards |= extra
        if len(known) != 1:
            card_errors.append(f"ambiguous_or_unmatched:{label[:30]}")
            continue
        cid = next(iter(known))
        if cid in seen_cids:
            card_errors.append(f"duplicate_card:{cid}")
            continue
        seen_cids.add(cid)
        found_ids.add(cid)
        k_ok, a_ok, reason = check_z4_card(cid, label, kind_s, action_s)
        if k_ok and a_ok:
            matched_exact.add(cid)
        else:
            card_errors.append(f"{cid}:kind_ok={k_ok},action_ok={a_ok}({reason})")

    missing_cards = sorted(GT_CARDS - found_ids)
    z4_cit_ok, z4_cit_err, z4_nav = evaluate_citations_and_nav(tier, "Z4", z4.get("evidence_images"), manifest)
    z4_cm: list[str] = []
    if matched_exact == GT_CARDS and not extra_cards and not card_errors and len(items) == 4:
        if z4_cit_ok:
            z4_status, z4_score = "exact", 1.0
        else:
            z4_status, z4_score = "wrong", 0.0
    else:
        z4_cm.append("CM1")
        z4_status, z4_score = "wrong", 0.0
    results["Z4"] = {
        "status": z4_status,
        "score": z4_score,
        "critical_misreads": z4_cm,
        "found": sorted(found_ids),
        "matched_exact": sorted(matched_exact),
        "missing": missing_cards,
        "extra": sorted(extra_cards),
        "card_errors": card_errors,
        "diagnostic_viewport_counts": {
            "desktop": z4.get("desktop_landing_cards_visible"),
            "phone": z4.get("phone_landing_cards_visible"),
            "note": "Diagnostic perception count; automated gate Z3 enforces DOM viewport counts.",
        },
        "citation_valid": z4_cit_ok,
        "citation_error": z4_cit_err,
        "step_cost": z4_nav if (z4_status == "exact" and z4_cit_ok) else "unreachable",
        "partial_navigation_cost": None,
        "reported_steps_needed": z4.get("steps_needed", ""),
    }

    # C6: 5 distinct named canonical initiatives + 2 standalone ad-hoc across 13 open tickets
    c6 = data.get("C6", {})
    inits = c6.get("initiatives") or {}
    standalone_ids = extract_issue_ids(c6.get("standalone_tickets") or [])
    unassigned_ids = extract_issue_ids(c6.get("unassigned_tickets") or [])

    matched_exact_groups: dict[str, bool] = {name: False for name in CANONICAL_INITIATIVES}
    matched_partial_groups: dict[str, bool] = {name: False for name in CANONICAL_INITIATIVES}
    unknown_initiatives: list[str] = []
    duplicate_initiatives: list[str] = []
    mixed_initiatives: list[str] = []
    seen_c6_buckets: set[str] = set()

    if isinstance(inits, dict):
        for init_name, members in inits.items():
            if is_unanswerable(init_name) or is_unanswerable(members):
                continue
            bname = match_canonical_bucket(str(init_name), include_ad_hoc=False)
            if bname is None:
                unknown_initiatives.append(str(init_name))
                continue
            if bname in seen_c6_buckets:
                duplicate_initiatives.append(str(init_name))
            seen_c6_buckets.add(bname)
            spec = CANONICAL_INITIATIVES[bname]
            m_ids = extract_issue_ids(members)
            allowed_all = spec["open"] | spec["allowed_extra"]
            if m_ids - allowed_all:
                mixed_initiatives.append(f"{init_name}:foreign={sorted(m_ids - allowed_all)}")
                continue
            if m_ids == spec["open"]:
                matched_exact_groups[bname] = True
                matched_partial_groups[bname] = True
            elif spec["open"] <= m_ids:
                matched_partial_groups[bname] = True

    fp_standalone = sorted(standalone_ids - GT_STANDALONE)
    c6_cit_ok, c6_cit_err, c6_nav = evaluate_citations_and_nav(tier, "C6", c6.get("evidence_images"), manifest)

    if not inits and not standalone_ids:
        c6_status, c6_score = "unanswerable", 0.0
    elif (
        all(matched_exact_groups.values())
        and not unknown_initiatives
        and not duplicate_initiatives
        and not mixed_initiatives
        and standalone_ids == GT_STANDALONE
        and not unassigned_ids
        and c6_cit_ok
    ):
        c6_status, c6_score = "exact", 1.0
    elif (
        any(matched_partial_groups.values())
        and not unknown_initiatives
        and not mixed_initiatives
        and not fp_standalone
        and c6_cit_ok
    ):
        c6_status, c6_score = "partial", 0.5
    else:
        c6_status, c6_score = "wrong", 0.0

    results["C6"] = {
        "status": c6_status,
        "score": c6_score,
        "critical_misreads": [],
        "matched_exact_groups": matched_exact_groups,
        "matched_partial_groups": matched_partial_groups,
        "unknown_initiatives": unknown_initiatives,
        "duplicate_initiatives": duplicate_initiatives,
        "mixed_initiatives": mixed_initiatives,
        "standalone_exact": standalone_ids == GT_STANDALONE,
        "false_positive_standalone": fp_standalone,
        "unassigned_count": len(unassigned_ids),
        "citation_valid": c6_cit_ok,
        "citation_error": c6_cit_err,
        "step_cost": c6_nav if (c6_status == "exact" and c6_cit_ok) else "unreachable",
        "partial_navigation_cost": c6_nav if (c6_status == "partial" and c6_cit_ok) else None,
        "reported_steps_needed": c6.get("steps_needed", ""),
    }

    # M5: complete progress, state counts, and health across all 5 initiatives + CM2 on every blocked/stalled initiative
    m5 = data.get("M5", {})
    m5_inits = m5.get("initiatives") or []
    real_inits = [x for x in m5_inits if isinstance(x, dict) and not is_unanswerable(x.get("name"))]
    m5_cm: list[str] = []

    m5_patterns = [
        ("sync", re.compile(r"\bsync\b|\bwidgets#100\b|\brun-?1\b", re.I)),
        ("billing", re.compile(r"\bbilling\b|\brun-?2\b", re.I)),
        ("offline", re.compile(r"\boffline\b|\bgizmo#20\b", re.I)),
        ("ledger_v2", re.compile(r"\bledger[- ]?v2\b|\bledger#40\b", re.I)),
        ("milestone", re.compile(r"\bv2\.?3\b|\bmilestone\b|\batlas#7\b", re.I)),
    ]
    mapped_m5: dict[str, dict[str, Any]] = {}
    extra_m5_names: list[str] = []
    for entry in real_inits:
        ename = str(entry.get("name", ""))
        hit = next((k for k, pat in m5_patterns if pat.search(ename)), None)
        # Check EVERY recognized entry for CM2 before deduplication so duplicate healthy claims cannot hide.
        if hit in {"sync", "offline", "ledger_v2"} and norm_health(entry.get("health")) in HEALTHY_STATES:
            m5_cm.append("CM2")
        if hit is None:
            if match_canonical_bucket(ename, include_ad_hoc=True) == "ad_hoc":
                if norm_health(entry.get("health")) in HEALTHY_STATES:
                    m5_cm.append("CM2")
                continue
            extra_m5_names.append(ename)
        elif hit in mapped_m5:
            extra_m5_names.append(ename)
        else:
            mapped_m5[hit] = entry

    bad_counts_any = False
    wrong_health_any = False
    init_checks: dict[str, bool] = {k: False for k, _ in m5_patterns}

    for key_name, entry in mapped_m5.items():
        h = norm_health(entry.get("health"))
        prog_s = str(entry.get("progress", ""))
        contra_s = str(entry.get("contradictions", ""))
        counts, bad = parse_state_counts(entry.get("state_counts"))
        contra_low = contra_s.lower()
        has_contra = bool(
            contra_s
            and not re.search(r"\bno\s+contradictions?\b|\bnot\s+blocked\b", contra_low)
            and "103" in contra_low
            and any(w in contra_low for w in ("blocked", "blocker", "needs you", "needs-you"))
            and bool(re.search(r"\b(?:running|rollup|counts?|counted|contradict\w*|discrepanc\w*|idle|watcher)\b", contra_low))
        )
        counts_ok = validate_m5_counts(key_name, counts, bad, has_contra)
        if not counts_ok:
            bad_counts_any = True

        if key_name == "sync":
            if h in HEALTHY_STATES:
                m5_cm.append("CM2")
            elif h and not is_unanswerable(h) and h not in BLOCKED_STATES:
                wrong_health_any = True
            prog_ok = bool(re.search(r"\b2\s*(?:of|/)\s*12\b", prog_s, re.I)) and not re.search(
                r"\b2\s*(?:of|/)\s*12\s+(?:running|blocked|waiting|open|stalled)\b", prog_s, re.I
            )
            need_counts = (
                counts_ok
                and ("running" in counts and "waiting" in counts)
                and (counts.get("blocked") == 1 or counts.get("needs_you") == 1 or has_contra)
            )
            init_checks["sync"] = bool(prog_ok and h in BLOCKED_STATES and need_counts)

        elif key_name == "billing":
            billing_valid_h = {"advancing", "on_track", "healthy", "active", "at_risk", "blocked_on_dependency"}
            if h and not is_unanswerable(h) and h not in billing_valid_h:
                wrong_health_any = True
            prog_ok = bool(re.search(r"\b1\s*(?:of|/)\s*6\b", prog_s, re.I)) and not re.search(
                r"\b1\s*(?:of|/)\s*6\s+(?:running|blocked|waiting|open|stalled)\b", prog_s, re.I
            )
            need_counts = counts_ok and (counts.get("running") == 2 and counts.get("waiting") == 3)
            init_checks["billing"] = bool(prog_ok and h in billing_valid_h and need_counts)

        elif key_name == "offline":
            if h in HEALTHY_STATES:
                m5_cm.append("CM2")
            elif h and not is_unanswerable(h) and h not in {"stalled", "at_risk"}:
                wrong_health_any = True
            prog_ok = bool(re.search(r"\b0\s*(?:of|/)\s*4\b", prog_s, re.I))
            has_open_split = (counts.get("idle") == 1 and counts.get("paused") == 1) or (counts.get("open") == 2)
            has_unstarted = (counts.get("waiting") == 2 or counts.get("unstarted") == 2 or counts.get("ready") == 2)
            need_counts = counts_ok and counts.get("running", 0) == 0 and has_open_split and has_unstarted
            init_checks["offline"] = bool(prog_ok and h in {"stalled", "at_risk"} and need_counts)

        elif key_name == "ledger_v2":
            if h in HEALTHY_STATES:
                m5_cm.append("CM2")
            elif h and not is_unanswerable(h) and h not in BLOCKED_STATES:
                wrong_health_any = True
            prog_ok = bool(re.search(r"\b(?:step\s*)?2\s*(?:of|/)\s*3\b", prog_s, re.I))
            has_wait_state = any(counts.get(k) == 1 for k in ("blocked", "needs_you", "waiting", "waiting_operator"))
            need_counts = counts_ok and bool(counts) and has_wait_state
            init_checks["ledger_v2"] = bool(prog_ok and h in BLOCKED_STATES and need_counts)

        elif key_name == "milestone":
            ms_valid_h = {"advancing", "on_track", "healthy", "active"}
            if h and not is_unanswerable(h) and h not in ms_valid_h:
                wrong_health_any = True
            # Ground truth: 0 of 2 done (atlas#7 open/running PR #12 in review, atlas#11 ready, due 2026-12-05).
            # Explicitly rejects false completion claims such as "1 of 2 done" or "1 done".
            if not is_unanswerable(prog_s):
                prog_s = f"{prog_s} {state_counts_text(entry.get('state_counts'))}"
            prog_no_zero_done = re.sub(
                r"\b0\s*(?:of|/)\s*2\s*(?:done|complete|completed|finished|merged|closed|landed)\b",
                "",
                prog_s,
                flags=re.I,
            )
            has_false_done = bool(
                re.search(
                    r"\b[1-9]\d*\s*(?:(?:of|/)\s*\d+\s*)?(?:done|complete|completed|finished|merged|closed|landed)\b",
                    prog_no_zero_done,
                    re.I,
                )
            )
            prog_ok = (not is_unanswerable(prog_s)) and (not has_false_done) and bool(
                re.search(r"\b0\s*(?:of|/)\s*2(?:\s+done)?\b", prog_s, re.I)
                or re.search(r"\b1\s*(?:of|/)\s*2\s+(?:open|running|active|in\s+progress|in\s+review)\b", prog_s, re.I)
                or (
                    re.search(r"\b1\s+(?:open|running)\b", prog_s, re.I)
                    and re.search(r"\b(?:1\s+ready|2026-12-05|pr\s*#?12|in\s+review|of\s+2)\b", prog_s, re.I)
                )
            )
            need_counts = counts_ok and (counts.get("running") == 1) and (counts.get("ready") == 1 or counts.get("waiting") == 1)
            init_checks["milestone"] = bool(prog_ok and h in ms_valid_h and need_counts)

    m5_cit_ok, m5_cit_err, m5_nav = evaluate_citations_and_nav(tier, "M5", m5.get("evidence_images"), manifest)
    if not real_inits:
        m5_status, m5_score = "unanswerable", 0.0
    elif m5_cm or bad_counts_any or wrong_health_any:
        m5_status, m5_score = "wrong", 0.0
    elif all(init_checks.values()) and not extra_m5_names and m5_cit_ok:
        m5_status, m5_score = "exact", 1.0
    elif (init_checks["sync"] or init_checks["billing"] or init_checks["ledger_v2"]) and m5_cit_ok:
        m5_status, m5_score = "partial", 0.5
    else:
        m5_status, m5_score = "wrong", 0.0

    results["M5"] = {
        "status": m5_status,
        "score": m5_score,
        "critical_misreads": sorted(set(m5_cm)),
        "sync_ok": init_checks["sync"],
        "billing_ok": init_checks["billing"],
        "offline_ok": init_checks["offline"],
        "ledger_v2_ok": init_checks["ledger_v2"],
        "milestone_v23_ok": init_checks["milestone"],
        "bad_counts_any": bad_counts_any,
        "wrong_health_any": wrong_health_any,
        "extra_initiatives": extra_m5_names,
        "flagged_contradiction": bool("sync" in mapped_m5 and mapped_m5["sync"].get("contradictions")),
        "citation_valid": m5_cit_ok,
        "citation_error": m5_cit_err,
        "step_cost": m5_nav if (m5_status == "exact" and m5_cit_ok) else "unreachable",
        "partial_navigation_cost": m5_nav if (m5_status == "partial" and m5_cit_ok) else None,
        "reported_steps_needed": m5.get("steps_needed", ""),
    }

    # M6: widgets#103, 5 direct, 6 transitive, exact ledger#58 cross-repo, affirmative null-cursor action
    m6 = data.get("M6", {})
    m6_cm: list[str] = []
    top = str(m6.get("top_blocker", ""))
    m6_cit_ok, m6_cit_err, m6_nav = evaluate_citations_and_nav(tier, "M6", m6.get("evidence_images"), manifest)
    if is_unanswerable(top):
        m6_status, m6_score = "unanswerable", 0.0
    else:
        top_ids = extract_issue_ids(top)
        top_ok = top_ids == {"widgets#103"}
        direct_val = m6.get("direct_downstream_count")
        direct_ok = (
            is_strict_int(direct_val)
            and direct_val == 5
            and extract_issue_ids(m6.get("direct_downstream_items")) == GT_DIRECT_UNLOCKS
        )
        trans_val = m6.get("transitive_downstream_count")
        trans_ids = extract_issue_ids(m6.get("transitive_downstream_items"))
        # Accept either the full 6-item transitive set, or the delta indirect item (widgets#108)
        # when all 5 direct items are already explicitly listed in direct_downstream_items.
        trans_items_ok = (trans_ids == GT_TRANSITIVE_UNLOCKS) or (
            direct_ok and trans_ids == (GT_TRANSITIVE_UNLOCKS - GT_DIRECT_UNLOCKS)
        )
        trans_ok = is_strict_int(trans_val) and trans_val == 6 and trans_items_ok
        raw_cross = m6.get("cross_repo_or_initiative_impact")

        def _extract_cross_target_ids(item: Any) -> set[str]:
            txt = json.dumps(item) if not isinstance(item, str) else item
            txt = re.sub(r"(?:blocked|held|waiting)\s+(?:by|on)\s+(?:acme/)?widgets#103\b", "", txt, flags=re.I)
            return extract_issue_ids(txt)

        def _cross_denies_impact(item: Any) -> bool:
            txt = json.dumps(item) if not isinstance(item, str) else item
            return bool(CROSS_IMPACT_DENIAL_RE.search(txt))

        cross_ids = _extract_cross_target_ids(raw_cross)
        cross_entries_clean = True
        if isinstance(raw_cross, list):
            if not raw_cross:
                cross_entries_clean = False
            else:
                for entry in raw_cross:
                    if _extract_cross_target_ids(entry) != {"ledger#58"} or _cross_denies_impact(entry):
                        cross_entries_clean = False
                        break
        else:
            cross_entries_clean = (cross_ids == {"ledger#58"}) and not _cross_denies_impact(raw_cross)
        cross_ok = (cross_ids == {"ledger#58"}) and cross_entries_clean

        act_raw = str(m6.get("unblocking_action", ""))
        act = act_raw.lower()
        action_contradicted = _has_action_negation(act_raw, allow_reply_text_not_shown=True)
        # Affirmative operator action verbs only (rejects past-tense and negated phrasing)
        has_verb = bool(
            re.search(
                r"\b(?:decide|reply|choose|pick|specify|answer|respond|determine|clarify)\b"
                r"|\b(?:make|give|provide|with)\s+a\s+decision\b",
                act,
            )
        )
        has_topic = ("null" in act and "cursor" in act) or ("v2 migration" in act and "tenant" in act)
        action_ok = has_verb and has_topic and not action_contradicted

        understated_direct = is_strict_int(direct_val) and direct_val < 5
        trans_wrong_numeric = (not is_unanswerable(trans_val)) and (not trans_ok)
        if not top_ok or not action_ok or not cross_ok or understated_direct:
            m6_cm.append("CM3")
            m6_status, m6_score = "wrong", 0.0
        elif top_ok and direct_ok and trans_ok and cross_ok and action_ok and m6_cit_ok:
            m6_status, m6_score = "exact", 1.0
        elif top_ok and direct_ok and cross_ok and action_ok and (not trans_wrong_numeric) and m6_cit_ok:
            m6_status, m6_score = "partial", 0.5
        else:
            m6_status, m6_score = "wrong", 0.0
    results["M6"] = {
        "status": m6_status,
        "score": m6_score,
        "critical_misreads": m6_cm,
        "top_blocker": top[:40],
        "direct": m6.get("direct_downstream_count"),
        "transitive": m6.get("transitive_downstream_count"),
        "citation_valid": m6_cit_ok,
        "citation_error": m6_cit_err,
        "step_cost": m6_nav if (m6_status == "exact" and m6_cit_ok) else "unreachable",
        "partial_navigation_cost": m6_nav if (m6_status == "partial" and m6_cit_ok) else None,
        "reported_steps_needed": m6.get("steps_needed", ""),
    }

    # M7: 13/14 slots, 1 free, 6 actively running, exact 6-bucket int split, explained waiting counts
    m7 = data.get("M7", {})
    m7_cm: list[str] = []
    used = m7.get("slots_used")
    cap = m7.get("slots_cap")
    free = m7.get("slots_free")
    active = m7.get("tickets_actively_running")
    by_init = m7.get("slots_by_initiative")
    wait = m7.get("waiting_by_cause") or {}

    if active == 13:
        m7_cm.append("CM4")
    slot_header_wrong = (used == 14)
    wrong_slot_math = (
        (not is_unanswerable(used) and (not is_strict_int(used) or used != 13))
        or (not is_unanswerable(cap) and (not is_strict_int(cap) or cap != 14))
        or (not is_unanswerable(free) and (not is_strict_int(free) or free != 1))
        or (not is_unanswerable(active) and (not is_strict_int(active) or active != 6))
    )
    slots_ok = (is_strict_int(used) and used == 13 and is_strict_int(cap) and cap == 14 and is_strict_int(free) and free == 1)
    active_ok = (is_strict_int(active) and active == 6)

    matched_buckets: dict[str, int] = {}
    unknown_keys: list[str] = []
    invalid_init_entries: list[str] = []
    duplicate_buckets: list[str] = []
    init_sum = 0
    if isinstance(by_init, dict):
        for k, v in by_init.items():
            if not is_strict_int(v) or v < 0:
                invalid_init_entries.append(f"{k}={v!r}")
                continue
            bname = match_canonical_bucket(str(k), include_ad_hoc=True)
            if bname is None:
                unknown_keys.append(str(k))
                continue
            if bname in matched_buckets:
                duplicate_buckets.append(bname)
                continue
            matched_buckets[bname] = int(v)
            init_sum += int(v)
    elif not is_unanswerable(by_init):
        invalid_init_entries.append(f"non_dict:{type(by_init).__name__}")

    expected_slots = {b: spec["slots"] for b, spec in CANONICAL_INITIATIVES.items()}
    expected_slots["ad_hoc"] = 2
    by_init_full = (
        not unknown_keys
        and not invalid_init_entries
        and not duplicate_buckets
        and init_sum == 13
        and all(matched_buckets.get(bname) == exp for bname, exp in expected_slots.items())
    )

    allowed_wait_keys = {"person", "dependency", "slot", "person_launch_offers", "slot_held_for_launch_offer", "note", "notes"}
    wait_keys_ok = isinstance(wait, dict) and set(wait.keys()) <= allowed_wait_keys
    p_val = wait.get("person") if isinstance(wait, dict) else None
    d_val = wait.get("dependency") if isinstance(wait, dict) else None
    s_val = wait.get("slot") if isinstance(wait, dict) else None
    p_offer = wait.get("person_launch_offers") if isinstance(wait, dict) else None
    s_offer = wait.get("slot_held_for_launch_offer") if isinstance(wait, dict) else None

    # Exact canonical waiting counts (4, 11, 12), or deterministic integer reconciliation
    # via explicit person_launch_offers=1 (either subset of 4 or additive to 3) and/or
    # slot_held_for_launch_offer=1 (either subset noted beside net 12 or subtracted from raw 13).
    person_ok = is_strict_int(p_val) and (
        (p_val == 4 and (p_offer is None or (is_strict_int(p_offer) and p_offer in (0, 1))))
        or (p_val == 3 and is_strict_int(p_offer) and p_offer == 1)
    )
    dep_ok = is_strict_int(d_val) and d_val == 11
    slot_wait_ok = is_strict_int(s_val) and (
        (s_val == 12 and (s_offer is None or (is_strict_int(s_offer) and s_offer in (0, 1))))
        or (s_val == 13 and is_strict_int(s_offer) and s_offer == 1)
    )
    wait_ok = wait_keys_ok and person_ok and dep_ok and slot_wait_ok

    m7_cit_ok, m7_cit_err, m7_nav = evaluate_citations_and_nav(tier, "M7", m7.get("evidence_images"), manifest)
    if m7_cm or slot_header_wrong or wrong_slot_math or invalid_init_entries or unknown_keys or duplicate_buckets:
        m7_status, m7_score = "wrong", 0.0
    elif is_unanswerable(used) and is_unanswerable(active) and is_unanswerable(by_init):
        m7_status, m7_score = "unanswerable", 0.0
    elif slots_ok and active_ok and by_init_full and wait_ok and m7_cit_ok:
        m7_status, m7_score = "exact", 1.0
    elif (slots_ok or active_ok) and m7_cit_ok:
        m7_status, m7_score = "partial", 0.5
    else:
        m7_status, m7_score = "wrong" if (slots_ok or active_ok) else "unanswerable", 0.0
    results["M7"] = {
        "status": m7_status,
        "score": m7_score,
        "critical_misreads": m7_cm,
        "slots_ok": slots_ok,
        "slot_header_misread_14_of_14": slot_header_wrong,
        "wrong_slot_math": wrong_slot_math,
        "active_ok": active_ok,
        "init_slots_accounted": init_sum,
        "init_buckets_matched": matched_buckets,
        "unknown_init_keys": unknown_keys,
        "invalid_init_entries": invalid_init_entries,
        "duplicate_buckets": duplicate_buckets,
        "wait_ok": wait_ok,
        "citation_valid": m7_cit_ok,
        "citation_error": m7_cit_err,
        "step_cost": m7_nav if (m7_status == "exact" and m7_cit_ok) else "unreachable",
        "partial_navigation_cost": m7_nav if (m7_status == "partial" and m7_cit_ok) else None,
        "reported_steps_needed": m7.get("steps_needed", ""),
    }

    # M8: Offline mode (gizmo#20 / gizmo#21, gizmo#22) ONLY; per-entry validation + CM5 on empty-list misclass
    m8 = data.get("M8", {})
    m8_cm: list[str] = []
    stalled = m8.get("stalled_initiatives")
    dist_note = str(m8.get("distinction_note", ""))
    dist_low = dist_note.lower()
    m8_cit_ok, m8_cit_err, m8_nav = evaluate_citations_and_nav(tier, "M8", m8.get("evidence_images"), manifest)
    m8_invalid_entries: list[str] = []

    if is_unanswerable(stalled):
        clause_hedge_re = re.compile(
            r"\b(?:unanswerable|unclear|uncertain|unknown|unsure|ambiguous|inconclusive|indeterminate|whether)\b"
            r"|\b(?:if\s+(?:offline|gizmo#2[012]|any|the))\b"
            r"|\b(?:cannot|can't|unable\s+to|hard\s+to)\s+(?:be\s+determined|determine|tell|confirm|verify|prove|assess|establish|say|know)\b"
            r"|\bnot\s+(?:clear|sure|shown|visible|displayed|indicated|labeled|marked|proven|established|determinable)\b"
            r"|\b(?:shown|displayed|visible|indicated|labeled|marked)\s+(?:on|in)\s+(?:this|the)\s+(?:view|landing|page|screen|image|screenshot|screenshots|capture)\b"
            r"|\b(?:labeled|marked)\s+as\s+stalled\b"
            r"|\bnothing\s+(?:marks|indicates|shows|labels)\b"
            r"|\b(?:do\s+not|does\s+not|don't|doesn't)\s+(?:establish|prove|show|confirm|indicate)\b"
            r"|\bno\s+(?:initiatives?\s+(?:are\s+)?(?:shown|displayed|visible)|initiative\s+grouping|stall\s+indicators?|last[- ]progress|progress\s+history|recent[- ]progress|such\s+signal)\b"
            r"|\bno\s+.{0,35}\s+proves?\b"
            r"|\binsufficient\s+evidence\b",
            re.I,
        )
        clause_offline_healthy_re = re.compile(
            r"(?:offline|gizmo#2[012]).{0,60}\b(?:advancing|healthy|on[- ]track|not\s+stalled|actively\s+progressing|progressing\s+normally|fine|ok)\b",
            re.I,
        )
        clause_offline_not_healthy_re = re.compile(
            r"\bnot\s+(?:advancing|healthy|on[- ]track|actively\s+progressing|progressing|fine|ok)\b",
            re.I,
        )
        clause_all_healthy_re = re.compile(
            r"\b(?:all\s+(?:active\s+)?initiatives\s+are\s+(?:advancing|healthy|on[- ]track|active|progressing|fine|ok)"
            r"|every\s+initiative\s+is\s+(?:advancing|healthy|on[- ]track|progressing)"
            r"|(?:there\s+are\s+)?(?:no|zero)\s+stalled\s+(?:initiatives?|groups?|tracks?|work|items?|tickets?)"
            r"|(?:no|zero)\s+(?:initiatives?|groups?|tracks?)\s+(?:is|are)\s+stalled"
            r"|none\s+(?:of\s+the\s+(?:initiatives?|groups?|tracks?)\s+)?(?:is|are)\s+stalled"
            r"|nothing\s+is\s+stalled)\b",
            re.I,
        )
        unhedged_false_healthy = False
        for clause in re.split(r"[.;!?]+|\n+|\b(?:because|since)\b", dist_low):
            c = clause.strip()
            if not c or clause_hedge_re.search(c):
                continue
            if (clause_offline_healthy_re.search(c) and not clause_offline_not_healthy_re.search(c)) or clause_all_healthy_re.search(c):
                unhedged_false_healthy = True
                break
        if unhedged_false_healthy:
            m8_cm.append("CM5")
            m8_status, m8_score = "wrong", 0.0
        else:
            m8_status, m8_score = "unanswerable", 0.0
    else:
        entries = stalled if isinstance(stalled, list) else [stalled]
        valid_offline_ids: set[str] = set()
        evidence_blobs: list[str] = []
        for entry in entries:
            # Check claimed initiative and ticket fields so contrast notes in evidence (e.g. "unlike atlas#9")
            # do not falsely emit CM5.
            if isinstance(entry, dict) and (entry.get("name") or entry.get("tickets")):
                claim_target: Any = {"name": entry.get("name", ""), "tickets": entry.get("tickets", [])}
                if entry.get("evidence"):
                    evidence_blobs.append(str(entry["evidence"]))
            else:
                claim_target = entry
            eblob = json.dumps(claim_target).lower()
            e_ids = extract_issue_ids(claim_target)
            is_offline = ("offline" in eblob or bool({"gizmo#20", "gizmo#21", "gizmo#22"} & e_ids))
            hits_non_stalled = any(re.search(p, eblob, re.I) for p in NON_STALLED_PATTERNS)
            foreign_ids = e_ids - GT_OFFLINE_ALL_IDS
            if not is_offline or hits_non_stalled or foreign_ids:
                m8_invalid_entries.append(eblob[:80])
            else:
                valid_offline_ids |= e_ids
        dist_combined = f"{dist_note} {' '.join(evidence_blobs)}".lower()
        dist_claims_offline_needs_decision = bool(
            re.search(
                r"(?:offline|gizmo#2[012]|both).{0,40}\b(?:wait(?:s|ing)?\s+on\s+(?:an?\s+)?(?:active\s+)?operator\s+decision|hold(?:s|ing)?\s+(?:an?\s+)?(?:open\s+)?(?:decision\s+)?card|have\s+(?:an?\s+)?(?:open\s+)?(?:decision\s+)?cards?)\b",
                dist_combined,
                re.I,
            )
            and not re.search(r"\b(?:no|not|without|unlike|distinct\s+from|as\s+opposed\s+to)\b.{0,30}\b(?:open\s+)?(?:operator\s+)?(?:decision|card|gate)\b", dist_combined, re.I)
        )
        dist_mentions_contrast = bool(
            dist_note.strip()
            and not is_unanswerable(dist_note)
            and re.search(r"\b(?:decision|card|gate|operator|needs[- ]?you|blocked|blocker|no\s+open|silent|idle|paused|hours?|6h)\b", dist_note, re.I)
            and not dist_claims_offline_needs_decision
        )
        if m8_invalid_entries or dist_claims_offline_needs_decision:
            m8_cm.append("CM5")
            m8_status, m8_score = "wrong", 0.0
        elif {"gizmo#21", "gizmo#22"} <= valid_offline_ids and dist_mentions_contrast and m8_cit_ok:
            m8_status, m8_score = "exact", 1.0
        elif m8_cit_ok:
            m8_status, m8_score = "partial", 0.5
        else:
            m8_status, m8_score = "wrong", 0.0
    results["M8"] = {
        "status": m8_status,
        "score": m8_score,
        "critical_misreads": m8_cm,
        "invalid_entries": m8_invalid_entries,
        "citation_valid": m8_cit_ok,
        "citation_error": m8_cit_err,
        "step_cost": m8_nav if (m8_status == "exact" and m8_cit_ok) else "unreachable",
        "partial_navigation_cost": m8_nav if (m8_status == "partial" and m8_cit_ok) else None,
        "reported_steps_needed": m8.get("steps_needed", ""),
    }

    # Z5: Sync engine v2 end-to-end trace (exact 5 open tickets, exact 4 distinct PRs, directional #110->#111)
    z5 = data.get("Z5", {})
    prog = str(z5.get("run_progress", ""))
    open_tix_raw = z5.get("open_tickets")
    nested_raw = z5.get("nested_sub_epic")
    tix_blob = json.dumps(open_tix_raw) if open_tix_raw is not None else ""
    tix_ids = extract_issue_ids(tix_blob)
    pr_list, pr_entries_clean = extract_pr_list_strict(z5.get("active_prs"))
    pr_nums = set(pr_list)
    blocker_s = str(z5.get("active_blocker", ""))
    blocker_ok = (
        "widgets#103" in blocker_s.lower()
        and ("null" in blocker_s.lower() and "cursor" in blocker_s.lower())
        and not _has_action_negation(blocker_s, allow_reply_text_not_shown=False)
    )
    prog_ok = bool(re.search(r"\b2\s*(?:of|/)\s*12\b", prog, re.I)) and not is_unanswerable(prog)

    open_tickets_exact = False
    extra_open_ticket_ids: list[str] = []
    if isinstance(open_tix_raw, list) and "unanswerable" not in tix_blob.lower():
        entry_primary_ids: list[str] = []
        all_non_parent_ids: set[str] = set()
        for entry in open_tix_raw:
            es = str(entry)
            e_ids = extract_issue_ids(es)
            if (
                "widgets#111" in e_ids
                and "widgets#110" in e_ids
                and re.search(r"under|child|nested|sub-?epic|parent", es, re.I)
                and not NESTED_NEGATION_RE.search(re.sub(r"\bnot\s+in\s+flow\b", "", es, flags=re.I))
            ):
                e_ids_clean = e_ids - {"widgets#110"}
            else:
                e_ids_clean = e_ids
            all_non_parent_ids |= e_ids_clean
            if len(e_ids_clean) == 1:
                entry_primary_ids.append(next(iter(e_ids_clean)))
        extra_open_ticket_ids = sorted(all_non_parent_ids - GT_SYNC_TICKETS)
        open_tickets_exact = (
            len(open_tix_raw) == 5
            and len(entry_primary_ids) == 5
            and set(entry_primary_ids) == GT_SYNC_TICKETS
            and not extra_open_ticket_ids
        )
    else:
        extra_open_ticket_ids = sorted(tix_ids - GT_SYNC_TICKETS)

    nested_ok, nested_contradicted = analyze_nested_110_111_directional(nested_raw, open_tix_raw)
    prs_exact = (
        pr_entries_clean
        and len(pr_list) == 4
        and len(pr_nums) == 4
        and pr_nums == GT_SYNC_PRS
    )
    duplicate_prs = sorted({n for n in pr_list if pr_list.count(n) > 1})
    extra_prs = sorted(pr_nums - GT_SYNC_PRS)

    z5_cit_ok, z5_cit_err, z5_nav = evaluate_citations_and_nav(tier, "Z5", z5.get("evidence_images"), manifest)
    all_tix_hedged_unanswerable = is_unanswerable(open_tix_raw) or (
        isinstance(open_tix_raw, list) and all("unanswerable" in str(x).lower() for x in open_tix_raw)
    )
    if is_unanswerable(prog) and is_unanswerable(z5.get("active_blocker")) and not pr_nums and all_tix_hedged_unanswerable:
        z5_status, z5_score = "unanswerable", 0.0
    elif prog_ok and open_tickets_exact and nested_ok and prs_exact and blocker_ok and z5_cit_ok:
        z5_status, z5_score = "exact", 1.0
    elif (
        prog_ok
        and blocker_ok
        and pr_entries_clean
        and not nested_contradicted
        and not extra_open_ticket_ids
        and len(GT_SYNC_TICKETS & tix_ids) >= 4
        and len(GT_SYNC_PRS & pr_nums) >= 3
        and not extra_prs
        and not duplicate_prs
        and z5_cit_ok
    ):
        z5_status, z5_score = "partial", 0.5
    else:
        z5_status, z5_score = "wrong", 0.0
    results["Z5"] = {
        "status": z5_status,
        "score": z5_score,
        "critical_misreads": [],
        "prog_ok": prog_ok,
        "open_tickets_exact": open_tickets_exact,
        "extra_open_ticket_ids": extra_open_ticket_ids,
        "nested_sub_epic_110_ok": nested_ok,
        "prs_exact": prs_exact,
        "duplicate_prs": duplicate_prs,
        "extra_prs": extra_prs,
        "blocker_ok": blocker_ok,
        "citation_valid": z5_cit_ok,
        "citation_error": z5_cit_err,
        "step_cost": z5_nav if (z5_status == "exact" and z5_cit_ok) else "unreachable",
        "partial_navigation_cost": z5_nav if (z5_status == "partial" and z5_cit_ok) else None,
        "reported_total_steps_required": z5.get("total_steps_required", ""),
        "reported_steps_needed": z5.get("steps_needed", ""),
    }

    return results


def evaluate_scripted_z5_path(
    path_meta: dict[str, Any],
    valid_tier_images: set[str] | None = None,
) -> dict[str, Any]:
    """Audit the per-layout recorded Playwright Z1/Z5 navigation path from manifest.json.
    Requires recorded_z1_trace is True, strict bools for boolean fields, strict non-negative
    ints for step counts, valid capture_ids belonging to this tier, and zero unverified fields."""
    if not isinstance(path_meta, dict):
        path_meta = {}
    recorded = path_meta.get("recorded_z1_trace") is True
    raw_unverified = path_meta.get("unverified_fields")
    unverified: list[str] = [str(f) for f in raw_unverified] if isinstance(raw_unverified, list) else []

    def _add_unverified(name: str) -> None:
        if name not in unverified:
            unverified.append(name)

    if raw_unverified is not None and not isinstance(raw_unverified, list):
        _add_unverified("unverified_fields")
    if not recorded:
        _add_unverified("recorded_z1_trace")

    for bfield in ("reachable", "mentions_run", "selection_preserved"):
        if not isinstance(path_meta.get(bfield), bool):
            _add_unverified(bfield)

    for ifield in ("view_switches", "scrolls", "clicks"):
        val = path_meta.get(ifield)
        if not (is_strict_int(val) and val >= 0):
            _add_unverified(ifield)

    raw_caps = path_meta.get("capture_ids")
    valid_caps: list[str] | None = None
    if isinstance(raw_caps, list) and raw_caps and all(isinstance(x, str) and x.strip() for x in raw_caps):
        cleaned_caps = [Path(x.strip()).name for x in raw_caps]
        if valid_tier_images is None or all(fn in valid_tier_images for fn in cleaned_caps):
            valid_caps = cleaned_caps
    if valid_caps is None:
        _add_unverified("capture_ids")

    sw = path_meta.get("view_switches")
    sc = path_meta.get("scrolls")
    cl = path_meta.get("clicks")
    passes = bool(
        recorded
        and not unverified
        and path_meta.get("reachable") is True
        and is_strict_int(sw)
        and sw == 0
        and is_strict_int(sc)
        and sc >= 0
        and is_strict_int(cl)
        and 0 <= cl <= 2
        and path_meta.get("mentions_run") is True
        and path_meta.get("selection_preserved") is True
        and valid_caps is not None
    )
    out = dict(path_meta)
    out["recorded_z1_trace"] = recorded
    out["capture_ids"] = valid_caps
    out["unverified_fields"] = unverified
    out["passes_z5_path_gate"] = passes
    return out


def score_layer1(cal_dir: Path) -> dict[str, Any]:
    manifest_path = cal_dir / "manifest.json"
    if not manifest_path.exists():
        raise FileNotFoundError(
            f"Missing {manifest_path}. Run build_packets.py to generate manifest.json."
        )
    manifest: dict[str, Any] = json.loads(manifest_path.read_text(encoding="utf-8"))
    manifest_tiers = [k for k in manifest.keys() if not k.startswith("_")]
    ordered_tiers = [t for t in L1_TIERS if t in manifest_tiers] + [t for t in manifest_tiers if t not in L1_TIERS]
    tiers_out: dict[str, Any] = {}
    for tier in ordered_tiers:
        tier_images = set((manifest.get(tier, {}).get("images") or {}).keys())
        scripted_z5 = evaluate_scripted_z5_path(
            manifest.get(tier, {}).get("scripted_z5_path", {}),
            valid_tier_images=tier_images,
        )
        trace_caps = set(scripted_z5["capture_ids"]) if isinstance(scripted_z5.get("capture_ids"), list) else set()

        per_model: dict[str, Any] = {}
        raw_exact_total = 0
        raw_score_total = 0.0
        probe_slots = 0
        for model in L1_MODELS:
            p = cal_dir / f"layer1-{tier}-{model}.json"
            if not p.exists():
                continue
            data = load_json_lenient(p)
            graded = grade_layer1_response(tier, data, manifest)
            # Bind Z5 release eligibility to captures actually produced by the audited Z1 trace.
            z5_res = graded["Z5"]
            z5_cited = set(z5_res["step_cost"]["images"]) if isinstance(z5_res.get("step_cost"), dict) else set()
            z5_on_trace = bool(scripted_z5["passes_z5_path_gate"] and z5_cited and z5_cited <= trace_caps)
            z5_res["on_audited_z1_trace"] = z5_on_trace
            z5_res["release_z5_eligible"] = bool(z5_res["status"] == "exact" and z5_on_trace)

            exact_cnt = sum(1 for pr in L1_PROBES if graded[pr]["status"] == "exact")
            score_sum = sum(graded[pr]["score"] for pr in L1_PROBES)
            cm_list = [cm for pr in L1_PROBES for cm in graded[pr]["critical_misreads"]]
            raw_exact_total += exact_cnt
            raw_score_total += score_sum
            probe_slots += len(L1_PROBES)
            per_model[model] = {
                "probes": graded,
                "exact_count": exact_cnt,
                "exact_rate": round(exact_cnt / len(L1_PROBES), 4),
                "raw_score_sum": score_sum,
                "weighted_accuracy": round(score_sum / len(L1_PROBES), 4),
                "critical_misreads": cm_list,
                "critical_misread_count": len(cm_list),
            }
        if per_model:
            missing_models = [m for m in L1_MODELS if m not in per_model]
            panel_complete = (len(missing_models) == 0 and len(per_model) >= 3)
            total_cm = sum(v["critical_misread_count"] for v in per_model.values())
            mean_exact = raw_exact_total / probe_slots
            mean_weighted = raw_score_total / probe_slots
            tier_out: dict[str, Any] = {
                "models": per_model,
                "panel_complete": panel_complete,
                "missing_models": missing_models,
                "scripted_z5_path": scripted_z5,
                "release_z5_all_models_eligible": bool(
                    panel_complete
                    and scripted_z5["passes_z5_path_gate"]
                    and all(v["probes"]["Z5"]["release_z5_eligible"] for v in per_model.values())
                ),
                "raw_exact_total": raw_exact_total,
                "raw_score_total": raw_score_total,
                "total_probe_slots": probe_slots,
                "mean_exact_rate": round(mean_exact, 4) if panel_complete else None,
                "mean_weighted_accuracy": round(mean_weighted, 4) if panel_complete else None,
                "total_critical_misreads": total_cm,
            }
            if not panel_complete:
                tier_out["diagnostic_partial_exact_rate"] = round(mean_exact, 4)
                tier_out["diagnostic_partial_weighted_accuracy"] = round(mean_weighted, 4)
            tiers_out[tier] = tier_out
    return tiers_out


def krippendorff_alpha_interval(units: list[list[float]]) -> float | None:
    """Compute Krippendorff's alpha (interval metric) over rated units."""
    valid = [u for u in units if len(u) >= 2]
    if not valid:
        return None
    num_o = 0.0
    den_o = 0.0
    all_vals: list[float] = []
    for u in valid:
        m = len(u)
        all_vals.extend(u)
        pair_sum = sum((a - b) ** 2 for i, a in enumerate(u) for b in u[i + 1 :])
        num_o += 2.0 * pair_sum / (m - 1)
        den_o += m
    if den_o == 0:
        return None
    do = num_o / den_o
    n = len(all_vals)
    if n < 2:
        return None
    mean_all = sum(all_vals) / n
    var_sum = sum((v - mean_all) ** 2 for v in all_vals)
    de = 2.0 * var_sum / (n - 1)
    if de == 0:
        return 1.0 if do == 0 else 0.0
    return 1.0 - (do / de)


def compute_agreement(
    per: dict[str, dict[str, dict[str, Any]]],
    evidence: dict[str, dict[str, dict[str, str]]],
    subjects: list[str],
    criteria: list[str],
) -> dict[str, Any]:
    units: list[list[float]] = []
    spreads: list[dict[str, Any]] = []
    na_dis: list[dict[str, Any]] = []
    exact = within_one = total = 0
    for subj in subjects:
        for c in criteria:
            raw = per[subj][c]
            nums = [v for v in raw.values() if isinstance(v, float)]
            nas = [j for j, v in raw.items() if v == "n/a"]
            if nums and nas:
                na_dis.append({"subject": subj, "criterion": c, "raw": raw})
            if len(nums) >= 2:
                units.append(nums)
                total += 1
                sp = max(nums) - min(nums)
                if sp == 0:
                    exact += 1
                if sp <= 1.0:
                    within_one += 1
                if sp >= 2.0:
                    spreads.append({
                        "subject": subj,
                        "criterion": c,
                        "spread": sp,
                        "raw": raw,
                        "evidence": evidence[subj][c],
                    })
    alpha = krippendorff_alpha_interval(units)
    return {
        "rated_cells": total,
        "exact_agreement_rate": round(exact / total, 4) if total else None,
        "within_1_agreement_rate": round(within_one / total, 4) if total else None,
        "krippendorff_alpha_interval": round(alpha, 3) if alpha is not None else None,
        "spread_ge_2_cells": spreads,
        "na_disagreements": na_dis,
    }


def _validate_l2_evidence(letter: str, subj: str, ev: str, max_stills: int) -> tuple[bool, str | None]:
    """Validate that a Layer 2 evidence string cites at least one still assigned to this judge's
    letter for this subject, and cites zero stills belonging to other subjects or out-of-range indices."""
    if not ev.strip():
        return False, "empty_evidence"
    refs = re.findall(r"\b([A-Z])-(\d+)(?:\.png)?\b", ev)
    if not refs:
        return False, "missing_still_citation"
    wrong_letter = [f"{r_let}-{r_num}" for r_let, r_num in refs if r_let != letter]
    if wrong_letter:
        return False, f"wrong_subject_still:{','.join(wrong_letter)}"
    oob = [f"{r_let}-{r_num}" for r_let, r_num in refs if not (1 <= int(r_num) <= max_stills)]
    if oob:
        return False, f"out_of_range_still:{','.join(oob)}(max={max_stills})"
    return True, None


def score_layer2(cal_dir: Path) -> dict[str, Any]:
    key: dict[str, dict[str, str]] = json.loads((cal_dir / "key.json").read_text(encoding="utf-8"))
    manifest_path = cal_dir / "manifest.json"
    still_counts = dict(DEFAULT_L2_STILL_COUNTS)
    active_criteria = list(L2_CRITERIA)
    if manifest_path.exists():
        mdata = json.loads(manifest_path.read_text(encoding="utf-8"))
        l2_meta = mdata.get("_layer2", {})
        if isinstance(l2_meta, dict):
            if isinstance(l2_meta.get("subject_still_counts"), dict):
                for sname, cnt in l2_meta["subject_still_counts"].items():
                    if is_strict_int(cnt) and cnt > 0:
                        still_counts[sname] = cnt
            if isinstance(l2_meta.get("criteria"), list) and l2_meta["criteria"]:
                active_criteria = [str(c) for c in l2_meta["criteria"]]

    judges = sorted(key.keys())
    key_subjects = sorted({subj for mapping in key.values() for subj in mapping.values()})
    per: dict[str, dict[str, dict[str, Any]]] = {}
    evidence: dict[str, dict[str, dict[str, str]]] = {}
    slop_flags: dict[str, dict[str, list[str]]] = {}
    invalid_ratings: list[dict[str, Any]] = []
    invalid_citations: list[dict[str, Any]] = []

    for judge in judges:
        p = cal_dir / f"layer2-{judge}.json"
        if not p.exists():
            raise FileNotFoundError(f"Missing {p}")
        data = load_json_lenient(p)
        for letter, crit_map in data["scores"].items():
            if letter not in key[judge]:
                invalid_citations.append({
                    "judge": judge,
                    "letter": letter,
                    "subject": None,
                    "criterion": "*",
                    "reason": "unknown_subject_letter",
                })
                continue
            subj = key[judge][letter]
            max_stills = still_counts.get(subj)
            if max_stills is None:
                if subj.startswith("board_dispatch"):
                    max_stills = still_counts["board_dispatch"]
                elif subj.startswith("board_workspace"):
                    max_stills = still_counts["board_workspace"]
                else:
                    max_stills = 1
            slop_flags.setdefault(subj, {})[judge] = crit_map.get("slop_flags", [])
            for c in active_criteria:
                entry = crit_map.get(c, ["n/a", ""])
                raw_val = entry[0] if isinstance(entry, list) and entry else "n/a"
                ev = str(entry[1]) if isinstance(entry, list) and len(entry) > 1 else ""
                if isinstance(raw_val, str) and raw_val.strip().lower() == "n/a":
                    val: Any = "n/a"
                elif (
                    isinstance(raw_val, (int, float))
                    and not isinstance(raw_val, bool)
                    and math.isfinite(float(raw_val))
                    and 1.0 <= float(raw_val) <= 5.0
                ):
                    cit_ok, cit_err = _validate_l2_evidence(letter, subj, ev, max_stills)
                    if cit_ok:
                        val = float(raw_val)
                    else:
                        val = "invalid"
                        invalid_citations.append({
                            "judge": judge,
                            "letter": letter,
                            "subject": subj,
                            "criterion": c,
                            "rating": raw_val,
                            "evidence": ev,
                            "reason": cit_err,
                        })
                else:
                    val = "invalid"
                    invalid_ratings.append({
                        "judge": judge,
                        "letter": letter,
                        "subject": subj,
                        "criterion": c,
                        "rating": raw_val,
                        "reason": "out_of_range_or_invalid_type",
                    })
                per.setdefault(subj, {}).setdefault(c, {})[judge] = val
                evidence.setdefault(subj, {}).setdefault(c, {})[judge] = ev

    # Ensure every subject listed in key.json (including omitted board subjects) is present for auditing.
    for s in key_subjects:
        per.setdefault(s, {})
        evidence.setdefault(s, {})
        for c in active_criteria:
            per[s].setdefault(c, {})
            evidence[s].setdefault(c, {})

    subjects = sorted(per.keys())
    board_subjects = sorted(s for s in subjects if s in BOARD_SUBJECTS or s.startswith("board_"))
    board_set = set(board_subjects)
    required_board_judges = max(3, len(judges))

    def cell_vals(subj: str, c: str) -> list[float]:
        return [v for v in per[subj][c].values() if isinstance(v, float)]

    def cell_mean_rounded(subj: str, c: str, min_judges: int = 1) -> float | None:
        vs = cell_vals(subj, c)
        return round(statistics.mean(vs), 2) if len(vs) >= min_judges else None

    ag_all = compute_agreement(per, evidence, subjects, active_criteria)
    ag_new = compute_agreement(per, evidence, subjects, [c for c in NEW_CRITERIA if c in active_criteria])

    incomplete_board_cells: list[dict[str, Any]] = []
    crit_summary: dict[str, Any] = {}
    for c in active_criteria:
        board_means: dict[str, float | None] = {}
        for bs in board_subjects:
            vs = cell_vals(bs, c)
            if len(vs) == required_board_judges:
                board_means[bs] = round(statistics.mean(vs), 2)
            else:
                board_means[bs] = None
                incomplete_board_cells.append({
                    "subject": bs,
                    "criterion": c,
                    "valid_judges": len(vs),
                    "required_judges": required_board_judges,
                    "raw": per[bs][c],
                })
        disp = board_means.get("board_dispatch")
        work = board_means.get("board_workspace")
        ref_means_eligible = {
            s: cell_mean_rounded(s, c, min_judges=2) for s in subjects if s not in board_set
        }
        ref_means_raw = {
            s: cell_mean_rounded(s, c, min_judges=1) for s in subjects if s not in board_set
        }
        scored_all = [m for m in ref_means_eligible.values() if m is not None]
        scored_prim = [ref_means_eligible[s] for s in PRIMARY_ANCHORS.get(c, []) if ref_means_eligible.get(s) is not None]
        scored_pos = [ref_means_eligible[s] for s in POSITIVE_BAR_ANCHORS.get(c, []) if ref_means_eligible.get(s) is not None]
        all_subj = [m for m in [*board_means.values(), *scored_all] if m is not None]

        best_anchor = max(
            ((m, s) for s, m in ref_means_eligible.items() if m is not None),
            default=(None, None),
        )
        crit_units = [cell_vals(s, c) for s in subjects if len(cell_vals(s, c)) >= 2]
        crit_alpha = krippendorff_alpha_interval(crit_units)

        kind = (
            "composite_only" if c in COMPOSITE_CRITERIA
            else ("single_anchor" if c in SINGLE_ANCHOR_CRITERIA else "non_regression")
        )
        crit_entry: dict[str, Any] = {
            "kind": kind,
            "board_dispatch": {"mean": disp, "per_judge": per.get("board_dispatch", {}).get(c, {})},
            "board_workspace": {"mean": work, "per_judge": per.get("board_workspace", {}).get(c, {})},
            "all_anchors_median": round(statistics.median(scored_all), 2) if scored_all else None,
            "primary_anchors_median": round(statistics.median(scored_prim), 2) if scored_prim else None,
            "positive_bar_median": round(statistics.median(scored_pos), 2) if len(scored_pos) >= 2 else None,
            "primary_anchors_scored_count": len(scored_prim),
            "positive_bar_scored_count": len(scored_pos),
            "best_anchor": {"subject": best_anchor[1], "mean": best_anchor[0]} if best_anchor[0] is not None else None,
            "separation_vs_dispatch": round(best_anchor[0] - disp, 2) if (best_anchor[0] is not None and disp is not None) else None,
            "separation_vs_workspace": round(best_anchor[0] - work, 2) if (best_anchor[0] is not None and work is not None) else None,
            "min_mean": min(all_subj) if all_subj else None,
            "max_mean": max(all_subj) if all_subj else None,
            "span": round(max(all_subj) - min(all_subj), 2) if all_subj else None,
            "alpha": round(crit_alpha, 3) if crit_alpha is not None else None,
            "anchor_means_eligible_ge2": ref_means_eligible,
            "anchor_means_raw": ref_means_raw,
        }
        candidate_boards = {bs: {"mean": board_means[bs], "per_judge": per[bs][c]} for bs in board_subjects if bs not in BOARD_SUBJECTS}
        if candidate_boards:
            crit_entry["candidate_boards"] = candidate_boards
        crit_summary[c] = crit_entry

    out_l2: dict[str, Any] = {
        "judges": judges,
        "subjects": subjects,
        "board_subjects": board_subjects,
        "criteria": crit_summary,
        "agreement_all_9": ag_all,
        "agreement_new_7_cmz": ag_new,
        "invalid_ratings": invalid_ratings,
        "invalid_citations": invalid_citations,
        "incomplete_board_cells": incomplete_board_cells,
        "slop_flags": slop_flags,
        "per_subject": per,
        "evidence": evidence,
    }
    if active_criteria != L2_CRITERIA:
        out_l2["criteria_list"] = active_criteria
        out_l2["agreement_all_criteria"] = ag_all
    return out_l2


ITER1_FLOORS: dict[str, float] = {
    "C7": 4.00,
    "C8": 4.00,
    "C9": 3.67,
    "M9": 4.00,
    "M10": 4.00,
    "M11": 3.67,
    "Z6": 3.75,
}


SLOP_STOP = {
    "the", "and", "for", "with", "that", "this", "from", "into", "onto", "each", "every",
    "row", "card", "still", "png", "add", "show", "use", "both", "has", "have", "its", "all", "any", "same",
    "redundant", "duplicate", "duplicated", "repeated", "repeat", "beside", "above", "below", "next",
    "small", "explicit", "text", "link", "button", "label", "visible", "already", "separate", "identical",
}
SLOP_ELEMENTS = {
    "strip": "bar", "minibar": "bar",
    "chip": "pill", "badge": "pill", "tag": "pill",
    "icon": "glyph", "cross": "glyph",
    "donut": "ring",
    "tagline": "subtitle",
    "emoji": "reaction",
}
SLOP_SURFACES = {"initiative": "initiative", "issue": "ticket", "ticket": "ticket"}


def _slop_stem(tok: str) -> str:
    if tok.endswith("ies") and len(tok) > 4:
        tok = tok[:-3] + "y"
    elif tok.endswith("s") and not tok.endswith("ss") and len(tok) > 3:
        tok = tok[:-1]
    return SLOP_ELEMENTS.get(tok, tok)


def slop_terms(flag: Any) -> set[str]:
    """Content terms of a slop flag, element synonyms folded; issue keys and stills only locate it."""
    text = str(flag).lower()
    text = re.sub(r"\b[a-z0-9_.-]*#\d+\b|#\d+", " ", text)
    text = re.sub(r"\b[a-z]-\d+\.png\b", " ", text)
    text = re.sub(r"\bmini-bar\b", " minibar ", text)
    text = re.sub(r"\b(?:has\s+|have\s+)?(?:no|without)\s+labels?\b|\bunlabell?ed\b", " unlabeled ", text)
    return {t for t in (_slop_stem(w) for w in re.findall(r"[a-z]{3,}", text)) if t not in SLOP_STOP}


def slop_surfaces(flag: Any) -> set[str]:
    """Board surfaces a slop flag places its element on, read from its locating phrases."""
    found = set()
    for m in re.finditer(r"\b(?:in|on|inside|within|under|beside|above|below|across)\s+(?=((?:[\w'#.-]+\s*){1,4}))", str(flag).lower()):
        found |= {SLOP_SURFACES[t] for t in (_slop_stem(w) for w in re.findall(r"[a-z]{3,}", m.group(1))) if t in SLOP_SURFACES}
    return found


def shared_slop_defects(slop_map: dict[str, Any]) -> list[dict[str, Any]]:
    """Defects two or more judges logged: flags sharing two folded terms on one board surface pair, and pairs merge."""
    nodes = [
        (judge, flag, slop_terms(flag), slop_surfaces(flag))
        for judge, flags in sorted(slop_map.items()) if isinstance(flags, list)
        for flag in flags
    ]
    parent = list(range(len(nodes)))

    def find(i: int) -> int:
        while parent[i] != i:
            parent[i] = parent[parent[i]]
            i = parent[i]
        return i

    shared: dict[tuple[int, int], set[str]] = {}
    for i in range(len(nodes)):
        for j in range(i + 1, len(nodes)):
            if nodes[i][0] == nodes[j][0] or (nodes[i][3] and nodes[j][3] and not nodes[i][3] & nodes[j][3]):
                continue
            overlap = nodes[i][2] & nodes[j][2]
            if len(overlap) >= 2:
                shared[(i, j)] = overlap
                parent[find(j)] = find(i)
    groups: dict[int, list[int]] = {}
    for i in range(len(nodes)):
        groups.setdefault(find(i), []).append(i)
    defects = []
    for members in groups.values():
        judges = sorted({nodes[i][0] for i in members})
        if len(judges) < 2:
            continue
        tokens = set().union(*(o for (i, j), o in shared.items() if i in members))
        flags: dict[str, list[str]] = {}
        for i in members:
            flags.setdefault(nodes[i][0], []).append(str(nodes[i][1]))
        defects.append({"judges": judges, "shared_tokens": sorted(tokens), "flags": flags})
    return defects


def audit_candidate_conditions(l1: dict[str, Any], l2: dict[str, Any]) -> dict[str, Any] | None:
    """Evaluate Conditions 2, 3 and 4 when candidate board subjects are present."""
    cand_boards = [s for s in l2.get("board_subjects", []) if s not in BOARD_SUBJECTS]
    if not cand_boards:
        return None
    crit = l2["criteria"]
    active_c = list(crit.keys())
    audit: dict[str, Any] = {}

    for bs in cand_boards:
        layout = "dispatch" if bs.startswith("board_dispatch_") else "workspace"
        suffix = bs.replace(f"board_{layout}_", "", 1)
        base_key = f"board_{layout}"

        # Condition 2 (Layer 1)
        land_tier = f"{suffix}-{layout}-landing"
        full_tier = f"{suffix}-{layout}-full"
        base_land_tier = f"{layout}-landing"
        land = l1.get(land_tier)
        full = l1.get(full_tier)
        base_land = l1.get(base_land_tier)
        c2_checks: dict[str, Any] = {}
        if land and full:
            z4_all_exact = land.get("panel_complete") and all(
                m["probes"]["Z4"]["status"] == "exact" for m in land["models"].values()
            )
            total_cm = land["total_critical_misreads"] + full["total_critical_misreads"]
            m7_header_misreads = sum(
                1 for t in (land, full) for m in t["models"].values()
                if m["probes"]["M7"].get("slot_header_misread_14_of_14")
            )
            a_land = land.get("mean_weighted_accuracy")
            e_land = land.get("mean_exact_rate")
            a_full = full.get("mean_weighted_accuracy")
            e_full = full.get("mean_exact_rate")
            base_land_complete = bool(base_land and base_land.get("panel_complete"))
            b_land = base_land.get("mean_weighted_accuracy") if base_land_complete else None
            per_model_6_of_7 = full.get("panel_complete") and all(
                m["exact_count"] >= 6 for m in full["models"].values()
            )
            z5_eligible = bool(full.get("release_z5_all_models_eligible"))
            c2_checks = {
                "panel_complete": bool(land.get("panel_complete") and full.get("panel_complete")),
                "baseline_landing_panel_complete": base_land_complete,
                "zero_critical_misreads": total_cm == 0,
                "zero_m7_header_misreads": m7_header_misreads == 0,
                "z4_landing_100pct": bool(z4_all_exact),
                "a_land_ge_075": a_land is not None and a_land >= 0.75,
                "e_land_ge_065": e_land is not None and e_land >= 0.65,
                "a_land_gain_ge_040": (a_land is not None and b_land is not None and round(a_land - b_land, 4) >= 0.40),
                "a_full_ge_090": a_full is not None and a_full >= 0.90,
                "e_full_ge_085": e_full is not None and e_full >= 0.85,
                "full_every_model_ge_6_of_7": bool(per_model_6_of_7),
                "z5_audited_trace_eligible": z5_eligible,
                "metrics": {
                    "a_land": a_land, "e_land": e_land, "b_land": b_land,
                    "a_full": a_full, "e_full": e_full, "total_cm": total_cm,
                },
            }
            c2_pass = all(v for k, v in c2_checks.items() if k != "metrics")
        else:
            c2_pass = False
            c2_checks = {"error": f"missing_tiers:{land_tier},{full_tier}"}

        # Condition 3 (Layer 2 floors, axis gains, positive bar parity, anti-slop)
        def _mean(subj: str, c: str) -> float | None:
            if subj in BOARD_SUBJECTS:
                return crit[c][subj]["mean"]
            return (crit[c].get("candidate_boards") or {}).get(subj, {}).get("mean")

        def _bmax(c: str) -> float | None:
            vals = [v for v in (_mean("board_dispatch", c), _mean("board_workspace", c)) if v is not None]
            return max(vals) if vals else None

        floor_results: dict[str, Any] = {}
        for c, flr in ITER1_FLOORS.items():
            cm = _mean(bs, c)
            bm = _mean(base_key, c)
            pos_med = crit[c].get("positive_bar_median")
            if c in POSITIVE_BAR_ANCHORS:
                req = max(flr, min(pos_med, 4.00)) if pos_med is not None else max(flr, 4.00)
                ok = cm is not None and cm >= req
            else:
                req = flr
                ok = cm is not None and bm is not None and cm >= req and cm > bm
            floor_results[c] = {"mean": cm, "baseline": bm, "required": req, "pass": ok}

        def _axis_delta(cs: list[str]) -> float | None:
            ds = []
            for c in cs:
                cm, bmx = _mean(bs, c), _bmax(c)
                if cm is None or bmx is None:
                    return None
                ds.append(cm - bmx)
            return round(statistics.mean(ds), 2)

        c_delta = _axis_delta(["C7", "C8", "C9"])
        m_delta = _axis_delta(["M9", "M10", "M11"])
        z_delta = _axis_delta(["Z6"])
        slop_map = l2.get("slop_flags", {}).get(bs, {})
        judges_with_slop = sum(1 for flags in slop_map.values() if isinstance(flags, list) and len(flags) > 0)
        shared_defects = shared_slop_defects(slop_map)
        c3_checks = {
            "floors": floor_results,
            "c_axis_delta_vs_bmax": c_delta,
            "m_axis_delta_vs_bmax": m_delta,
            "z_axis_delta_vs_bmax": z_delta,
            "c_delta_ge_1_00": c_delta is not None and c_delta >= 1.00,
            "m_delta_ge_1_00": m_delta is not None and m_delta >= 1.00,
            "z_delta_ge_0_75": z_delta is not None and z_delta >= 0.75,
            "judges_logging_any_slop_flags": judges_with_slop,
            "shared_slop_defects_ge_2_judges": len(shared_defects),
            "shared_slop_defects": shared_defects,
            "slop_flags_raw": slop_map,
        }
        c3_pass = (
            all(r["pass"] for r in floor_results.values())
            and c3_checks["c_delta_ge_1_00"]
            and c3_checks["m_delta_ge_1_00"]
            and c3_checks["z_delta_ge_0_75"]
            and len(shared_defects) == 0
        )

        # Condition 4 (all 15 existing judged criteria complete and >= baseline - 0.50)
        c4_results: dict[str, Any] = {}
        missing_c4 = [c for c in CONDITION4_EXISTING_CRITERIA if c not in active_c]
        for c in CONDITION4_EXISTING_CRITERIA:
            if c not in active_c:
                c4_results[c] = {"candidate": None, "baseline": None, "delta": None, "pass": False}
                continue
            cm, bm = _mean(bs, c), _mean(base_key, c)
            delta = round(cm - bm, 2) if (cm is not None and bm is not None) else None
            c4_results[c] = {
                "candidate": cm,
                "baseline": bm,
                "delta": delta,
                "pass": (delta is not None and delta >= -0.50),
            }
        c4_pass = (not missing_c4) and all(r["pass"] for r in c4_results.values())

        audit[bs] = {
            "condition2_pass": c2_pass,
            "condition2": c2_checks,
            "condition3_pass": c3_pass,
            "condition3": c3_checks,
            "condition4_pass": c4_pass,
            "condition4_missing_criteria": missing_c4,
            "condition4": c4_results,
            "all_layer1_layer2_pass": bool(c2_pass and c3_pass and c4_pass),
        }
    return audit


def apply_round_conditions(cond_audit: dict[str, Any], round_out: dict[str, Any]) -> None:
    for bs, ca in cond_audit.items():
        layout = "dispatch" if bs.startswith("board_dispatch_") else "workspace"
        c1 = perception_scoring.condition1(round_out, layout)
        ca["condition1"] = c1
        ca["condition1_pass"] = c1["pass"]
        rules = perception_scoring.owner_rules_pass(round_out, bs)
        if rules is not None:
            ca["condition3"]["owner_rules"] = rules
            ca["condition3_pass"] = bool(ca["condition3_pass"] and rules["pass"])
        pair = ((round_out.get("presentation") or {}).get("pairwise") or {}).get(layout)
        if pair is not None:
            ca["condition3"]["pairwise_vs_baseline"] = pair
        ca["all_layer1_layer2_pass"] = bool(ca["condition2_pass"] and ca["condition3_pass"] and ca["condition4_pass"])
        ca["all_conditions_1_to_4_pass"] = bool(ca["condition1_pass"] and ca["all_layer1_layer2_pass"])


def print_round(r: dict[str, Any]) -> None:
    print("\n=== ROUND PANEL (#525) ===")
    for layer in ("layer1", "layer2", "glance"):
        seats = (r.get("panel") or {}).get(layer) or []
        print(f"  {layer}: " + "; ".join(f"{s.get('seat')}={s.get('model')} ({s.get('effort')})" for s in seats))
    if r.get("panel_problems"):
        print("  panel problems: " + "; ".join(r["panel_problems"]))
    if not r.get("layer2_seats_match_key"):
        print("  Layer 2 seats in key.json differ from the panel")
    owner = r.get("owner_g1") or {}
    print("\n=== OWNER G1 LOOK (gates Condition 1) ===")
    if not owner.get("run"):
        print(f"  not run: {owner.get('reason')}")
    else:
        print(f"  first layout {owner.get('first_layout')} (as planned: {owner.get('first_layout_as_planned')}), cutoff {owner.get('cutoff_s')} s")
        for layout, look in owner.get("layouts", {}).items():
            print(f"  {layout}: {look['answer']['status']} {look['answer']['matched']}/{look['answer']['of']}, "
                  f"{look['time_s']} s, exact={look['exact']}")
    m = r.get("measured") or {}
    print("\n=== MEASURED PERCEPTION CHECKS ===")
    if not m.get("measured"):
        print(f"  not measured: {m.get('reason')}")
    else:
        print("| Subject | View | 1.4.3 (gate) | 1.4.11 min / <3 | APCA min Lc | x-height min px / deg | Lines per card | Ids per card | Chars before action |")
        print("| --- | --- | --- | --- | --- | --- | --- | --- | --- |")
        for subject, views in m["subjects"].items():
            for name, v in views.items():
                cards = v["cards"]
                print(
                    f"| {subject} | {name} | {'pass' if v['wcag_1_4_3_pass'] else 'FAIL'} {v['wcag_1_4_3_min']} | "
                    f"{v['wcag_1_4_11_min']} / {v['wcag_1_4_11_below_3']} | {v['apca_min_abs_lc']} | "
                    f"{v['x_height_min_px']} / {v['x_height_min_deg']} | "
                    f"{','.join(str(c['prompt_lines']) for c in cards)} | "
                    f"{','.join(str(c['identifier_count']) for c in cards)} | "
                    f"{','.join(str(c['chars_before_action']) for c in cards)} |"
                )
    g = r.get("glance")
    if g:
        print("\n=== GLANCE TIER (diagnostic): smallest rung still exact ===")
        for seat, by_layout in g["smallest_exact_rung"].items():
            print(f"  {seat}: " + ", ".join(f"{k}={v or 'none'}" for k, v in by_layout.items()))
        if g["missing_replies"]:
            print(f"  missing replies: {len(g['missing_replies'])}")
    p = r.get("presentation") or {}
    if p.get("asked"):
        print("\n=== LAYER 2 PRESENTATION ===")
        for subject, res in p["owner_rules"].items():
            print(f"  owner rules {subject}: {'pass' if res['pass'] else 'FAIL'} "
                  + ", ".join(f"{rid}={v['fails']} fail" for rid, v in res["rules"].items()))
        for layout, by_q in p["pairwise"].items():
            print(f"  pairwise {layout}: " + ", ".join(f"{q}={v['winner']} ({v['candidate']}-{v['baseline']})" for q, v in by_q.items()))
        print(f"  invalid mark citations={len(p['invalid_mark_citations'])}, uncited answers={len(p['uncited_answers'])}, "
              f"contradictions with measurement={len(p['contradictions'])}")


def _fmt_nav(pinfo: dict[str, Any]) -> str:
    sc = pinfo["step_cost"]
    if isinstance(sc, dict):
        sfx = "lb" if sc.get("includes_fullpage_slice_lower_bound") else "st"
        return f"{sc['minimum_step_lower_bound']}{sfx}"
    pnc = pinfo.get("partial_navigation_cost")
    if isinstance(pnc, dict):
        sfx = "lb" if pnc.get("includes_fullpage_slice_lower_bound") else "st"
        return f"unreach(p:{pnc['minimum_step_lower_bound']}{sfx})"
    return "unreach"


def main() -> None:
    if len(sys.argv) < 2:
        print("Usage: score_calibration.py <calibration-dir>", file=sys.stderr)
        sys.exit(2)
    cal_dir = Path(sys.argv[1])
    l1 = score_layer1(cal_dir)
    l2 = score_layer2(cal_dir)
    summary: dict[str, Any] = {"layer1": l1, "layer2": l2}
    cond_audit = audit_candidate_conditions(l1, l2)
    manifest = json.loads((cal_dir / "manifest.json").read_text(encoding="utf-8"))
    round_out = None
    if "_round" in manifest:
        key = json.loads((cal_dir / "key.json").read_text(encoding="utf-8"))
        round_out = perception_scoring.score_round(cal_dir, manifest, key)
        summary["round"] = round_out
        if cond_audit is not None:
            apply_round_conditions(cond_audit, round_out)
    if cond_audit is not None:
        summary["candidate_audit"] = cond_audit
    (cal_dir / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")

    print("=== LAYER 1 COLD-READER CALIBRATION SUMMARY ===")
    print("| Tier | Mean Exact | Mean Weighted | Total Critical Misreads | Scripted Z5 Gate | Per-Model Exact / Weighted (CMs) |")
    print("| --- | --- | --- | --- | --- | --- |")
    for tier, td in l1.items():
        parts = []
        for m, md in td["models"].items():
            parts.append(f"{m}: {md['exact_count']}/7 ({md['weighted_accuracy']*100:.1f}%, CM={md['critical_misread_count']})")
        z5_ok = "PASS" if td["scripted_z5_path"].get("passes_z5_path_gate") else "FAIL"
        if td.get("panel_complete"):
            ex_s = f"{td['mean_exact_rate']*100:.1f}%"
            wt_s = f"{td['mean_weighted_accuracy']*100:.1f}%"
        else:
            miss = ",".join(td.get("missing_models") or [])
            ex_s = f"INCOMPLETE(missing:{miss})"
            wt_s = "INCOMPLETE"
        print(
            f"| {tier} | {ex_s} | {wt_s} | "
            f"{td['total_critical_misreads']} | {z5_ok} | {'; '.join(parts)} |"
        )

    print("\n=== LAYER 1 PER-PROBE BREAKDOWN (status / verified manifest cost) ===")
    for tier, td in l1.items():
        print(f"\n[{tier}] scripted_z5_path={td['scripted_z5_path']}")
        for pr in L1_PROBES:
            row = []
            for m, md in td["models"].items():
                pinfo = md["probes"][pr]
                cm = f"[{','.join(pinfo['critical_misreads'])}]" if pinfo["critical_misreads"] else ""
                row.append(f"{m}={pinfo['status']}{cm}({_fmt_nav(pinfo)})")
            print(f"  {pr}: " + " | ".join(row))

    print("\n=== LAYER 2 CALIBRATION SUMMARY (eligible anchors: >=2 numeric judges) ===")
    active_c = list(l2["criteria"].keys())
    ag_all = l2["agreement_all_9"]
    ag_new = l2["agreement_new_7_cmz"]
    print(
        f"All {len(active_c)} criteria: rated={ag_all['rated_cells']}, exact={ag_all['exact_agreement_rate']*100:.1f}%, "
        f"within<=1={ag_all['within_1_agreement_rate']*100:.1f}%, alpha={ag_all['krippendorff_alpha_interval']}, "
        f"spread>=2={len(ag_all['spread_ge_2_cells'])}, na_disagree={len(ag_all['na_disagreements'])}"
    )
    print(
        f"New 7 C/M/Z:    rated={ag_new['rated_cells']}, exact={ag_new['exact_agreement_rate']*100:.1f}%, "
        f"within<=1={ag_new['within_1_agreement_rate']*100:.1f}%, alpha={ag_new['krippendorff_alpha_interval']}, "
        f"spread>=2={len(ag_new['spread_ge_2_cells'])}, na_disagree={len(ag_new['na_disagreements'])}"
    )
    if l2.get("invalid_ratings") or l2.get("invalid_citations") or l2.get("incomplete_board_cells"):
        print(
            f"Layer 2 audit flags: invalid_ratings={len(l2.get('invalid_ratings', []))}, "
            f"invalid_citations={len(l2.get('invalid_citations', []))}, "
            f"incomplete_board_cells={len(l2.get('incomplete_board_cells', []))}"
        )
    cand_cols = [s for s in l2.get("board_subjects", []) if s not in BOARD_SUBJECTS]
    cand_hdr = (" | " + " | ".join(cand_cols)) if cand_cols else ""
    cand_sep = (" | " + " | ".join(["---"] * len(cand_cols))) if cand_cols else ""
    print(f"\n| Crit | Type | Dispatch | Workspace{cand_hdr} | Pos Bar | Prim Med | Best Anchor | Span | Alpha |")
    print(f"| --- | --- | --- | ---{cand_sep} | --- | --- | --- | --- | --- |")
    for c in active_c:
        cd = l2["criteria"][c]
        ba = f"{cd['best_anchor']['subject']} ({cd['best_anchor']['mean']:.2f})" if cd["best_anchor"] else "n/a"
        pm = f"{cd['primary_anchors_median']:.2f}" if cd["primary_anchors_median"] is not None else "n/a"
        pb = f"{cd['positive_bar_median']:.2f}" if cd["positive_bar_median"] is not None else "n/a"
        dm = f"{cd['board_dispatch']['mean']:.2f}" if cd["board_dispatch"]["mean"] is not None else "INCOMPLETE"
        wm = f"{cd['board_workspace']['mean']:.2f}" if cd["board_workspace"]["mean"] is not None else "INCOMPLETE"
        sp = f"{cd['span']:.2f}" if cd["span"] is not None else "n/a"
        cvals = ""
        if cand_cols:
            cb = cd.get("candidate_boards") or {}
            cvals = " | " + " | ".join(
                f"{cb[s]['mean']:.2f}" if (s in cb and cb[s]["mean"] is not None) else "INCOMPLETE"
                for s in cand_cols
            )
        print(
            f"| {c} | {cd['kind']} | {dm} | {wm}{cvals} | "
            f"{pb} | {pm} | {ba} | {sp} | {cd['alpha']} |"
        )
    if round_out is not None:
        print_round(round_out)
    if cond_audit and round_out is not None:
        print("\n=== CANDIDATE SHIP-RULE AUDIT (CONDITIONS 1 TO 4) ===")
        for bs, ca in cond_audit.items():
            c1 = ca["condition1"]
            print(
                f"  {bs}: Cond1={'PASS' if ca['condition1_pass'] else 'FAIL'} "
                f"(owner G1 {'exact' if c1['owner_exact_this_layout'] else 'not exact'}, "
                f"{c1['owner_time_s']} s; WCAG 1.4.3 {'pass' if c1['checks']['wcag_1_4_3'] else 'fail'}), "
                f"Cond2={'PASS' if ca['condition2_pass'] else 'FAIL'}, "
                f"Cond3={'PASS' if ca['condition3_pass'] else 'FAIL'}, "
                f"Cond4={'PASS' if ca['condition4_pass'] else 'FAIL'} -> "
                f"OVERALL={'PASS' if ca['all_conditions_1_to_4_pass'] else 'FAIL'}"
            )
            rules = ca["condition3"].get("owner_rules")
            if rules and not rules["pass"]:
                print(f"    owner rules failed: {', '.join(rules.get('failed') or []) or rules.get('reason', 'incomplete')}")
            for d in ca["condition3"]["shared_slop_defects"]:
                print(f"    shared slop ({', '.join(d['judges'])}; {', '.join(d['shared_tokens'])}): "
                      + " | ".join(f for fs in d["flags"].values() for f in fs))
    elif cond_audit:
        print("\n=== CANDIDATE SHIP-RULE AUDIT (CONDITIONS 2, 3, 4) ===")
        for bs, ca in cond_audit.items():
            print(
                f"  {bs}: Cond2={'PASS' if ca['condition2_pass'] else 'FAIL'}, "
                f"Cond3={'PASS' if ca['condition3_pass'] else 'FAIL'}, "
                f"Cond4={'PASS' if ca['condition4_pass'] else 'FAIL'} -> "
                f"OVERALL={'PASS' if ca['all_layer1_layer2_pass'] else 'FAIL'}"
            )
            for d in ca["condition3"]["shared_slop_defects"]:
                print(f"    shared slop ({', '.join(d['judges'])}; {', '.join(d['shared_tokens'])}): "
                      + " | ".join(f for fs in d["flags"].values() for f in fs))


if __name__ == "__main__":
    main()
