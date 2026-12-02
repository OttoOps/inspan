import json
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve().parent
META = HERE.parent
sys.path.insert(0, str(HERE))

import panel  # noqa: E402
import perception  # noqa: E402
import perception_scoring as ps  # noqa: E402

ROUND2 = META / "fixture" / "iter1" / "round-2"


def run(*args: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run([sys.executable, *args], check=True, capture_output=True, text=True)


class ReplayTest(unittest.TestCase):
    def test_calibration_key_replay_is_unchanged(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "replay"
            run(str(HERE / "build_packets.py"), str(META), str(out), "--key", str(HERE / "key.json"))
            self.assertEqual((out / "key.json").read_bytes(), (HERE / "key.json").read_bytes())
            self.assertEqual((out / "manifest.json").read_bytes(), (HERE / "manifest.json").read_bytes())
            self.assertFalse((out / "glance").exists())
            judge = (out / "layer2" / "claude_opus" / "judge.md").read_text(encoding="utf-8")
            self.assertNotIn("Visual presentation", judge)

    def test_round2_key_replay_is_unchanged(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "replay"
            run(str(HERE / "build_packets.py"), str(META), str(out),
                "--candidate-dir", str(ROUND2 / "captures"), "--candidate-label", "iter1",
                "--key", str(ROUND2 / "evaluation" / "key.json"))
            self.assertEqual((out / "manifest.json").read_bytes(),
                             (ROUND2 / "evaluation" / "manifest.json").read_bytes())

    def test_calibration_rescore_is_unchanged(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            cal = Path(tmp) / "cal"
            shutil.copytree(HERE, cal, ignore=shutil.ignore_patterns("*.py", "__pycache__"))
            run(str(HERE / "score_calibration.py"), str(cal))
            self.assertEqual((cal / "summary.json").read_bytes(), (HERE / "summary.json").read_bytes())


class MeasureTest(unittest.TestCase):
    def test_contrast_formulas(self) -> None:
        self.assertAlmostEqual(perception.wcag_ratio([0, 0, 0], [255, 255, 255]), 21.0, places=2)
        self.assertAlmostEqual(perception.apca_lc([0, 0, 0], [255, 255, 255]), 106.04, places=1)
        self.assertAlmostEqual(perception.apca_lc([255, 255, 255], [0, 0, 0]), -107.88, places=1)

    def test_identifiers_count_the_17_card_as_three(self) -> None:
        ids = perception.identifiers('t3-codemode#17 Reply "merge" to merge #17 PR 5/6 #63 (skills install guide)')
        self.assertEqual(ids, ["#17", "PR 5/6", "#63"])

    def test_large_text_threshold(self) -> None:
        self.assertTrue(perception.is_large(24, 400))
        self.assertTrue(perception.is_large(18.67, 700))
        self.assertFalse(perception.is_large(18.67, 600))


class ReviewFixesTest(unittest.TestCase):
    def test_unresolved_background_fails_without_pixels_and_samples_with_them(self) -> None:
        from PIL import Image, ImageDraw
        rv = raw_view("dispatch", "landing", (1440, 900), "light", [100])
        rv["text"][0]["bg_unresolved"] = True
        rv["text"][0]["fg_raw"] = [240, 240, 240, 1]
        self.assertFalse(perception.score_view(rv, None, None)["wcag_1_4_3"]["pass"])
        im = Image.new("RGB", (1440, 900), (20, 20, 20))
        scored = perception.score_view(rv, None, None, im)["wcag_1_4_3"]
        self.assertTrue(scored["pass"])
        self.assertEqual(scored["sampled_from_pixels"], 1)

    def test_sampling_takes_the_worst_background_not_a_dark_patch_as_text(self) -> None:
        from PIL import Image, ImageDraw
        rv = raw_view("dispatch", "landing", (1440, 900), "light", [100])
        rv["text"][0].update({"bg_unresolved": True, "fg_raw": [120, 120, 120, 1]})
        im = Image.new("RGB", (1440, 900), (124, 124, 124))
        ImageDraw.Draw(im).rectangle([20, 110, 120, 130], fill=(0, 0, 0))
        scored = perception.score_view(rv, None, None, im)["wcag_1_4_3"]
        self.assertFalse(scored["pass"])
        self.assertLess(scored["min_ratio"], 1.5)

    def test_sampling_keeps_the_foreground_opacity(self) -> None:
        from PIL import Image
        rv = raw_view("dispatch", "landing", (1440, 900), "light", [100])
        im = Image.new("RGB", (1440, 900), (0, 0, 0))
        rv["text"][0].update({"bg_unresolved": True, "fg_raw": [255, 255, 255, 1]})
        self.assertTrue(perception.score_view(rv, None, None, im)["wcag_1_4_3"]["pass"])
        rv["text"][0]["fg_opacity"] = 0.1
        faded = perception.score_view(rv, None, None, im)["wcag_1_4_3"]
        self.assertFalse(faded["pass"])
        self.assertLess(faded["min_ratio"], 2.0)
        rv["text"][0].update({"fg_opacity": 1.0, "fg_effects_unresolved": True})
        blended = perception.score_view(rv, None, None, im)["wcag_1_4_3"]
        self.assertFalse(blended["pass"])
        self.assertEqual(len(blended["unresolved"]), 1)

    def test_a_second_look_at_a_layout_voids_it(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            truth = [{"ticket": "a#1", "reply": "merge", "options": ["merge"]}]
            g1 = {"first": "dispatch", "cutoff_s": 60.0, "layouts": {"dispatch": {"waiting": truth}, "workspace": {"waiting": truth}}}
            ok = [{"ticket": "#1", "reply": "merge"}]
            looks = [{"layout": "dispatch", "order": 1, "time_s": 70.0, "abandoned": True, "answer": []},
                     {"layout": "dispatch", "order": 2, "time_s": 9.0, "answer": ok}]
            (Path(tmp) / "g1-owner.json").write_text(json.dumps({"looks": looks}), encoding="utf-8")
            look = ps.score_owner(Path(tmp), g1)["layouts"]["dispatch"]
            self.assertFalse(look["exact"])
            self.assertEqual(look["looks_recorded"], 2)

    def test_state_report_keeps_only_cues_that_change_with_state(self) -> None:
        rv = raw_view("dispatch", "landing", (1440, 900), "light", [10])
        grey, white, blue = [200, 200, 200], [255, 255, 255], [40, 90, 200]
        rv["controls"] = [{
            "el": "button.seg", "label": "Initiative", "region": "p-0", "box": [0, 0, 10, 10],
            "author_styled": True, "state": "aria-pressed=true", "state_cues": ["fill"],
            "cues": [{"cue": "border-top", "color": grey, "against": white},
                     {"cue": "fill", "color": blue, "against": white}],
        }]
        c = perception.score_view(rv, None, None)["wcag_1_4_11"]
        self.assertEqual(c["state_cues_checked"], 1)
        self.assertEqual(c["state_cues_below_3"], [])
        self.assertEqual(len(c["below_3"]), 0)

    def test_a_look_at_the_cutoff_is_not_exact(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            truth = [{"ticket": "a#1", "reply": "merge", "options": ["merge"]}]
            g1 = {"first": "dispatch", "cutoff_s": 60.0, "layouts": {"dispatch": {"waiting": truth}, "workspace": {"waiting": truth}}}
            looks = [{"layout": "dispatch", "order": 1, "time_s": 60.0, "answer": [{"ticket": "#1", "reply": "merge"}]}]
            (Path(tmp) / "g1-owner.json").write_text(json.dumps({"looks": looks}), encoding="utf-8")
            self.assertFalse(ps.score_owner(Path(tmp), g1)["layouts"]["dispatch"]["exact"])

    def test_wcag_gate_needs_all_three_views(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            views = {}
            for fixture, size in (("g1", (1920, 1080)), ("landing", (1440, 900))):
                views[fixture] = perception.score_view(raw_view("dispatch", fixture, size, "dark", [10]), None, None)
            (Path(tmp) / "perception.json").write_text(json.dumps({"subjects": {"candidate": views}}), encoding="utf-8")
            gate = ps.score_measured(Path(tmp))["wcag_1_4_3_gate"]["dispatch"]
            self.assertFalse(gate["pass"])
            self.assertEqual(gate["missing_views"], ["landing 1920x1080"])

    def test_fresh_round_refuses_other_seats(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            res = subprocess.run([sys.executable, str(HERE / "build_packets.py"), str(META), str(Path(tmp) / "o"),
                                  "--judges", "claude_opus", "gpt_sol", "gemini_carbon"], capture_output=True, text=True)
            self.assertNotEqual(res.returncode, 0)
            self.assertIn("#525 Layer 2 panel", res.stderr)


class G1GradingTest(unittest.TestCase):
    TRUTH = [
        {"ticket": "t3-codemode#226", "reply": "merge", "options": ["merge"]},
        {"ticket": "t3-codemode#431", "reply": "keys ready", "options": ["keys ready"]},
    ]

    def test_exact_needs_every_ticket_and_reply(self) -> None:
        g = ps.grade_waiting([{"ticket": "#226", "reply": "Merge"}, {"ticket": "t3-codemode#431", "reply": '"keys ready"'}], [], self.TRUTH)
        self.assertEqual(g["status"], "exact")

    def test_pr_number_in_place_of_ticket_is_wrong(self) -> None:
        g = ps.grade_waiting([{"ticket": "#163", "reply": "merge"}, {"ticket": "#431", "reply": "keys ready"}], [], self.TRUTH)
        self.assertEqual(g["status"], "partial")
        self.assertEqual(g["missing"], ["226"])

    def test_unsure_blocks_exact(self) -> None:
        g = ps.grade_waiting([{"ticket": "#226", "reply": "merge"}, {"ticket": "#431", "reply": "keys ready"}], ["second number"], self.TRUTH)
        self.assertEqual(g["status"], "partial")


def raw_view(layout: str, fixture: str, size: tuple[int, int], theme: str, pane_chars: list[int]) -> dict[str, Any]:
    w, h = size
    panes = []
    text = []
    y = 100
    for i, chars in enumerate(pane_chars):
        box = [16, y, w - 16, y + 150]
        panes.append({"id": f"p-{i}", "kind": "pane", "label": f"Pane {i}", "box": box})
        text.append({"el": "span", "text": "x" * 10, "chars": chars, "region": f"p-{i}", "card": None,
                     "box": [20, y + 10, 400, y + 30], "area": chars * 40, "size_px": 13, "weight": 400,
                     "inactive": False, "x_height_px": 7, "fg": [230, 230, 230], "bg": [20, 20, 20]})
        y += 170
    cards = [{"index": 1, "box": [20, 140, w - 20, 180], "region": "p-0",
              "text": "t3-codemode#17 Reply merge to merge #17 PR 5/6 #63", "prompt_lines": 2,
              "action": "merge", "chars_before_action": 60}]
    return {"name": f"{layout}-{fixture}-{w}", "fixture": fixture, "layout": layout, "theme": theme,
            "w": w, "h": h, "still": f"{layout}.png", "viewport": [w, h], "regions": panes,
            "cards": cards, "text": text, "controls": []}


class Round525Test(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.tmp)

    def _perception(self) -> Path:
        out: dict[str, Any] = {"monitor": None, "subjects": {}}
        for subject in ("candidate", "baseline"):
            views = {}
            for layout in ("dispatch", "workspace"):
                for fixture, size, theme in (("landing", (1440, 900), "light"), ("landing", (1440, 900), "dark"),
                                             ("landing", (1920, 1080), "dark"), ("g1", (1920, 1080), "dark")):
                    rv = raw_view(layout, fixture, size, theme, [120, 900, 300])
                    rv["name"] = f"{layout}-{fixture}-{size[0]}-{theme}"
                    sv = perception.score_view(rv, None, None)
                    sv["clutter"] = {"measured": False, "reason": "test"}
                    views[rv["name"]] = sv
            out["subjects"][subject] = views
        path = self.tmp / "perception.json"
        path.write_text(json.dumps(out), encoding="utf-8")
        return path

    def _g1_dir(self) -> Path:
        g1 = self.tmp / "g1"
        g1.mkdir()
        for layout in ("dispatch", "workspace"):
            shutil.copy(ROUND2 / "g1" / f"{layout}-1920-dark.webp", g1 / f"{layout}-1920-dark.webp")
        truth = {"seed": 1, "first": "workspace", "layouts": {
            layout: {"waiting": [{"ticket": "t3-codemode#2", "reply": "windows ready", "options": ["windows ready"]},
                                 {"ticket": "t3-codemode#17", "reply": "merge", "options": ["merge"]}]}
            for layout in ("dispatch", "workspace")}}
        (g1 / "truth.json").write_text(json.dumps(truth), encoding="utf-8")
        return g1

    def _replies(self, out: Path) -> None:
        manifest = json.loads((out / "manifest.json").read_text(encoding="utf-8"))
        key = json.loads((out / "key.json").read_text(encoding="utf-8"))
        rnd = manifest["_round"]
        counts = manifest["_layer2"]["subject_still_counts"]
        crit = manifest["_layer2"]["criteria"]
        for name in rnd["glance"]["packets"]:
            reply = {"waiting": [{"ticket": "#2", "reply": "windows ready"}, {"ticket": "#17", "reply": "merge"}],
                     "unsure": [], "decisions_waiting": 2, "region": "the Needs you band at the top",
                     "action_control": "the merge button"}
            if name.endswith("1-4"):
                reply["unsure"] = ["ticket numbers"]
            (out / f"glance-{name}.json").write_text(json.dumps(reply), encoding="utf-8")
        for judge, mapping in key.items():
            scores, pres, rules = {}, {}, {}
            for letter, subject in mapping.items():
                is_cand = subject.endswith("_iter1")
                board = subject.startswith("board_")
                scores[letter] = {c: [(5 if is_cand else 3) if board else "n/a", f"{letter}-1.png shows it."] for c in crit}
                scores[letter]["slop_flags"] = []
                if board:
                    marked = counts[subject]
                    pres[letter] = {
                        "first_look": {"marks": [f"{letter}-{marked}.png#1"], "answer": "top band"},
                        "density": {"per_mark": {f"{letter}-{marked}.png#1": 2}, "most_text": f"{letter}-{marked}.png#1", "answer": "a"},
                        "hard_to_look_at": [{"mark": f"{letter}-{marked}.png#4", "text": "t", "why": "small"}],
                        "read_twice": [{"mark": f"{letter}-{marked}.png#9", "text": "t", "why": "x"}],
                    }
                    rules[letter] = {r: ["fail" if (r == "O1" and is_cand) else "pass", f"{letter}-{marked}.png#4"] for r in ps.RULES}
                    if is_cand and judge == "gpt_astra":
                        rules[letter]["O2"] = ["fail", "no mark cited"]
                    if is_cand and judge == "claude_fable":
                        rules[letter]["O3"] = ["pass", f"{letter}-{marked}.png#1 is a pane"]
            pairwise = {}
            for pid, p in rnd["pairs"][judge].items():
                cand = next(x for x in p["letters"] if mapping[x].endswith("_iter1"))
                pairwise[pid] = {q: cand for q in ps.QUESTIONS}
            body = json.dumps({"presentation": pres, "rules": rules, "pairwise": pairwise, "scores": scores})
            (out / f"layer2-{judge}.json").write_text(f"```json\n{body}\n```", encoding="utf-8")
        for f in (ROUND2 / "evaluation").glob("layer1-*.json"):
            shutil.copy(f, out / f.name)
        owner = {"monitor": {"diagonal_in": 27, "width_px": 2560, "height_px": 1440, "distance_cm": 65},
                 "looks": [
                     {"layout": "workspace", "order": 1, "time_s": 41.0, "abandoned": False, "confidence": "sure",
                      "answer": [{"ticket": "#2", "reply": "windows ready"}, {"ticket": "#17", "reply": "merge"}], "unsure": []},
                     {"layout": "dispatch", "order": 2, "time_s": 75.0, "abandoned": False, "confidence": "unsure",
                      "answer": [{"ticket": "#2", "reply": "windows ready"}, {"ticket": "#17", "reply": "merge"}], "unsure": []}]}
        (out / "g1-owner.json").write_text(json.dumps(owner), encoding="utf-8")

    def _candidate(self) -> Path:
        cand = self.tmp / "candidate"
        shutil.copytree(ROUND2 / "captures", cand)
        bundle = json.loads((cand / "bundle.json").read_text(encoding="utf-8"))
        for items in bundle["layer2"].values():
            for item in items:
                if item["caption"].startswith("Landing view, desktop"):
                    item["landing"] = "dark" if " dark " in item["caption"] else "light"
        (cand / "bundle.json").write_text(json.dumps(bundle), encoding="utf-8")
        return cand

    def test_new_round_builds_and_scores(self) -> None:
        out = self.tmp / "round"
        perc = self._perception()
        g1 = self._g1_dir()
        with self.assertRaises(subprocess.CalledProcessError) as unlabelled:
            run(str(HERE / "build_packets.py"), str(META), str(self.tmp / "unlabelled"),
                "--candidate-dir", str(ROUND2 / "captures"), "--candidate-label", "iter1",
                "--perception", str(perc), "--g1-dir", str(g1), "--seed", "5")
        self.assertIn("No landing stills for board_dispatch_iter1", unlabelled.exception.stderr)
        cand = self._candidate()
        run(str(HERE / "build_packets.py"), str(META), str(out),
            "--candidate-dir", str(cand), "--candidate-label", "iter1",
            "--perception", str(perc), "--g1-dir", str(g1), "--seed", "5")
        manifest = json.loads((out / "manifest.json").read_text(encoding="utf-8"))
        rnd = manifest["_round"]
        self.assertEqual(sorted(json.loads((out / "key.json").read_text())), sorted(panel.seat_ids(panel.LAYER2_SEATS)))
        self.assertEqual(ps.panel.panel_problems(rnd["panel"]), [])
        self.assertEqual(len(rnd["glance"]["packets"]), 18)
        self.assertNotIn("gemini_carbon", json.dumps(rnd["panel"]))
        judge = (out / "layer2" / "claude_fable" / "judge.md").read_text(encoding="utf-8")
        for needle in ("Visual presentation", "anchor-1.png", "Pairwise choices", "`O4`"):
            self.assertIn(needle, judge)
        self.assertTrue((out / "layer2" / "claude_fable" / "anchor-2.png").exists())

        replay = self.tmp / "replay"
        run(str(HERE / "build_packets.py"), str(META), str(replay),
            "--candidate-dir", str(cand), "--candidate-label", "iter1",
            "--g1-dir", str(g1), "--key", str(out / "key.json"))
        self.assertEqual((replay / "manifest.json").read_bytes(), (out / "manifest.json").read_bytes())
        self.assertEqual((replay / "layer2" / "gpt_astra" / "judge.md").read_bytes(),
                         (out / "layer2" / "gpt_astra" / "judge.md").read_bytes())

        shutil.copy(perc, out / "perception.json")
        self._replies(out)
        run(str(HERE / "score_calibration.py"), str(out))
        summary = json.loads((out / "summary.json").read_text(encoding="utf-8"))
        r = summary["round"]
        self.assertTrue(r["layer2_seats_match_key"])
        bp = r["glance"]["smallest_exact_rung"]["claude_fable"]
        self.assertEqual(bp, {"dispatch": "1-3", "workspace": "1-3"})
        self.assertTrue(r["owner_g1"]["first_layout_as_planned"])
        audit = summary["candidate_audit"]
        ws, dp = audit["board_workspace_iter1"], audit["board_dispatch_iter1"]
        self.assertTrue(ws["condition1"]["owner_exact_this_layout"])
        self.assertFalse(dp["condition1"]["owner_exact_this_layout"])
        self.assertFalse(ws["condition1"]["checks"]["owner_g1_exact_both_layouts"])
        self.assertFalse(ws["condition1_pass"])
        self.assertTrue(ws["condition1"]["checks"]["owner_g1_order_as_planned"])
        self.assertTrue(ws["condition1"]["checks"]["wcag_1_4_3"])
        self.assertIn("reference", r["measured"]["subjects"])
        self.assertFalse(ws["condition3"]["owner_rules"]["pass"])
        self.assertEqual(ws["condition3"]["owner_rules"]["failed"], ["O1"])
        self.assertFalse(ws["condition3"]["owner_rules"]["complete"])
        o3 = r["presentation"]["owner_rules"]["board_workspace_iter1"]["rules"]["O3"]
        self.assertNotIn("claude_fable", o3["votes"])
        self.assertFalse(ws["condition3_pass"])
        self.assertEqual(ws["condition3"]["pairwise_vs_baseline"]["first_look"]["winner"], "candidate")
        pres = r["presentation"]
        self.assertTrue(pres["contradictions"])
        self.assertTrue(any(b["reason"] == "no such mark" for b in pres["invalid_mark_citations"]))


if __name__ == "__main__":
    unittest.main()
