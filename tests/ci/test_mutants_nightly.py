from __future__ import annotations

import contextlib
import importlib.util
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[2] / ".github" / "scripts" / "mutants_nightly.py"
spec = importlib.util.spec_from_file_location("mutants_nightly", SCRIPT)
assert spec is not None and spec.loader is not None
mn = importlib.util.module_from_spec(spec)
sys.modules["mutants_nightly"] = mn
spec.loader.exec_module(mn)

SCHEDULED = {"event": "schedule", "displayTitle": "mutants-nightly, scheduled"}


def dispatch(mode: str, width: int) -> dict[str, str]:
    return {"event": "workflow_dispatch", "displayTitle": f"mutants-nightly {mode}, {width} wide"}


class TestRunType(unittest.TestCase):
    def test_weekly_cron_is_a_full_sweep_at_55(self) -> None:
        self.assertEqual(
            mn.run_type("schedule", "17 3 * * 0", "", ""),
            {"run": "true", "mode": "full", "width": "55"},
        )

    def test_daily_cron_is_a_diff_run_at_40(self) -> None:
        self.assertEqual(
            mn.run_type("schedule", "17 3 * * *", "", ""),
            {"run": "true", "mode": "diff", "width": "40"},
        )

    def test_kill_switch_skips_a_scheduled_run(self) -> None:
        for switch in ("off", "OFF", " off\n"):
            self.assertEqual(
                mn.run_type("schedule", "17 3 * * *", "", switch),
                {"run": "false", "reason": mn.SWITCH_OFF},
            )

    def test_dispatch_ignores_the_kill_switch_and_runs_at_20(self) -> None:
        for mode in ("full", "diff"):
            self.assertEqual(
                mn.run_type("workflow_dispatch", "", mode, "off"),
                {"run": "true", "mode": mode, "width": "20"},
            )

    def test_dispatch_picks_20_or_55(self) -> None:
        for width, want in (("", "20"), ("20", "20"), ("55", "55")):
            self.assertEqual(
                mn.run_type("workflow_dispatch", "", "full", "", width),
                {"run": "true", "mode": "full", "width": want},
            )
        for width in ("40", "60", "wide"):
            with self.assertRaises(mn.PlanError):
                mn.run_type("workflow_dispatch", "", "full", "", width)

    def test_scheduled_widths_ignore_the_dispatch_input(self) -> None:
        self.assertEqual(mn.run_type("schedule", "17 3 * * 0", "", "", "20")["width"], "55")
        self.assertEqual(mn.run_type("schedule", "17 3 * * *", "", "", "55")["width"], "40")

    def test_scheduled_run_narrows_to_what_a_20_wide_dispatch_leaves(self) -> None:
        self.assertEqual(mn.run_type("schedule", "17 3 * * 0", "", "", "", [dispatch("full", 20)])["width"], "35")
        self.assertEqual(mn.run_type("schedule", "17 3 * * *", "", "", "", [dispatch("diff", 20)])["width"], "35")

    def test_scheduled_run_skips_while_a_55_wide_dispatch_runs(self) -> None:
        for cron in ("17 3 * * 0", "17 3 * * *"):
            plan = mn.run_type("schedule", cron, "", "", "", [dispatch("full", 55)])
            self.assertEqual(plan["run"], "false")
            self.assertIn("hold 55 of the 55 job slots", plan["reason"])
            self.assertIn("55 for a mutants-nightly dispatch", plan["reason"])

    def test_a_skipped_sweep_does_not_promise_the_nightly_covers_it(self) -> None:
        sweep = mn.run_type("schedule", "17 3 * * 0", "", "", "", [dispatch("full", 55)])
        nightly = mn.run_type("schedule", "17 3 * * *", "", "", "", [dispatch("full", 55)])
        self.assertTrue(sweep["reason"].endswith(mn.RETRY["full"]))
        self.assertTrue(nightly["reason"].endswith(mn.RETRY["diff"]))

    def test_scheduled_run_counts_every_pull_request_run(self) -> None:
        self.assertEqual(mn.run_type("schedule", "17 3 * * 0", "", "", "", [], 2)["width"], "15")
        plan = mn.run_type("schedule", "17 3 * * *", "", "", "", [dispatch("full", 20)], 2)
        self.assertEqual(plan["run"], "false")
        self.assertIn("20 for a mutants-nightly dispatch, 40 for 2 mutants-diff runs", plan["reason"])

    def test_dispatch_skips_while_a_scheduled_run_runs(self) -> None:
        for width in ("20", "55"):
            plan = mn.run_type("workflow_dispatch", "", "full", "", width, [SCHEDULED])
            self.assertEqual(plan["run"], "false")
            self.assertTrue(plan["reason"].startswith(mn.SCHEDULED_BUSY))

    def test_55_wide_dispatch_narrows_while_a_pull_request_run_holds_slots(self) -> None:
        plan = mn.run_type("workflow_dispatch", "", "full", "", "55", [], 1)
        self.assertEqual(plan["width"], "35")
        self.assertEqual(
            plan["note"],
            "Narrowed from 55 to 35 wide: other mutants runs hold 20 of the 55 job slots "
            "mutants runs share (20 for a mutants-diff run).",
        )
        self.assertEqual(mn.run_type("workflow_dispatch", "", "full", "", "55", [], 2)["width"], "15")
        self.assertEqual(mn.run_type("workflow_dispatch", "", "full", "", "20", [], 2)["width"], "15")
        self.assertEqual(mn.run_type("workflow_dispatch", "", "full", "", "55", [], 3)["run"], "false")

    def test_full_width_has_no_note(self) -> None:
        self.assertNotIn("note", mn.run_type("workflow_dispatch", "", "full", "", "55"))
        self.assertNotIn("note", mn.run_type("workflow_dispatch", "", "full", "", "20", [], 1))

    def test_never_more_than_55_mutants_jobs_at_once(self) -> None:
        crons = {"full": "17 3 * * 0", "diff": "17 3 * * *"}
        for held in ([], [20], [55], [20, 20], [55, 20]):
            for prs in range(4):
                nightly = [dispatch("full", w) for w in held]
                taken = sum(held) + 20 * prs
                plans = [mn.run_type("schedule", c, "", "", "", nightly, prs) for c in crons.values()]
                plans += [mn.pr_width(nightly, prs)]
                if not held:
                    plans += [mn.run_type("workflow_dispatch", "", "full", "", w, nightly, prs) for w in ("20", "55")]
                for plan in plans:
                    width = int(plan.get("width", 0))
                    self.assertTrue(taken + width <= mn.TOTAL or width == 0, (held, prs, plan))


class TestHeldSlots(unittest.TestCase):
    def test_title_carries_the_dispatch_width(self) -> None:
        self.assertEqual(mn.title_width("mutants-nightly full, 55 wide"), 55)
        self.assertEqual(mn.title_width("mutants-nightly diff, drill, 20 wide"), 20)

    def test_a_title_without_a_width_is_an_older_20_wide_dispatch(self) -> None:
        self.assertEqual(mn.title_width("mutants-nightly"), 20)
        self.assertEqual(mn.title_width(""), 20)

    def test_counts_dispatches_and_pull_request_runs(self) -> None:
        scheduled, held = mn.held_slots([SCHEDULED, dispatch("full", 55)], 2)
        self.assertTrue(scheduled)
        self.assertEqual(held, [("mutants-nightly dispatch", 55), ("mutants-diff run", 20), ("mutants-diff run", 20)])


class TestPrWidth(unittest.TestCase):
    def test_grades_20_at_a_time_when_the_slots_are_free(self) -> None:
        self.assertEqual(mn.pr_width([], 0), {"run": "true", "width": "20"})
        self.assertEqual(mn.pr_width([dispatch("full", 20)], 0), {"run": "true", "width": "20"})

    def test_skips_while_a_55_wide_dispatch_runs(self) -> None:
        plan = mn.pr_width([dispatch("full", 55)], 0)
        self.assertEqual(plan["run"], "false")
        self.assertIn("55 for a mutants-nightly dispatch", plan["reason"])
        self.assertTrue(plan["reason"].endswith(mn.RETRY["pr"]))

    def test_skips_while_a_scheduled_run_runs(self) -> None:
        plan = mn.pr_width([SCHEDULED], 0)
        self.assertEqual(plan, {"run": "false", "reason": f"{mn.SCHEDULED_BUSY} {mn.RETRY['pr']}"})

    def test_narrows_beside_other_pull_request_runs(self) -> None:
        self.assertEqual(mn.pr_width([dispatch("full", 20)], 1)["width"], "15")
        self.assertEqual(mn.pr_width([], 2)["width"], "15")
        self.assertEqual(mn.pr_width([], 3)["run"], "false")

    def test_cli_reads_the_runs_as_json(self) -> None:
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf):
            mn.main(["pr-width", json.dumps([dispatch("full", 55)]), "0"])
        self.assertTrue(buf.getvalue().startswith("run=false\nreason=Other mutants runs hold 55"))


class TestRunTypeCli(unittest.TestCase):
    def test_reads_the_width_and_the_active_runs(self) -> None:
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf):
            mn.main(["run-type", "workflow_dispatch", "", "full", "", "55", json.dumps([]), "0"])
        self.assertEqual(buf.getvalue(), "run=true\nwidth=55\nmode=full\n")

    def test_defaults_to_no_active_runs(self) -> None:
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf):
            mn.main(["run-type", "schedule", "17 3 * * 0", "", ""])
        self.assertEqual(buf.getvalue(), "run=true\nwidth=55\nmode=full\n")


class TestRunTypeErrors(unittest.TestCase):
    def test_rejects_unknown_modes_and_events(self) -> None:
        with self.assertRaises(mn.PlanError):
            mn.run_type("workflow_dispatch", "", "weekly", "")
        with self.assertRaises(mn.PlanError):
            mn.run_type("push", "", "", "")
        with self.assertRaises(mn.PlanError):
            mn.run_type("schedule", "@weekly", "", "")


class TestShards(unittest.TestCase):
    def test_nine_mutants_a_shard(self) -> None:
        self.assertEqual(mn.PER_SHARD, 9)
        self.assertEqual(mn.shards(9)["count"], "1")
        self.assertEqual(mn.shards(10)["count"], "2")

    def test_a_diff_sized_run(self) -> None:
        plan = mn.shards(100)
        self.assertEqual(plan["count"], "12")
        self.assertEqual(json.loads(plan["shards"]), list(range(12)))

    def test_run_number_adds_up_to_two_shards(self) -> None:
        self.assertEqual([mn.shards(100, r)["count"] for r in (3, 4, 5)], ["12", "13", "14"])
        self.assertEqual(mn.shards(1, 5)["count"], "1")

    def test_todays_sweep_fills_the_matrix_and_still_varies(self) -> None:
        self.assertEqual([mn.shards(2644, r)["count"] for r in (3, 4, 5)], ["254", "255", "256"])

    def test_no_mutants_no_shards(self) -> None:
        self.assertEqual(mn.shards(0), {"count": "0", "shards": "[]"})

    def test_caps_at_the_matrix_limit(self) -> None:
        self.assertEqual(mn.shards(9 * 300, 2)["count"], "256")


class TestNewestGraded(unittest.TestCase):
    def fetcher(self, graded: set[str], calls: list[int]):
        def fetch(query: str) -> dict:
            shas = [part.split('"')[0] for part in query.split('object(oid: "')[1:]]
            calls.append(len(shas))
            return {
                f"c{i}": {"status": {"context": {"state": "SUCCESS"}}}
                if sha in graded
                else {"status": None}
                for i, sha in enumerate(shas)
            }

        return fetch

    def test_returns_the_newest_graded_commit(self) -> None:
        shas = [f"{i:040x}" for i in range(250)]
        calls: list[int] = []
        found = mn.newest_graded(shas, self.fetcher({shas[130], shas[200]}, calls))
        self.assertEqual(found, shas[130])
        self.assertEqual(calls, [100, 100])

    def test_none_when_nothing_is_graded(self) -> None:
        calls: list[int] = []
        self.assertIsNone(mn.newest_graded(["a" * 40, "b" * 40], self.fetcher(set(), calls)))

    def test_ignores_a_failed_status(self) -> None:
        def fetch(query: str) -> dict:
            return {"c0": {"status": {"context": {"state": "FAILURE"}}}, "c1": None}

        self.assertIsNone(mn.newest_graded(["a" * 40, "b" * 40], fetch))


class TestShardFiles(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.root = Path(self._tmp.name)

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def shard(self, k: int, complete: bool, outcomes: str | None) -> None:
        d = self.root / f"mutants-nightly-shard-{k}"
        d.mkdir()
        if complete:
            (d / f"complete-{k}").touch()
        if outcomes is not None:
            (d / "outcomes.json").write_text(outcomes)

    def test_names_the_shards_without_a_complete_marker(self) -> None:
        self.shard(0, True, None)
        self.shard(2, False, None)
        self.assertEqual(mn.missing(self.root, 4), [1, 2, 3])

    def test_finds_the_marker_of_a_lone_artifact_extracted_flat(self) -> None:
        (self.root / "complete-0").touch()
        (self.root / "outcomes.json").write_text("{}")
        self.assertEqual(mn.missing(self.root, 1), [])
        self.assertEqual(mn.missing(self.root, 2), [1])

    def test_merges_every_readable_outcomes_file(self) -> None:
        one = {"total_mutants": 3, "caught": 2, "missed": 1, "timeout": 0, "unviable": 0, "outcomes": [{"scenario": "Baseline"}, {"a": 1}]}
        two = {"total_mutants": 2, "caught": 0, "missed": 0, "timeout": 1, "unviable": 1, "outcomes": [{"b": 2}]}
        self.shard(0, True, json.dumps(one))
        self.shard(1, False, json.dumps(two))
        self.shard(2, False, '{"truncated')
        out = self.root / "merged.json"
        totals = mn.merge_outcomes(self.root, out)
        self.assertEqual(
            totals,
            {"total_mutants": 5, "caught": 2, "missed": 1, "timeout": 1, "unviable": 1, "graded": 2},
        )
        self.assertEqual(
            json.loads(out.read_text())["outcomes"], [{"scenario": "Baseline"}, {"a": 1}, {"b": 2}]
        )


class TestCheckpoint(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.out = Path(self._tmp.name)
        self.outcomes = self.out / "outcomes.json"

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def test_restores_the_last_readable_copy_of_a_cut_short_file(self) -> None:
        self.outcomes.write_text('{"caught": 1}')
        mn.checkpoint(self.out)
        self.outcomes.write_text('{"caught": 2')
        mn.checkpoint(self.out)
        self.assertTrue(mn.restore(self.out))
        self.assertEqual(json.loads(self.outcomes.read_text()), {"caught": 1})
        self.assertFalse((self.out / "outcomes.checkpoint.json").exists())

    def test_keeps_a_readable_file_and_drops_the_checkpoint(self) -> None:
        self.outcomes.write_text('{"caught": 1}')
        mn.checkpoint(self.out)
        self.outcomes.write_text('{"caught": 2}')
        self.assertFalse(mn.restore(self.out))
        self.assertEqual(json.loads(self.outcomes.read_text()), {"caught": 2})
        self.assertEqual(sorted(p.name for p in self.out.iterdir()), ["outcomes.json"])

    def test_nothing_to_save_before_cargo_mutants_writes(self) -> None:
        mn.checkpoint(self.out)
        self.assertFalse(mn.restore(self.out))
        self.assertEqual(list(self.out.iterdir()), [])


class TestAlert(unittest.TestCase):
    ok = {"gate": {"result": "success"}, "plan": {"result": "success"}, "mutants": {"result": "success"}, "report": {"result": "success"}}

    def test_quiet_run_files_nothing(self) -> None:
        self.assertEqual(mn.alert_reasons(self.ok, "", "", ""), [])

    def test_failure_and_cancel_alert_at_once(self) -> None:
        results = dict(self.ok, mutants={"result": "failure"}, report={"result": "cancelled"})
        self.assertEqual(
            mn.alert_reasons(results, "", "", ""),
            ["Jobs failed: `mutants`.", "Jobs were cancelled: `report`."],
        )

    def test_lost_shards_alert_only_on_the_second_run_in_a_row(self) -> None:
        self.assertEqual(mn.alert_reasons(self.ok, "3 7", "", ""), [])
        self.assertEqual(mn.alert_reasons(self.ok, "", "4", "u"), [])
        reasons = mn.alert_reasons(self.ok, "3 7", "4", "https://example.test/run")
        self.assertEqual(len(reasons), 1)
        self.assertIn("shards 3, 7 on this run", reasons[0])
        self.assertIn("shards 4 on the previous run (https://example.test/run)", reasons[0])


class TestSurvivors(unittest.TestCase):
    MISSED = [
        "src/wf.rs:10:5: replace == with != in Wf::bind",
        "src/wf.rs:20:9: delete ! in Wf::close",
    ]

    def test_key_drops_the_line_and_column(self) -> None:
        self.assertEqual(mn.survivor_key("src/wf.rs:10:5: replace == with != in Wf::bind"), "src/wf.rs: replace == with != in Wf::bind")

    def test_no_previous_report_reports_nothing_new(self) -> None:
        self.assertEqual(mn.new_survivors(None, self.MISSED), [])

    def test_a_moved_survivor_is_not_new(self) -> None:
        known = ["src/wf.rs: replace == with != in Wf::bind"]
        missed = ["src/wf.rs:14:5: replace == with != in Wf::bind", "src/wf.rs:20:9: delete ! in Wf::close"]
        self.assertEqual(mn.new_survivors(known, missed), ["src/wf.rs:20:9: delete ! in Wf::close"])

    def test_a_second_copy_of_a_known_survivor_is_new(self) -> None:
        known = ["src/wf.rs: delete ! in Wf::close"]
        missed = ["src/wf.rs:20:9: delete ! in Wf::close", "src/wf.rs:30:9: delete ! in Wf::close"]
        self.assertEqual(mn.new_survivors(known, missed), ["src/wf.rs:30:9: delete ! in Wf::close"])

    def test_a_complete_full_run_replaces_the_known_list(self) -> None:
        known = ["src/board.rs: delete ! in gone"]
        self.assertEqual(
            mn.next_known(known, self.MISSED, reset=True),
            ["src/wf.rs: delete ! in Wf::close", "src/wf.rs: replace == with != in Wf::bind"],
        )

    def test_other_runs_add_to_the_known_list(self) -> None:
        known = ["src/board.rs: delete ! in kept", "src/wf.rs: delete ! in Wf::close"]
        self.assertEqual(
            mn.next_known(known, self.MISSED, reset=False),
            ["src/board.rs: delete ! in kept", "src/wf.rs: delete ! in Wf::close", "src/wf.rs: replace == with != in Wf::bind"],
        )

    def test_cli_writes_the_known_list_and_prints_the_new_survivors(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "missed.txt").write_text("\n".join(self.MISSED) + "\n")
            (root / "known.txt").write_text("src/wf.rs: replace == with != in Wf::bind\n")
            out = root / "next.txt"
            buf = io.StringIO()
            with contextlib.redirect_stdout(buf):
                mn.main(["survivors", str(root / "missed.txt"), str(root / "known.txt"), "0", str(out)])
            self.assertEqual(buf.getvalue(), "src/wf.rs:20:9: delete ! in Wf::close\n")
            self.assertEqual(out.read_text().splitlines(), sorted(mn.survivor_key(m) for m in self.MISSED))

    def test_cli_baseline_without_a_known_list(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "missed.txt").write_text("\n".join(self.MISSED) + "\n")
            buf = io.StringIO()
            with contextlib.redirect_stdout(buf):
                mn.main(["survivors", str(root / "missed.txt"), "", "0", str(root / "next.txt")])
            self.assertEqual(buf.getvalue(), "")
            self.assertEqual(len((root / "next.txt").read_text().splitlines()), 2)


if __name__ == "__main__":
    unittest.main()
