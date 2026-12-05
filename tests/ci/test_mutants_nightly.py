from __future__ import annotations

import contextlib
import gzip
import importlib.util
import io
import json
import re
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

SCHEDULED = {"event": "schedule", "displayTitle": "mutants-nightly full, scheduled"}
FIXTURE = Path(__file__).resolve().parent / "fixtures" / "run-47409586213.json.gz"
STOPPED_SHORT = {2, 4, 19, 34, 101, 153, 172, 202}


def run_47409586213() -> tuple[list[str], dict]:
    with gzip.open(FIXTURE, "rt") as f:
        data = json.load(f)
    return [m["name"] for m in data["mutants"]], data["outcomes"]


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

    def test_merges_one_classified_outcome_per_mutant(self) -> None:
        def mutant(name: str, summary: str) -> dict:
            return {"scenario": {"Mutant": {"name": name}}, "summary": summary, "phase_results": []}

        base = {"scenario": "Baseline", "summary": "Success"}
        one = {"total_mutants": 9, "caught": 9, "outcomes": [base, mutant("a", "CaughtMutant"), mutant("b", "Failure")]}
        two = {"outcomes": [mutant("a", "MissedMutant"), mutant("c", "Timeout"), mutant("d", "Unviable")]}
        self.shard(0, True, json.dumps(one))
        d = self.root / "mutants-nightly-shard-finish-0"
        d.mkdir()
        (d / "outcomes.json").write_text(json.dumps({"outcomes": [mutant("b", "MissedMutant")]}))
        self.shard(1, False, json.dumps(two))
        (self.root / "mutants-nightly-shard-4").mkdir()
        (self.root / "mutants-nightly-shard-4" / "outcomes.json").write_text(json.dumps({"outcomes": [mutant("e", "CaughtMutant")]}))
        self.shard(2, False, '{"truncated')
        (self.root / "mutants-nightly-shard-3").mkdir()
        (self.root / "mutants-nightly-shard-3" / "outcomes.json").write_text(json.dumps({"outcomes": [mutant("z", "MissedMutant")]}))
        out, lists = self.root / "merged.json", self.root / "lists"
        totals = mn.merge_outcomes(self.root, out, lists, ["a", "b", "c", "d", "e"], ["b", "e"])
        self.assertEqual(
            totals,
            {"total_mutants": 5, "caught": 2, "missed": 1, "timeout": 1, "unviable": 1, "finished": 1},
        )
        merged = json.loads(out.read_text())
        self.assertEqual(merged["outcomes"][0], base)
        self.assertEqual([mn.mutant_name(o) for o in merged["outcomes"][1:]], ["a", "c", "d", "e", "b"])
        self.assertEqual((lists / "caught.txt").read_text(), "a\ne\n")
        self.assertEqual((lists / "missed.txt").read_text(), "b\n")
        self.assertEqual(mn.graded(self.root), {"a", "b", "c", "d", "e", "z"})

    def test_cli_reads_the_plans_and_finds_examine_re(self) -> None:
        plan = {"shards": [{"mutants": [{"name": "a", "seconds": 1.0}]}]}
        (self.root / "plan.json").write_text(json.dumps(plan))
        self.shard(0, True, json.dumps({"outcomes": [{"scenario": {"Mutant": {"name": "a"}}, "summary": "CaughtMutant"}]}))
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            mn.main(["merge", str(self.root), str(self.root / "m.json"), str(self.root / "l"), str(self.root / "plan.json"), str(self.root / "none.json")])
        self.assertIn("caught=1\n", out.getvalue())
        self.assertIn("finished=0\n", out.getvalue())
        for text, want in (('examine_globs = ["src/a.rs"]\n', ""), ('"examine_re" = ["x"]\n', "yes\n"), ("'examine_re' = ['x']\n", "yes\n")):
            (self.root / "mutants.toml").write_text(text)
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                mn.main(["examine-re", str(self.root / "mutants.toml")])
            self.assertEqual(out.getvalue(), want or "\n")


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

    def test_ungraded_mutants_alert_only_on_the_second_run_in_a_row(self) -> None:
        self.assertEqual(mn.alert_reasons(self.ok, "3", "", ""), [])
        self.assertEqual(mn.alert_reasons(self.ok, "", "4", "u"), [])
        reasons = mn.alert_reasons(self.ok, "3", "2 4 19", "https://example.test/run")
        self.assertEqual(
            reasons,
            [
                "Mutants were left ungraded on two runs in a row: 3 on this run after its finish job, "
                "and some on the previous run (https://example.test/run)."
            ],
        )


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


class TestPackRun47409586213(unittest.TestCase):
    """Run 47409586213 graded 2,674 of 2,684 mutants into 254 round-robin shards."""

    @classmethod
    def setUpClass(cls) -> None:
        cls.names, outcomes = run_47409586213()
        cls.measured = mn.measured_seconds(outcomes["outcomes"])
        cls.costs = mn.estimate(cls.names, cls.measured)
        cls.plan = mn.plan_shards(cls.names, cls.measured)

    def test_reads_every_graded_mutant(self) -> None:
        self.assertEqual(len(self.names), 2684)
        self.assertEqual(len(self.measured), 2674)
        self.assertAlmostEqual(sum(self.measured.values()) / len(self.measured), 245.4, places=1)

    def test_the_old_plan_puts_the_stopped_shards_past_the_80_minute_stop(self) -> None:
        old = mn.round_robin(self.names, 254)
        self.assertEqual(old[2], self.names[2::254])
        planned = [mn.planned(self.costs, shard) for shard in old]
        self.assertGreater(max(planned), mn.STOP_SECONDS)
        self.assertGreater(min(planned[k] for k in STOPPED_SHORT), 75 * 60)
        heaviest = sorted(range(254), key=lambda k: -planned[k])[:8]
        self.assertGreaterEqual(len(set(heaviest) & STOPPED_SHORT), 6)

    def test_packing_plans_the_heaviest_shard_well_inside_the_stop(self) -> None:
        shards = mn.shard_names(self.plan)
        self.assertEqual(sorted(shards), sorted(self.names))
        self.assertEqual(len(self.plan["shards"]), mn.MAX_SHARDS)
        self.assertTrue(self.plan["packed"])
        self.assertEqual(self.plan["unmeasured"], 10)
        old = max(mn.planned(self.costs, shard) for shard in mn.round_robin(self.names, 254))
        same_count = self.plan["round_robin"]
        heaviest = self.plan["heaviest"]
        mean = mn.FIXED_SECONDS + sum(self.costs.values()) / mn.MAX_SHARDS
        self.assertLess(heaviest, mean + 60)
        self.assertLess(heaviest, 55 * 60)
        self.assertGreater(old, 80 * 60)
        self.assertGreater(same_count, 75 * 60)
        self.assertEqual(
            mn.plan_outputs(self.plan)["heaviest"], str(round(heaviest / 60))
        )

    def test_each_shard_keeps_the_listed_order(self) -> None:
        index = {name: i for i, name in enumerate(self.names)}
        for shard in self.plan["shards"]:
            got = [index[m["name"]] for m in shard["mutants"]]
            self.assertEqual(got, sorted(got))


class TestPack(unittest.TestCase):
    def test_longest_first_onto_the_lightest_shard(self) -> None:
        costs = {"a": 5.0, "b": 4.0, "c": 3.0, "d": 3.0, "e": 3.0}
        self.assertEqual(mn.pack(costs, 2), [["a", "d"], ["b", "c", "e"]])

    def test_sizes_the_count_to_the_45_minute_budget(self) -> None:
        room = mn.SHARD_SECONDS - mn.FIXED_SECONDS
        costs = {f"m{i}": room / 4 for i in range(12)}
        packed = mn.pack_to_budget(costs, mn.MAX_SHARDS)
        self.assertEqual(len(packed), 3)
        self.assertLessEqual(mn.heaviest(costs, packed), mn.SHARD_SECONDS)

    def test_adds_a_shard_when_the_lower_bound_does_not_fit(self) -> None:
        room = mn.SHARD_SECONDS - mn.FIXED_SECONDS
        costs = {"a": room * 0.6, "b": room * 0.6, "c": room * 0.6}
        self.assertEqual(len(mn.pack_to_budget(costs, mn.MAX_SHARDS)), 3)

    def test_stops_at_the_cap_and_at_one_mutant_a_shard(self) -> None:
        costs = {f"m{i}": float(mn.SHARD_SECONDS) for i in range(10)}
        self.assertEqual(len(mn.pack_to_budget(costs, 4)), 4)
        self.assertEqual(len(mn.pack_to_budget(costs, 300)), 10)
        self.assertEqual(mn.pack_to_budget({}, 20), [])

    def test_estimates_from_the_same_mutation_elsewhere_then_the_mean(self) -> None:
        measured = {
            "src/a.rs:10:5: replace f -> u8 with 0": 100.0,
            "src/a.rs:12:5: replace f -> u8 with 0": 300.0,
            "src/b.rs:3:1: delete ! in g": 50.0,
        }
        costs = mn.estimate(
            ["src/b.rs:3:1: delete ! in g", "src/a.rs:40:5: replace f -> u8 with 0", "src/c.rs:1:1: delete h"],
            measured,
        )
        self.assertEqual(list(costs.values()), [50.0, 200.0, 150.0])

    def test_without_measurements_deals_round_robin_at_245_seconds(self) -> None:
        names = [f"m{i}" for i in range(100)]
        plan = mn.plan_shards(names, {}, 4)
        self.assertFalse(plan["packed"])
        self.assertIsNone(plan["round_robin"])
        self.assertEqual(mn.UNMEASURED_PER_SHARD, 8)
        self.assertEqual(len(plan["shards"]), 13 + 1)
        self.assertEqual([m["name"] for m in plan["shards"][1]["mutants"]], names[1::14])
        self.assertEqual({m["seconds"] for s in plan["shards"] for m in s["mutants"]}, {245.0})

    def test_without_measurements_todays_sweep_fills_the_matrix(self) -> None:
        names = [f"m{i}" for i in range(2684)]
        self.assertEqual([len(mn.plan_shards(names, {}, r)["shards"]) for r in (3, 4, 5)], [254, 255, 256])


class TestEarlierFullRuns(unittest.TestCase):
    def test_picks_full_runs_that_are_not_drills_or_this_run(self) -> None:
        runs = [
            {"databaseId": 9, "displayTitle": "mutants-nightly full, 55 wide"},
            {"databaseId": 8, "displayTitle": "mutants-nightly diff, 20 wide"},
            {"databaseId": 7, "displayTitle": "mutants-nightly full, drill, 20 wide"},
            {"databaseId": 6, "displayTitle": "mutants-nightly full, scheduled"},
            {"databaseId": 5, "displayTitle": "mutants-nightly diff, scheduled"},
            {"databaseId": 4, "displayTitle": "mutants-nightly"},
            {"databaseId": 3, "displayTitle": "mutants-nightly full, 20 wide"},
        ]
        self.assertEqual(mn.earlier_full_runs(runs, 9), [6, 3])


class TestEscape(unittest.TestCase):
    def test_escapes_only_what_rust_regex_treats_as_meta(self) -> None:
        name = "src/board.rs:40:9: replace <impl std::fmt::Display for T3Unreachable>::fmt -> std::fmt::Result with Ok(Default::default())"
        self.assertEqual(
            mn.name_regex(name),
            r"^src/board\.rs:40:9: replace <impl std::fmt::Display for T3Unreachable>::fmt \-> std::fmt::Result with Ok\(Default::default\(\)\)$",
        )
        self.assertEqual(mn.rust_escape("a||b && !c[0] {x} ^$ #~ ?*+ \\"), r"a\|\|b \&\& !c\[0\] \{x\} \^\$ \#\~ \?\*\+ \\")

    def test_every_real_name_matches_only_itself(self) -> None:
        names, _ = run_47409586213()
        meta = {c for name in names for c in name} & mn.RUST_META
        self.assertGreaterEqual(meta, set("\\.+*()|[]{}&-"))
        for name in names:
            pattern = mn.name_regex(name)
            self.assertNotRegex(pattern, r"\\[<>]")
            self.assertIsNotNone(re.fullmatch(pattern, name), name)
        index: dict[str, list[str]] = {}
        for name in names:
            index.setdefault(name.split(":", 1)[0], []).append(name)
        for name in names:
            pattern = re.compile(mn.name_regex(name))
            self.assertEqual([n for n in index[name.split(":", 1)[0]] if pattern.search(n)], [name])


class TestLeftovers(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.root = Path(self._tmp.name)
        self.plan = {
            "shards": [
                {"mutants": [{"name": "a", "seconds": 100.0}, {"name": "b", "seconds": 200.0}]},
                {"mutants": [{"name": "c", "seconds": 300.0}, {"name": "d", "seconds": 400.0}]},
                {"mutants": [{"name": "e", "seconds": 500.0}]},
            ]
        }

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def shard(self, label: str, names: list[str], text: str | None = None) -> None:
        d = self.root / f"mutants-nightly-shard-{label}"
        d.mkdir()
        outcomes = [{"scenario": "Baseline", "summary": "Success", "phase_results": []}]
        outcomes += [{"scenario": {"Mutant": {"name": n}}, "summary": "CaughtMutant", "phase_results": []} for n in names]
        (d / "outcomes.json").write_text(text if text is not None else json.dumps({"outcomes": outcomes}))

    def test_lists_what_stopped_and_lost_shards_left_in_plan_order(self) -> None:
        self.shard("0", ["a", "b"])
        self.shard("1", ["d"])
        self.assertEqual(mn.ungraded(self.plan, self.root), ["c", "e"])

    def test_an_unclassified_failure_is_not_graded(self) -> None:
        self.shard("0", ["a", "b"])
        self.shard("1", ["c", "d", "e"])
        path = self.root / "mutants-nightly-shard-1" / "outcomes.json"
        data = json.loads(path.read_text())
        data["outcomes"][1]["summary"] = "Failure"
        path.write_text(json.dumps(data))
        self.assertEqual(mn.ungraded(self.plan, self.root), ["c"])

    def test_a_cut_short_outcomes_file_grades_nothing(self) -> None:
        self.shard("0", ["a", "b"])
        self.shard("1", [], '{"outcomes": [')
        self.assertEqual(mn.ungraded(self.plan, self.root), ["c", "d", "e"])

    def test_finish_shards_count_as_graded(self) -> None:
        self.shard("0", ["a"])
        self.shard("finish-0", ["b", "c", "d", "e"])
        self.assertEqual(mn.ungraded(self.plan, self.root), [])

    def test_packs_the_leftovers_with_their_planned_times_up_to_the_width(self) -> None:
        self.shard("0", ["a"])
        finish = mn.leftovers(self.plan, self.root, 20)
        self.assertEqual(mn.shard_names(finish), ["b", "c", "d", "e"])
        self.assertEqual(len(finish["shards"]), 1)
        self.assertEqual(finish["heaviest"], mn.FIXED_SECONDS + 1400.0)
        big = {"shards": [{"mutants": [{"name": f"m{i}", "seconds": 2000.0} for i in range(30)]}]}
        self.assertEqual(len(mn.leftovers(big, self.root, 20)["shards"]), 20)

    def test_nothing_left_plans_no_finish_shard(self) -> None:
        self.shard("0", ["a", "b"])
        self.shard("1", ["c", "d"])
        self.shard("2", ["e"])
        self.assertEqual(
            mn.plan_outputs(mn.leftovers(self.plan, self.root, 20)),
            {"count": "0", "shards": "[]", "mutants": "0", "packed": "true", "heaviest": "0", "round_robin": "", "unmeasured": "0"},
        )


class TestPlanCli(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self._tmp.name)

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def run_cli(self, *argv: str) -> str:
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            mn.main(list(argv))
        return out.getvalue()

    def test_plans_from_an_earlier_run_then_lists_a_shards_regexes(self) -> None:
        names = ["src/a.rs:1:1: replace || with && in f", "src/a.rs:2:1: delete ! in g", "src/b.rs:3:1: replace f -> u8 with 0"]
        (self.dir / "mutants.json").write_text(json.dumps([{"name": n} for n in names]))
        earlier = {"outcomes": [{"scenario": {"Mutant": {"name": names[0]}}, "phase_results": [{"duration": 2500.0}]}]}
        (self.dir / "earlier.json").write_text(json.dumps(earlier))
        plan_path = str(self.dir / "shards.json")
        out = self.run_cli("plan", str(self.dir / "mutants.json"), plan_path, "7", str(self.dir / "earlier.json"))
        self.assertIn("count=3\n", out)
        self.assertIn("packed=true\n", out)
        self.assertIn("unmeasured=2\n", out)
        self.assertEqual(self.run_cli("timed", str(self.dir / "earlier.json")), "1\n")
        self.assertEqual(self.run_cli("timed", str(self.dir / "none.json")), "0\n")
        self.assertIn(f"heaviest={round((mn.FIXED_SECONDS + 2500) / 60)}\n", out)
        regexes = self.run_cli("regexes", plan_path, "0").splitlines()
        self.assertEqual(regexes, [r"^src/a\.rs:1:1: replace \|\| with \&\& in f$"])
        self.assertEqual(self.run_cli("ungraded", plan_path, str(self.dir / "none")).splitlines(), names)

    def test_plans_round_robin_without_an_earlier_run(self) -> None:
        (self.dir / "mutants.json").write_text(json.dumps([{"name": f"m{i}"} for i in range(20)]))
        out = self.run_cli("plan", str(self.dir / "mutants.json"), str(self.dir / "shards.json"), "0", "")
        self.assertIn("count=3\n", out)
        self.assertIn("packed=false\n", out)
        self.assertIn("round_robin=\n", out)


class TestSelectionGuard(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self._tmp.name)
        plan = {"shards": [{"mutants": [{"name": "a", "seconds": 1.0}, {"name": "b", "seconds": 1.0}]}]}
        (self.dir / "plan.json").write_text(json.dumps(plan))

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def check(self, selected: list[str]) -> tuple[int, str]:
        (self.dir / "selected.json").write_text(json.dumps([{"name": n} for n in selected]))
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            code = mn.main(["check-selection", str(self.dir / "plan.json"), "0", str(self.dir / "selected.json"), "finish-0"])
        return code, out.getvalue()

    def test_passes_when_cargo_mutants_lists_exactly_the_shard(self) -> None:
        self.assertEqual(self.check(["b", "a"]), (0, "Shard finish-0's cargo-mutants lists exactly its 2 planned mutants.\n"))

    def test_fails_naming_each_mutant_outside_the_list(self) -> None:
        field = "src/board.rs:120:9: delete field kind from struct Card expression"
        code, out = self.check(["a", field, "b", "src/wf.rs:3:1: delete field x from struct Y expression"])
        self.assertEqual(code, 1)
        self.assertIn("::error::Shard finish-0 would grade 2 mutants outside its list of 2", out)
        self.assertIn(field, out)
        self.assertIn("src/wf.rs:3:1: delete field x from struct Y expression", out)

    def test_warns_about_a_planned_mutant_it_does_not_list(self) -> None:
        code, out = self.check(["a"])
        self.assertEqual(code, 0)
        self.assertIn("::warning::Shard finish-0's cargo-mutants does not list b", out)

    def test_selection_gaps_keep_the_listed_order(self) -> None:
        self.assertEqual(mn.selection_gaps(["a", "b", "c"], ["z", "a", "y"]), (["z", "y"], ["b", "c"]))
