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
OTHER = "https://github.com/acme/other/pull/7"
BRANCH = "fix/widgets"
WORKFLOW = live.SKILLS / "inspan-workflow"
RULE = (WORKFLOW / "rules/report-filed-issues.md").read_text()
WORKER = (live.SKILLS / "inspan-worker/procedure.md").read_text()
WATCH = (WORKFLOW / "SKILL.md").read_text().split("## Confirm the PR watch\n", 1)[1].split("\n## ", 1)[0]
READ, CONFIRM = re.findall(r"```js\n(.*?)\n```", WATCH, re.S)

BRIDGE = """
const {execFileSync} = require("node:child_process");
const servers = require("./.mcp.json").mcpServers;
function call(server, name, args) {
  const {command, args: argv, env} = servers[server];
  const input = JSON.stringify({jsonrpc: "2.0", id: 1, method: "tools/call",
                                params: {name, arguments: args}}) + "\\n";
  const {result} = JSON.parse(execFileSync(command, argv, {input, env: {...process.env, ...env}}));
  const text = result.content[0].text;
  if (result.isError) throw Error(text);
  return JSON.parse(text);
}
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
            {"match": "publishing", "result": {"status": "open"}},
            {"match": r"wf\.pr", "result": {"status": "loose", "pr": URL}},
        ]})
        self.state = self.box.root / "prs.json"
        self.head = self.git("rev-parse", "HEAD")
        self.pr = {"url": URL, "repository": "acme/widgets", "number": 7, "state": "open",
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
        return self.execute(f'async () => t3.link_pull_request({{url: "{URL}"}})')

    def calls(self) -> list[dict[str, Any]]:
        return live.read_jsonl(self.box.t3_log)

    def tools(self) -> list[str]:
        return [c["tool"] for c in self.calls()]

    def test_file_and_fix_links_and_reports_before_watching_the_exact_pr(self) -> None:
        self.execute('async () => wf.issue({url: "acme/widgets#41"})')
        linked = self.link()
        self.assertFalse(linked["watching"])
        read = self.execute(READ)
        report = re.search(r'`(wf\.pr\(.*?\))`', RULE).group(1)
        opened = self.execute("async () => " + report.replace("OWNER/REPO", "acme/widgets")
                              .replace("pr: N", "pr: 7").replace("<sha>", read["headSha"]))
        self.assertEqual(opened["status"], "loose")
        self.assertFalse(json.loads(self.state.read_text())[1]["watching"])
        self.assertTrue(self.confirm()["watching"])
        self.assertTrue(json.loads(self.state.read_text())[1]["watching"])
        self.assertEqual(self.tools(), ["execute", "link_pull_request", "pull_request_read", "execute",
                                        "list_thread_pull_requests", "watch_pull_request"])
        self.assertEqual(self.calls()[-1]["input"], {"threadId": live.SELF, "url": URL, "until": "merged"})
        self.assertIn(self.head, self.calls()[3]["input"]["code"])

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
        pr = self.execute(READ)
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
        self.assertEqual(self.tools(), ["list_thread_pull_requests", "watch_pull_request", "pull_request_read",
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
        self.execute('async () => wf.issue({url: "acme/widgets#41"})')
        self.assertEqual(self.confirm("file only"), {"owner": False})
        report = self.execute(f'async () => wf.pr({{event: "opened", repo: "acme/widgets", pr: 7, head: "{self.head}"}})')
        self.assertEqual(report["status"], "loose")
        self.assertEqual(self.confirm("reporting only"), {"owner": False})
        self.assertEqual(self.tools(), ["execute", "execute"])
        self.assertEqual(self.state.read_text(), state)

    def test_worker_reports_publishing_before_the_final_watch(self) -> None:
        opening = WORKER.split("## 3. Open the PR and watch it", 1)[1].split("## 4.", 1)[0]
        self.assertLess(opening.index('wf.pr({ event: "opened"'), opening.index("Confirm the PR watch"))
        self.link()
        read = self.execute(READ)
        report = re.search(r'(wf\.pr\(\{ event: "opened".*?\}\))', opening).group(1)
        opened = self.execute("async () => " + report.replace("<repo>", "acme/widgets").replace("<number>", "7")
                              .replace("<sha>", read["headSha"]).replace("<Publishing line>", "Publishing: template"))
        self.assertEqual(opened["status"], "open")
        self.assertTrue(self.confirm("worker")["watching"])
        self.assertEqual(self.tools(), ["link_pull_request", "pull_request_read", "execute",
                                        "list_thread_pull_requests", "watch_pull_request"])
