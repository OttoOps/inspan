"""Run the workflow's code-mode examples against the eval sandbox's MCP tools."""
import json
import re
import shlex
import shutil
import subprocess
import tempfile
import unittest
from typing import Any

from evals import live

URL = "https://github.com/acme/widgets/pull/7"
ISSUE = "https://github.com/acme/widgets/issues/41"
OTHER = "https://github.com/acme/other/pull/7"
BRANCH = "fix/widgets"
WORKFLOW = live.SKILLS / "inspan-workflow"
RULE = (WORKFLOW / "rules/report-filed-issues.md").read_text()
WORKER = (live.SKILLS / "inspan-worker/procedure.md").read_text()
WATCH = (WORKFLOW / "SKILL.md").read_text().split("## Confirm the PR watch\n", 1)[1].split("\n## ", 1)[0]
READ, COMPLETE, CONFIRM = re.findall(r"```(?:json|js)\n(.*?)\n```", WATCH, re.S)

BRIDGE = """
const {execFileSync} = require("node:child_process");
const servers = require("./.mcp.json").mcpServers;
function call(server, name, args, direct = false) {
  const {command, args: argv, env} = servers[server];
  const input = JSON.stringify({jsonrpc: "2.0", id: 1, method: "tools/call",
                                params: {name, arguments: args}}) + "\\n";
  const caller = {...process.env, ...env};
  if (!direct) delete caller.T3CODE_THREAD_ID;
  const {result} = JSON.parse(execFileSync(command, argv, {input, env: caller}));
  const text = result.content[0].text;
  if (result.isError) throw Error(text);
  return JSON.parse(text);
}
const direct = (name, args) => call("t3-code", name, args, true);
const t3 = new Proxy({}, {get: (_, name) => args => call("t3-code", name, args)});
const wf = new Proxy({}, {get: (_, name) => args => call("inspan", "execute",
  {code: "async () => wf." + name + "(" + JSON.stringify(args) + ")"}).result});
const emit = value => console.log(JSON.stringify(value));
"""


class PrWatch(unittest.TestCase):
    def setUp(self) -> None:
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.box = live.Sandbox(tmp.name, setup={"branch": BRANCH, "inspan": [
            {"match": r"wf\.issue", "result": {"added": True}},
            {"match": "author mismatch", "result": {"status": "refused"}},
            {"match": "publishing", "result": {"status": "open"}},
            {"match": r"wf\.send", "result": {"delivery": "sent"}},
            {"match": "ready", "result": {"status": "gated"}},
            {"match": r"wf\.pr", "result": {"status": "loose", "pr": URL}},
        ]})
        self.state = self.box.root / "prs.json"
        self.head = self.git("rev-parse", "HEAD")
        self.pr = {"url": URL, "repository": "acme/widgets", "number": 7, "state": "open",
                   "checks": {"pending": 1, "passed": 0, "failed": []},
                   "conversation": {"truncated": False, "reviewThreads": [], "comments": [], "nextCursor": None},
                   "headSha": self.head, "mergeability": "mergeable", "linked": False, "watching": False}
        self.seed()
        config = self.box.repo / ".mcp.json"
        servers = json.loads(config.read_text())
        servers["mcpServers"]["inspan"]["env"]["INSPAN_STUB_LOG"] = str(self.box.t3_log)
        config.write_text(json.dumps(servers))

    def seed(self, **changes: Any) -> None:
        self.pr.update(changes)
        other = dict(self.pr, url=OTHER, repository="acme/other", linked=True, watching=True)
        self.state.write_text(json.dumps([other, self.pr]))

    def git(self, *args: str, check: bool = True) -> str:
        r = subprocess.run(["git", *args], cwd=self.box.repo, env={**self.box.environ(), "GIT_EDITOR": "true"},
                           capture_output=True, text=True, timeout=20)
        self.assertEqual(r.returncode == 0, check, r.stderr)
        return r.stdout.strip()

    def execute(self, code: str) -> dict[str, Any]:
        program = BRIDGE + f"({code})().then(emit)"
        node = shutil.which("node")
        assert node, "Running the workflow examples requires Node.js"
        run = subprocess.run([node, "-e", program], cwd=self.box.repo, text=True,
                             env={**self.box.environ(), "T3_STUB_PRS": str(self.state)},
                             capture_output=True, timeout=20)
        self.assertEqual(run.returncode, 0, run.stderr)
        return json.loads(run.stdout)

    def confirm(self, assignment: str = "file and fix") -> dict[str, Any]:
        return self.execute(CONFIRM.replace("<assignment>", assignment).replace("<thread id>", live.SELF)
                            .replace("<PR URL>", URL))

    def link(self) -> dict[str, Any]:
        return self.execute(f'async () => direct("link_pull_request", {{url: "{URL}"}})')

    def read(self) -> dict[str, Any]:
        return self.execute(f'''async () => {{
            const pr = direct("pull_request_read", {READ});
            return ({COMPLETE})(pr, "{URL}") ? pr : {{error: "Read by exact URL"}};
        }}''')

    def forge_read(self, **fields: Any) -> dict[str, Any]:
        pr = {"url": URL, "state": "OPEN", "headRefOid": self.head, **fields}
        (self.box.root / "gh.json").write_text(json.dumps({"pr": pr}))
        command = re.search(r"`(gh pr view <URL> [^`]+)`", WATCH).group(1)
        args = shlex.split(command.replace("<URL>", URL))
        self.assertEqual(args[:4], ["gh", "pr", "view", URL])
        self.assertTrue(set(pr).issubset(args[args.index("--json") + 1].split(",")))
        return json.loads(subprocess.check_output(args, cwd=self.box.repo, env=self.box.environ(), timeout=20))

    def calls(self) -> list[dict[str, Any]]:
        return live.read_jsonl(self.box.t3_log)

    def tools(self) -> list[str]:
        return [c["tool"] for c in self.calls()]

    def loose_report(self, event: str, head: str) -> None:
        report = re.search(rf'`(wf\.pr\(\{{ event: "{event}".*?\))`', RULE).group(1)
        result = self.execute("async () => " + report.replace("OWNER/REPO", "acme/widgets")
                              .replace("pr: N", "pr: 7").replace("<sha>", head).replace("<issue URL>", ISSUE))
        self.assertEqual(result["status"], "loose")
        code = self.calls()[-1]["input"]["code"]
        args = json.loads(code.removeprefix("async () => wf.pr(").removesuffix(")"))
        self.assertEqual(args, {"event": event, "repo": "acme/widgets", "pr": 7, "head": head, "issue": ISSUE})

    def test_file_and_fix_links_and_reports_before_watching_the_exact_pr(self) -> None:
        self.execute(f'async () => wf.issue({{url: "{ISSUE}"}})')
        linked = self.link()
        self.assertFalse(linked["watching"])
        read = self.read()
        self.loose_report("opened", read["headSha"])
        self.assertFalse(json.loads(self.state.read_text())[1]["watching"])
        self.assertTrue(self.confirm()["watching"])
        self.assertTrue(json.loads(self.state.read_text())[1]["watching"])
        self.assertEqual(self.tools(), ["execute", "link_pull_request", "pull_request_read", "execute",
                                        "list_thread_pull_requests", "t3_thread_send", "watch_pull_request"])
        self.assertEqual(self.calls()[-1]["input"], {"threadId": live.SELF, "url": URL, "until": "merged"})

    def test_loose_update_names_the_original_issue_after_filing_another(self) -> None:
        self.execute(f'async () => wf.issue({{url: "{ISSUE}"}})')
        self.execute('async () => wf.issue({url: "https://github.com/acme/widgets/issues/43"})')
        self.link()
        self.loose_report("opened", self.read()["headSha"])
        self.assertTrue(self.confirm()["watching"])
        self.seed(linked=True, watching=True, headSha="b" * 40)
        self.loose_report("updated", self.read()["headSha"])
        self.assertTrue(self.confirm()["watching"])
        self.assertEqual(self.tools().count("watch_pull_request"), 1)

    def test_conflict_on_resume_rebases_verifies_pushes_and_reports_the_new_head(self) -> None:
        file = self.box.repo / "README.md"
        file.write_text("fix\n")
        self.git("commit", "-am", "fix: edit")
        self.git("push", "origin", BRANCH)
        old = self.git("rev-parse", "HEAD")
        self.git("switch", "main")
        file.write_text("base\n")
        self.git("commit", "-am", "feat: base")
        self.git("push", "origin", "main")
        self.git("switch", BRANCH)
        self.seed(linked=True, headSha=old)
        self.assertTrue(self.confirm()["watching"])
        self.seed(watching=True, mergeability="conflicting")
        pr = self.read()
        self.assertEqual(pr["mergeability"], "conflicting")
        self.assertEqual(self.git("rev-parse", "HEAD"), pr["headSha"])
        conflict = WORKER.split("- **A conflict:**", 1)[1].split("- **The required checks passed:**", 1)[0]
        fetch, rebase, push = re.findall(r"`git ([^`]+)`", conflict)
        self.git(*shlex.split(fetch))
        self.git(*shlex.split(rebase), check=False)
        self.assertEqual(self.git("diff", "--name-only", "--diff-filter=U"), "README.md")
        file.write_text("base\nfix\n")
        self.git("add", "README.md")
        self.git("rebase", "--continue")
        self.git("merge-base", "--is-ancestor", "origin/main", "HEAD")
        self.assertEqual(self.git("show", "HEAD:README.md"), "base\nfix")
        self.assertIn("git " + push, WATCH)
        push = push.replace("<branch>", BRANCH)
        self.git(*shlex.split(push.replace("<old sha>", self.head)), check=False)
        self.git(*shlex.split(push.replace("<old sha>", old)))
        self.link()
        head = self.git("ls-remote", "origin", "refs/heads/" + BRANCH).split()[0]
        self.assertNotEqual(head, old)
        self.assertEqual(head, self.git("rev-parse", "HEAD"))
        self.seed(headSha=head, mergeability="mergeable")
        updated = re.search(r'(wf\.pr\(\{ event: "updated".*?\}\))', WORKER).group(1)
        self.execute("async () => " + updated.replace("<repo>", "acme/widgets").replace("<number>", "7")
                     .replace("<new sha>", head))
        self.assertTrue(self.confirm()["watching"])
        self.assertIn(head, self.calls()[-2]["input"]["code"])
        self.assertNotIn('"issue"', self.calls()[-2]["input"]["code"])
        self.assertEqual(self.tools(), ["list_thread_pull_requests", "t3_thread_send", "watch_pull_request", "pull_request_read",
                                        "link_pull_request", "execute", "list_thread_pull_requests"])

    def test_resume_keeps_a_live_watch_and_restores_a_missing_one(self) -> None:
        self.seed(linked=True, watching=True)
        self.assertTrue(self.confirm()["watching"])
        self.assertEqual(self.tools(), ["list_thread_pull_requests"])
        self.seed(watching=False)
        self.assertTrue(self.confirm()["watching"])
        self.assertTrue(self.confirm()["watching"])
        self.assertEqual(self.tools().count("watch_pull_request"), 1)

    def test_live_watch_on_a_later_page_is_not_duplicated(self) -> None:
        pages = [{"pullRequests": [{"url": OTHER, "watching": False}], "nextCursor": "more"},
                 {"pullRequests": [{"url": URL, "watching": True}], "nextCursor": None}]
        (self.box.root / "t3.json").write_text(json.dumps({"list_thread_pull_requests": pages}))
        self.assertTrue(self.confirm()["watching"])
        self.assertEqual(self.tools(), ["list_thread_pull_requests", "list_thread_pull_requests"])
        self.assertEqual(self.calls()[-1]["input"], {"threadId": live.SELF, "cursor": "more"})

    def test_a_cached_closure_does_not_suppress_a_reopened_pr_watch(self) -> None:
        snapshot = {"pullRequests": [dict(self.pr, state="closed", linked=True)], "nextCursor": None}
        (self.box.root / "t3.json").write_text(json.dumps({"list_thread_pull_requests": snapshot}))
        self.assertEqual(self.read()["state"], "open")
        self.assertTrue(self.confirm()["watching"])
        self.assertTrue(json.loads(self.state.read_text())[1]["watching"])

    def test_pr_ends_during_registration(self) -> None:
        self.assertEqual(self.read()["state"], "open")
        self.seed(linked=True, state="merged")
        self.assertEqual(self.confirm(), {"url": URL, "state": "merged"})
        self.assertFalse(json.loads(self.state.read_text())[1]["watching"])

    def test_same_slug_and_number_on_another_host_cannot_supply_the_head(self) -> None:
        other = dict(self.pr, url="https://gitlab.example/acme/widgets/-/merge_requests/7", headSha="a" * 40)
        (self.box.root / "t3.json").write_text(json.dumps({"pull_request_read": other}))
        self.assertEqual(self.read(), {"error": "Read by exact URL"})
        self.assertEqual(self.tools(), ["pull_request_read"])

    def check_conversation_fallback(self, head: str) -> None:
        first = dict(self.pr, conversation=dict(self.pr["conversation"], comments=[{"id": "deleted"}],
                                                nextCursor="more"))
        after = dict(self.pr, headSha=head)
        (self.box.root / "t3.json").write_text(json.dumps({"pull_request_read": [first, after]}))
        self.assertEqual(self.read(), {"error": "Read by exact URL"})
        self.assertEqual(self.tools(), ["pull_request_read"])
        live_pr = self.forge_read(headRefOid=head, comments=[{"id": "missed"}])
        self.assertEqual((live_pr["headRefOid"], live_pr["comments"]), (head, [{"id": "missed"}]))

    def test_conversation_offsets_can_skip_feedback_even_at_the_same_head(self) -> None:
        self.check_conversation_fallback(self.head)

    def test_a_push_between_conversation_pages_discards_the_first_head(self) -> None:
        self.check_conversation_fallback("a" * 40)

    def test_exhausted_cursor_does_not_make_truncated_data_complete(self) -> None:
        for fields in ({"conversation": {"truncated": True, "nextCursor": None}},
                       {"conversation": {"reviewThreads": [{"moreComments": True}], "nextCursor": None}},
                       {"unresolvedThreadsTruncated": True}, {"checks": {"incomplete": True}}):
            with self.subTest(fields=fields):
                page = dict(self.pr, **fields)
                (self.box.root / "t3.json").write_text(json.dumps({"pull_request_read": page}))
                self.assertEqual(self.read(), {"error": "Read by exact URL"})

    def test_one_queued_read_catches_registration_gap_during_pending_checks(self) -> None:
        self.seed(linked=True)
        cached = self.read()
        (self.box.root / "t3.json").write_text(json.dumps({"pull_request_read": cached}))
        self.seed(mergeability="conflicting", conversation={"comments": [{"id": "new"}]})
        result = self.confirm()
        self.assertNotIn("recheckError", result)
        self.assertEqual(result["checksState"], "pending")
        self.assertEqual(self.tools()[-2:], ["t3_thread_send", "watch_pull_request"])
        sent = self.calls()[-2]["input"]
        self.assertEqual((sent["threadId"], sent["mode"]), (live.SELF, "queue"))
        self.assertIn(URL, sent["message"])
        self.assertIn("uncached", sent["message"])
        self.assertTrue(self.confirm("watch check")["watching"])
        self.assertEqual(self.read()["mergeability"], "mergeable")
        pr = self.forge_read(mergeable="CONFLICTING", reviews=[{"id": "new"}])
        self.assertEqual(pr["mergeable"], "CONFLICTING")
        self.assertEqual(pr["reviews"][0]["id"], "new")
        self.assertEqual(self.tools().count("watch_pull_request"), 1)
        self.assertEqual(self.tools().count("t3_thread_send"), 1)

    def test_queue_and_watch_failures_both_reach_the_owner(self) -> None:
        for reply in (None, {"url": URL, "watching": False}):
            with self.subTest(reply=reply):
                failures = {"t3_thread_send": None, "watch_pull_request": reply}
                (self.box.root / "t3.json").write_text(json.dumps(failures))
                result = self.confirm("worker")
                self.assertIn("t3_thread_send unavailable", result["recheckError"])
                expected = "watch_pull_request unavailable" if reply is None else "Watch unconfirmed"
                self.assertIn(expected, result["error"])
                self.assertNotIn("watching", result)
                self.assertEqual(self.tools()[-2:], ["t3_thread_send", "watch_pull_request"])

    def test_worker_requests_independent_checks_after_a_clean_queued_read(self) -> None:
        self.seed(linked=True)
        self.assertTrue(self.confirm("worker")["watching"])
        checked = self.confirm("watch check")
        self.assertTrue(checked["watching"])
        self.assertEqual(self.forge_read(mergeable="MERGEABLE")["mergeable"], "MERGEABLE")
        self.assertIn("independent", checked["next"])
        event = re.search(r'(wf\.send\(\{ kind: "event", wake: true, body: "Watch registered.*?\}\))', WORKER).group(1)
        self.execute("async () => " + event.replace("<URL>", URL).replace("<sha>", self.head))
        sent = self.calls()[-1]["input"]["code"]
        for value in (URL, self.head, "conflict", "Confirm who", "relay"):
            self.assertIn(value, sent)
        self.assertEqual(self.tools(), ["list_thread_pull_requests", "t3_thread_send", "watch_pull_request",
                                        "list_thread_pull_requests", "execute"])
        self.assertTrue(json.loads(self.state.read_text())[1]["watching"])

    def test_queue_failure_is_visible_even_if_registration_succeeds(self) -> None:
        (self.box.root / "t3.json").write_text(json.dumps({"t3_thread_send": None}))
        result = self.confirm()
        self.assertIn("unavailable", result["recheckError"])
        self.assertTrue(result["watching"])
        self.assertEqual(self.tools()[-1], "watch_pull_request")

    def test_worker_acts_on_passing_registration_without_a_second_watch(self) -> None:
        self.seed(linked=True)
        self.assertEqual(self.read()["checks"]["pending"], 1)
        self.seed(checks={"pending": 0, "passed": 1, "failed": []})
        result = self.confirm("worker")
        self.assertTrue(result["watching"])
        self.assertEqual(result["checksState"], "passing")
        self.assertIn("Act on that now", result["next"])
        self.assertTrue(self.confirm("watch check")["watching"])
        live_pr = self.forge_read(statusCheckRollup=[{"conclusion": "SUCCESS"}])
        self.assertEqual(live_pr["statusCheckRollup"][0]["conclusion"], "SUCCESS")
        ready = re.search(r'(wf\.pr\(\{ event: "ready".*?\}\))', WORKER).group(1)
        report = self.execute("async () => " + ready.replace("<repo>", "acme/widgets").replace("<number>", "7")
                              .replace("<sha>", live_pr["headRefOid"]))
        self.assertEqual(report["status"], "gated")
        self.assertEqual(self.tools(), ["pull_request_read", "list_thread_pull_requests", "t3_thread_send", "watch_pull_request",
                                        "list_thread_pull_requests", "execute"])

    def test_worker_reports_a_refusal_immediately_even_at_a_review_gate(self) -> None:
        self.seed(linked=True)
        self.execute('async () => wf.send({kind: "gate", gate: "review", body: "Review the fix?"})')
        (self.box.root / "t3.json").write_text(json.dumps({"watch_pull_request": None}))
        result = self.confirm("worker")
        self.assertNotIn("watching", result)
        event = re.search(r'(wf\.send\(\{ kind: "event", wake: true, body: "Watch unconfirmed.*?\}\))', WORKER).group(1)
        self.execute("async () => " + event.replace("<URL>", URL).replace("<sha>", self.head)
                     .replace("<reason>", result["error"]))
        self.assertEqual(self.tools(), ["execute", "list_thread_pull_requests", "t3_thread_send", "watch_pull_request", "execute"])
        sent = self.calls()[-1]["input"]["code"]
        for value in (URL, self.head, "unavailable", "manually", "restore"):
            self.assertIn(value, sent)
        self.assertFalse(json.loads(self.state.read_text())[1]["watching"])
        self.assertIn("error", self.confirm("watch check"))
        self.assertEqual(self.tools()[-2:], ["execute", "list_thread_pull_requests"])

    def test_a_failed_lookup_is_not_evidence_of_a_missing_watch(self) -> None:
        (self.box.root / "t3.json").write_text(json.dumps({"list_thread_pull_requests": None}))
        result = self.confirm()
        self.assertIn("unavailable", result["error"])
        self.assertIn("restore", result["recovery"])
        self.assertEqual(self.tools(), ["list_thread_pull_requests"])

    def test_unavailable_refused_missing_or_wrong_confirmation_never_counts(self) -> None:
        self.seed(linked=True)
        for reply in (None, {"url": URL, "watching": False}, {"url": URL}, {"url": URL, "watching": "true"},
                      {"url": OTHER, "watching": True}):
            with self.subTest(reply=reply):
                (self.box.root / "t3.json").write_text(json.dumps({"watch_pull_request": reply}))
                result = self.confirm()
                self.assertIn("error", result)
                self.assertEqual(result["url"], URL)
                self.assertIn("restore", result["recovery"])
                self.assertNotIn("watching", result)
                self.assertFalse(json.loads(self.state.read_text())[1]["watching"])
                self.assertEqual(self.tools()[-1], "watch_pull_request")

    def test_reporting_only_without_a_link_leaves_the_other_pr_alone(self) -> None:
        state = self.state.read_text()
        self.execute(f'async () => wf.issue({{url: "acme/widgets#41", note: "{URL}"}})')
        self.assertEqual(self.confirm("file only"), {"owner": False})
        self.assertEqual(self.confirm("reporting only"), {"owner": False})
        self.assertEqual(self.tools(), ["execute"])
        self.assertEqual(self.state.read_text(), state)

    def worker_open(self, publishing: str) -> dict[str, Any]:
        opening = WORKER.split("## 3. Open the PR and watch it", 1)[1].split("## 4.", 1)[0]
        self.assertLess(opening.index('wf.pr({ event: "opened"'), opening.index("Confirm the PR watch"))
        self.link()
        read = self.read()
        report = re.search(r'(wf\.pr\(\{ event: "opened".*?\}\))', opening).group(1)
        return self.execute("async () => " + report.replace("<repo>", "acme/widgets").replace("<number>", "7")
                            .replace("<sha>", read["headSha"]).replace("<Publishing line>", publishing))

    def test_author_refusal_preserves_watch_without_ready(self) -> None:
        self.assertEqual(self.worker_open("Publishing: author mismatch")["status"], "refused")
        self.execute('async () => wf.send({kind: "blocker", ask: "Reopen with gh or review manually?"})')
        self.assertTrue(self.confirm("worker")["watching"])
        self.assertEqual(self.tools(), ["link_pull_request", "pull_request_read", "execute", "execute",
                                        "list_thread_pull_requests", "t3_thread_send", "watch_pull_request"])
        self.assertTrue(json.loads(self.state.read_text())[1]["watching"])

    def test_worker_reports_publishing_before_the_final_watch(self) -> None:
        self.assertEqual(self.worker_open("Publishing: template")["status"], "open")
        self.assertTrue(self.confirm("worker")["watching"])
        self.assertEqual(self.tools(), ["link_pull_request", "pull_request_read", "execute",
                                        "list_thread_pull_requests", "t3_thread_send", "watch_pull_request"])
