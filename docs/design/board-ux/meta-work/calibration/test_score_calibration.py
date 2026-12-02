import json
import sys
import unittest
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import score_calibration as sc  # noqa: E402

ROUND2 = HERE.parent / "fixture" / "iter1" / "round-2" / "evaluation"


def load_reply(name: str) -> dict[str, Any]:
    return sc.load_json_lenient(ROUND2 / f"layer1-{name}.json")


def grade(name: str) -> dict[str, Any]:
    manifest = json.loads((ROUND2 / "manifest.json").read_text(encoding="utf-8"))
    tier = name.rsplit("-", 1)[0]
    return sc.grade_layer1_response(tier, load_reply(name), manifest)


class LedgerV2CountsTest(unittest.TestCase):
    def test_accepts_corrected_key_as_dict(self) -> None:
        counts, bad = sc.parse_state_counts({"merged": 1, "needs_you": 1, "to_go": 1, "ready": 1})
        self.assertTrue(sc.validate_m5_counts("ledger_v2", counts, bad, False))

    def test_accepts_corrected_key_as_string(self) -> None:
        counts, bad = sc.parse_state_counts("1 merged · 1 needs you · 1 to go · 1 ready")
        self.assertTrue(sc.validate_m5_counts("ledger_v2", counts, bad, False))

    def test_rejects_counts_off_the_key(self) -> None:
        self.assertFalse(sc.validate_m5_counts("ledger_v2", {"ready": 2}, [], False))
        self.assertFalse(sc.validate_m5_counts("ledger_v2", {"to_go": 2}, [], False))

    def test_rejects_wrong_to_go_in_string(self) -> None:
        counts, bad = sc.parse_state_counts("1 merged · 1 needs you · 2 to go · 1 ready")
        self.assertEqual(counts.get("to_go"), 2)
        self.assertFalse(sc.validate_m5_counts("ledger_v2", counts, bad, False))

    def test_round2_reply_scores_ledger_v2(self) -> None:
        m5 = grade("iter1-dispatch-full-gpt_sol")["M5"]
        self.assertTrue(m5["ledger_v2_ok"])
        self.assertFalse(m5["bad_counts_any"])


class BoardQualifierTest(unittest.TestCase):
    def test_accepts_board_printed_qualifiers(self) -> None:
        self.assertEqual(sc.match_canonical_bucket("Offline mode (epic gizmo#20, no run)"), "offline_mode")
        self.assertEqual(sc.match_canonical_bucket("Milestone v2.3 (milestone)"), "milestone_v23")

    def test_qualifier_alone_names_no_initiative(self) -> None:
        self.assertIsNone(sc.match_canonical_bucket("no run"))
        self.assertIsNone(sc.match_canonical_bucket("Milestone"))
        self.assertIsNone(sc.match_canonical_bucket("Offline mode (billing)"))

    def test_round2_reply_scores_c6(self) -> None:
        c6 = grade("iter1-dispatch-full-claude_sonnet")["C6"]
        self.assertEqual(c6["status"], "exact")
        self.assertEqual(c6["unknown_initiatives"], [])


class Atlas9ActionTest(unittest.TestCase):
    def test_accepts_button_forms(self) -> None:
        for action in (
            'Reply "streets" or "satellite" (buttons: streets / satellite)',
            'Reply "streets" or "satellite" (buttons streets / satellite)',
            'Reply "streets" or "satellite" to pick the default basemap (buttons: streets / satellite)',
        ):
            self.assertTrue(sc.ATLAS9_ACTION_ALLOWLIST_RE.match(action), action)

    def test_rejects_a_third_button(self) -> None:
        action = 'Reply "streets" or "satellite" (buttons: streets / satellite / hybrid)'
        self.assertIsNone(sc.ATLAS9_ACTION_ALLOWLIST_RE.match(action))

    def test_round2_reply_has_no_critical_misread(self) -> None:
        z4 = grade("iter1-workspace-landing-claude_sonnet")["Z4"]
        self.assertEqual(z4["status"], "exact")
        self.assertEqual(z4["critical_misreads"], [])


class MilestoneProgressTest(unittest.TestCase):
    def test_reads_state_counts_beside_progress(self) -> None:
        self.assertTrue(grade("iter1-dispatch-full-gpt_sol")["M5"]["milestone_v23_ok"])
        self.assertTrue(grade("iter1-workspace-full-claude_sonnet")["M5"]["milestone_v23_ok"])

    def test_unanswerable_progress_stays_short(self) -> None:
        self.assertFalse(grade("iter1-workspace-full-gemini_flash")["M5"]["milestone_v23_ok"])


if __name__ == "__main__":
    unittest.main()
