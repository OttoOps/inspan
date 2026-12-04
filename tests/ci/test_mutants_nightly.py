from __future__ import annotations

import importlib.util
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

    def test_scheduled_run_narrows_while_a_dispatch_runs(self) -> None:
        self.assertEqual(mn.run_type("schedule", "17 3 * * 0", "", "", "workflow_dispatch")["width"], "35")
        self.assertEqual(mn.run_type("schedule", "17 3 * * *", "", "", "workflow_dispatch")["width"], "20")
        self.assertEqual(mn.run_type("schedule", "17 3 * * 0", "", "", "schedule")["width"], "55")

    def test_dispatch_skips_while_a_scheduled_run_runs(self) -> None:
        self.assertEqual(
            mn.run_type("workflow_dispatch", "", "full", "", "workflow_dispatch schedule"),
            {"run": "false", "reason": mn.SCHEDULED_BUSY},
        )
        self.assertEqual(mn.run_type("workflow_dispatch", "", "full", "", "workflow_dispatch")["run"], "true")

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


if __name__ == "__main__":
    unittest.main()
