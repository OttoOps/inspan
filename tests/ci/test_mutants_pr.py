from __future__ import annotations

import contextlib
import importlib.util
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[2] / ".github" / "scripts" / "mutants_pr.py"
spec = importlib.util.spec_from_file_location("mutants_pr", SCRIPT)
assert spec is not None and spec.loader is not None
mp = importlib.util.module_from_spec(spec)
sys.modules["mutants_pr"] = mp
spec.loader.exec_module(mp)

DIFF = """diff --git a/src/wf.rs b/src/wf.rs
index 1111111..2222222 100644
--- a/src/wf.rs
+++ b/src/wf.rs
@@ -10,3 +10,4 @@ impl Wf {
 fn bind(&self) -> bool {
-    self.a == self.b
+    let same = self.a == self.b;
+    same && self.c
 }
@@ -40,2 +41,2 @@ fn close() {
---- old dashes
++++ new pluses
 }
diff --git a/src/gone.rs b/src/gone.rs
deleted file mode 100644
--- a/src/gone.rs
+++ /dev/null
@@ -1 +0,0 @@
-fn gone() {}
diff --git a/src/new.rs b/src/new.rs
new file mode 100644
--- /dev/null
+++ b/src/new.rs
@@ -0,0 +1,2 @@
+fn new() {}
+fn other() {}
\\ No newline at end of file
"""

META = {
    "pr": 7,
    "head": "a" * 40,
    "base": "b" * 40,
    "shards": 3,
    "lost": [],
    "skipped": None,
    "caught": 5,
    "missed": 3,
    "timeout": 1,
    "unviable": 2,
}

MISSED = """src/wf.rs:11:15: replace == with != in Wf::bind
src/wf.rs:12:10: replace && with || in Wf::bind
src/wf.rs:10:1: replace Wf::bind -> bool with true
"""


def render(meta: dict = META, missed: str = MISSED, pr_head: str = "a" * 40) -> str:
    return mp.render(
        meta,
        mp.parse_mutants(missed),
        mp.added_lines(DIFF),
        repo="OttoOps/inspan",
        run_id=42,
        run_url="https://github.com/OttoOps/inspan/actions/runs/42",
        created="2026-12-04T05:00:00Z",
        pr_head=pr_head,
    )


class TestAddedLines(unittest.TestCase):
    def test_counts_new_file_lines_through_hunks(self) -> None:
        added = mp.added_lines(DIFF)
        self.assertEqual(added["src/wf.rs"], {11, 12, 41})
        self.assertEqual(added["src/new.rs"], {1, 2})
        self.assertNotIn("src/gone.rs", added)

    def test_unicode_line_separators_stay_inside_their_line(self) -> None:
        diff = "diff --git a/src/x.rs b/src/x.rs\n--- a/src/x.rs\n+++ b/src/x.rs\n@@ -1,0 +1,2 @@\n+// a\u2028+++ b/other\n+fn x() {}\n"
        self.assertEqual(mp.added_lines(diff), {"src/x.rs": {1, 2}})

    def test_cli_keeps_a_carriage_return_inside_its_line(self) -> None:
        diff = "diff --git a/src/x.rs b/src/x.rs\n--- a/src/x.rs\n+++ b/src/x.rs\n@@ -1,0 +1,2 @@\n+// a\r b\n+fn x() {}\n"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "pr.diff").write_bytes(diff.encode())
            (root / "meta.json").write_text(json.dumps(META))
            (root / "missed.txt").write_text("src/x.rs:2:1: replace x with y\n")
            args = [
                "comment", "--meta", str(root / "meta.json"), "--missed", str(root / "missed.txt"),
                "--diff", str(root / "pr.diff"), "--existing", str(root / "none.md"), "--repo", "OttoOps/inspan",
                "--run-id", "1", "--run-url", "https://example.test/1", "--created", "2026-12-04T05:00:00Z",
                "--out", str(root / "body.md"),
            ]
            with contextlib.redirect_stdout(io.StringIO()):
                mp.main(args)
            self.assertIn("**1 mutant survived in lines this PR adds:**", (root / "body.md").read_text())

    def test_body_lines_that_look_like_headers_stay_body_lines(self) -> None:
        self.assertIn(41, mp.added_lines(DIFF)["src/wf.rs"])


class TestRender(unittest.TestCase):
    def test_lists_only_survivors_in_added_lines(self) -> None:
        body = render()
        self.assertIn("**2 mutants survived in lines this PR adds:**", body)
        self.assertIn("[`src/wf.rs:11`](https://github.com/OttoOps/inspan/blob/" + "a" * 40 + "/src/wf.rs#L11): `replace == with != in Wf::bind`", body)
        self.assertIn("`replace && with || in Wf::bind`", body)
        self.assertNotIn("with true", body)
        self.assertIn("1 other survivor sits on lines this PR did not add", body)
        self.assertIn("5 caught, 3 missed, 1 timeout, 2 unviable", body)

    def test_marker_comes_first_and_carries_the_run(self) -> None:
        first = render().splitlines()[0]
        self.assertTrue(first.startswith(mp.MARKER))
        self.assertEqual(mp.marker_state(render()), {"created": "2026-12-04T05:00:00Z", "run": 42, "head": "a" * 40})

    def test_no_survivor_in_added_lines(self) -> None:
        body = render(missed="src/wf.rs:10:1: replace Wf::bind -> bool with true\n")
        self.assertIn("No mutant survived in the lines this PR adds.", body)

    def test_lost_shards_mark_the_counts_partial(self) -> None:
        body = render({**META, "lost": [0, 2]}, missed="")
        self.assertIn("**2 of 3 shards did not finish** (shards 0, 2)", body)
        self.assertNotIn("No mutant survived", body)

    def test_skipped_run(self) -> None:
        body = render({**META, "skipped": "The changed lines hold no mutants."}, missed="")
        self.assertIn("did not grade `aaaaaaa`: The changed lines hold no mutants.", body)
        self.assertNotIn("caught", body)

    def test_says_when_the_head_moved_on(self) -> None:
        self.assertIn("This PR's head is now `ccccccc`", render(pr_head="c" * 40))
        self.assertNotIn("head is now", render())

    def test_backticks_in_a_mutation_stay_in_one_code_span(self) -> None:
        self.assertEqual(mp.code("replace `x` with y"), "``replace `x` with y``")
        self.assertEqual(mp.code("`x`"), "`` `x` ``")

    def test_caps_the_list(self) -> None:
        missed = "".join(f"src/new.rs:1:{i}: replace a{i} with b\n" for i in range(1, 106))
        body = render(missed=missed)
        self.assertIn("**105 mutants survived", body)
        self.assertIn("- and 5 more, listed in the run summary.", body)

    def test_long_mutations_stay_inside_the_comment_limit(self) -> None:
        missed = "".join(f"src/new.rs:1:{i}: replace {'x' * 700} {i} with b\n" for i in range(1, 101))
        body = render(missed=missed)
        self.assertLess(len(body), 65_536)
        self.assertRegex(body, r"- and \d+ more, listed in the run summary.")


class TestOrdering(unittest.TestCase):
    A, B, C = "a" * 40, "b" * 40, "c" * 40

    def shown(self, head: str, created: str = "2026-12-04T05:00:00Z", run: int = 42) -> str:
        return render({**META, "head": head}).replace('"created":"2026-12-04T05:00:00Z","run":42', f'"created":"{created}","run":{run}')

    def test_no_or_unreadable_comment_never_supersedes(self) -> None:
        self.assertFalse(mp.superseded("", "2026-12-04T05:00:00Z", 1, self.A, self.A, False))
        self.assertFalse(mp.superseded(mp.MARKER + "{not json -->\n", "2026-12-04T05:00:00Z", 1, self.A, self.A, False))

    def test_the_current_head_replaces_an_older_head_whatever_the_times(self) -> None:
        self.assertFalse(mp.superseded(self.shown(self.A, "2026-12-04T09:00:00Z"), "2026-12-04T05:00:00Z", 1, self.B, self.B, False))

    def test_an_older_run_of_the_current_head_does_not_replace_a_newer_one(self) -> None:
        existing = self.shown(self.B, "2026-12-04T05:00:00Z", 42)
        self.assertTrue(mp.superseded(existing, "2026-12-04T04:00:00Z", 41, self.B, self.B, False))
        self.assertTrue(mp.superseded(existing, "2026-12-04T05:00:00Z", 41, self.B, self.B, False))
        self.assertFalse(mp.superseded(existing, "2026-12-04T05:00:00Z", 43, self.B, self.B, False))

    def test_an_old_head_never_replaces_the_current_head_even_dispatched_later(self) -> None:
        self.assertTrue(mp.superseded(self.shown(self.B), "2026-12-04T09:00:00Z", 99, self.A, self.B, False))

    def test_between_stale_heads_ancestry_then_time_decides(self) -> None:
        existing = self.shown(self.B, "2026-12-04T05:00:00Z")
        self.assertTrue(mp.superseded(existing, "2026-12-04T09:00:00Z", 99, self.A, self.C, True))
        self.assertFalse(mp.superseded(existing, "2026-12-04T09:00:00Z", 99, self.A, self.C, False))
        self.assertTrue(mp.superseded(existing, "2026-12-04T04:00:00Z", 1, self.A, self.C, False))

    def test_shown_head_reads_the_marker(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "existing.md"
            path.write_text(self.shown(self.B))
            with contextlib.redirect_stdout(io.StringIO()) as out:
                mp.main(["shown-head", str(path)])
            self.assertEqual(out.getvalue(), self.B + "\n")


class TestCli(unittest.TestCase):
    def test_writes_the_body_unless_superseded(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "meta.json").write_text(json.dumps(META))
            (root / "missed.txt").write_text(MISSED)
            (root / "pr.diff").write_text(DIFF)
            args = [
                "comment", "--meta", str(root / "meta.json"), "--missed", str(root / "missed.txt"),
                "--diff", str(root / "pr.diff"), "--existing", str(root / "existing.md"),
                "--repo", "OttoOps/inspan", "--run-id", "42", "--run-url", "https://example.test/42",
                "--created", "2026-12-04T05:00:00Z", "--out", str(root / "body.md"),
            ]
            with contextlib.redirect_stdout(io.StringIO()) as out:
                self.assertEqual(mp.main(args), 0)
            self.assertEqual(out.getvalue(), "post\n")
            body = (root / "body.md").read_text()
            self.assertIn("survived in lines this PR adds", body)
            (root / "existing.md").write_text(body.replace("05:00:00Z", "06:00:00Z"))
            (root / "body.md").unlink()
            with contextlib.redirect_stdout(io.StringIO()) as out:
                self.assertEqual(mp.main(args), 0)
            self.assertEqual(out.getvalue(), "superseded\n")
            self.assertFalse((root / "body.md").exists())


if __name__ == "__main__":
    unittest.main()
