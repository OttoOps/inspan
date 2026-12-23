import json
import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
SKILLS = ROOT / "skills"
ROLE_FILES = [SKILLS / "inspan-overseer" / "SKILL.md", SKILLS / "inspan-ticket" / "SKILL.md",
              SKILLS / "inspan-worker" / "SKILL.md", SKILLS / "inspan-worker" / "procedure.md",
              SKILLS / "inspan-merger" / "SKILL.md"]
TEAM_SKILLS = ["sol-loop", "unslop", "aws-sso-login", "veracity", "narration-author", "audio-pipeline",
               "scene-sync", "paul-voice", "cbrip:"]
SLOTS_LINK = "../inspan-workflow/slots.md#looking-up-slots-in-a-role"


def frontmatter(text):
    m = re.match(r"---\n(.*?)\n---\n", text, re.S)
    return dict(line.split(":", 1) for line in m.group(1).splitlines() if ":" in line) if m else {}


def anchor(heading):
    return re.sub(r"[^a-z0-9 -]", "", heading.strip().lower()).replace(" ", "-")


class RoleSkillTests(unittest.TestCase):
    def test_roles_name_no_team_skill(self):
        for path in ROLE_FILES:
            text = path.read_text()
            for name in TEAM_SKILLS:
                self.assertNotIn(name, text, f"{path.relative_to(ROOT)} hard-codes {name}")

    def test_the_worker_model_comes_from_the_slot_not_the_procedure(self):
        fm = frontmatter((SKILLS / "inspan-worker" / "procedure.md").read_text())
        self.assertNotIn("model", fm)
        self.assertNotIn("effort", fm)
        self.assertIn('wf.slot("models")', (SKILLS / "inspan-ticket" / "SKILL.md").read_text())
        self.assertIn('wf.slot("models"', (SKILLS / "inspan-overseer" / "SKILL.md").read_text())

    def test_each_role_looks_up_its_slots_at_point_of_use(self):
        overseer = (SKILLS / "inspan-overseer" / "SKILL.md").read_text()
        self.assertIn('wf.slot("models"', overseer)
        self.assertIn(SLOTS_LINK, overseer)

        ticket = (SKILLS / "inspan-ticket" / "SKILL.md").read_text()
        self.assertIn('wf.slot("delivery")', ticket)
        self.assertIn('wf.slot("models", { profile })', ticket)
        self.assertIn("wf.renewal(", ticket)
        self.assertIn(SLOTS_LINK, ticket)

        worker = (SKILLS / "inspan-worker" / "procedure.md").read_text()
        self.assertIn('wf.slot("review", { files })', worker)
        self.assertIn('wf.slot("passes")', worker)
        self.assertIn("wf.renewal(", worker)
        self.assertIn(SLOTS_LINK, worker)

    def test_no_skill_file_is_python_or_mentions_t3wf_or_skills_flag(self):
        for path in sorted(SKILLS.rglob("*")):
            if not path.is_file():
                continue
            rel = path.relative_to(ROOT)
            self.assertNotEqual(path.suffix, ".py", f"Python file remains under skills/: {rel}")
            self.assertNotEqual(path.name, "t3-role.json", f"retired role config remains: {rel}")
            self.assertNotEqual(path.name, "defaults.json", f"retired defaults.json remains: {rel}")
            text = path.read_text()
            if path.name != "steps.json":
                self.assertNotIn("t3wf", text, f"{rel} still mentions t3wf")
            self.assertNotIn("python3", text, f"{rel} still invokes python3")
            self.assertNotIn("--skills", text, f"{rel} still passes --skills")

    def test_every_wf_board_example_uses_children(self):
        codemode = (SKILLS / "inspan-workflow" / "codemode.md").read_text()
        self.assertIn("(await wf.board()).children.map(", codemode)
        for path in [ROOT / "README.md", *(SKILLS / "inspan-workflow").glob("*.md"), *(ROOT / "docs" / "src").glob("*.md")]:
            text = path.read_text()
            self.assertNotIn("(await wf.board()).map(", text, f"{path.relative_to(ROOT)} maps over wf.board() directly")

    def test_relative_links_resolve(self):
        for path in [*ROLE_FILES, *(SKILLS / "inspan-workflow").glob("*.md"),
                     *(SKILLS / "inspan-setup").rglob("*.md")]:
            for target in re.findall(r"\]\(([^)\s]+)\)", path.read_text()):
                if re.match(r"[a-z]+:", target):
                    continue
                file, _, frag = target.partition("#")
                dest = (path.parent / file).resolve() if file else path
                self.assertTrue(dest.exists(), f"{path.relative_to(ROOT)} -> {target}")
                if frag and dest.suffix == ".md":
                    heads = {anchor(h) for h in re.findall(r"^#+ (.+)$", dest.read_text(), re.M)}
                    self.assertIn(frag, heads, f"{path.relative_to(ROOT)} -> {target}")

    def test_the_router_names_every_skill(self):
        text = (SKILLS / "inspan-workflow" / "SKILL.md").read_text()
        table = text.split("## Which skill", 1)[1].split("\n## ", 1)[0]
        go_to = " ".join(row.rstrip(" |").rsplit("|", 1)[-1] for row in table.splitlines()[3:] if row.startswith("|"))
        for skill in SKILLS.glob("*/SKILL.md"):
            name = skill.parent.name
            if name != "inspan-workflow":
                self.assertIn(f"`{name}`", go_to, f"inspan-workflow's Which skill table does not route to {name}")

    def test_review_loop_takes_its_reviewer_from_inspan_not_its_own_config(self):
        text = (SKILLS / "review-loop" / "SKILL.md").read_text()
        self.assertEqual(sorted(p.name for p in (SKILLS / "review-loop").rglob("*") if p.is_file()), ["SKILL.md"])
        self.assertIn('wf.slot("review", { repo:', text)
        self.assertIn("wf.pick({ pool,", text)
        self.assertIn("avoidDriver", text)
        self.assertIn("`codex` / `gpt-6.2-sol` / `high`", text)
        for gone in ("resolve_reviewer", ".review-loop.json", "review-loop/config.json", "cbrip", "/home/", "~/"):
            self.assertNotIn(gone, text)

    def test_review_loop_runs_its_reviewer_on_the_main_provider_instances(self):
        for skill in ("review-loop/SKILL.md", "inspan-worker/procedure.md", "inspan-workflow/slots.md"):
            text = " ".join((SKILLS / skill).read_text().split())
            for gone in ("reviewer: true", "shell_environment_policy", "GitHub credentials"):
                self.assertNotIn(gone, text, skill)
        text = " ".join((SKILLS / "review-loop" / "SKILL.md").read_text().split())
        self.assertIn("wf.pick({ pool, avoidDriver, avoidFamily })", text)
        self.assertIn("that is the blocker: report why and stop", text)
        self.assertNotIn("use the built-in default and say why", text)

    def test_review_loop_briefs_keep_the_reviewer_inside_cargo_lane(self):
        text = (SKILLS / "review-loop" / "SKILL.md").read_text()
        brief = text[text.index("Round 1 brief"):text.index("## 4. Answer findings")]
        line = next(ln for ln in brief.splitlines() if ln.startswith("Build discipline."))
        review_only = next(i for i, ln in enumerate(brief.splitlines()) if ln.startswith("Review only."))
        self.assertEqual(brief.splitlines()[review_only + 1], line)
        for part in ("Run cargo as plain `cargo`", "`CARGO_LANE*`", "`CARGO_TARGET_DIR`", "`RUSTC_WRAPPER`",
                     "`CARGO_BUILD_JOBS`", "`$HOME/.cargo/bin/cargo`", "Exit 75", '"running on boat"',
                     "force a local run", "[read]", "one narrow test", "kill and restart a run that is still building"):
            self.assertIn(part, line)
        later = " ".join(text[text.index("## 5. Next round"):text.index("## 6. Stop and ship")].split())
        self.assertIn('Send the round 1 brief, its "Review only" and "Build discipline" lines word for word', later)

    def test_review_loop_sets_and_clears_a_deadline_wake_per_round(self):
        text = (SKILLS / "review-loop" / "SKILL.md").read_text()
        wait = text[text.index("- **Bounded wait.**"):text.index("- **Cleanup.**")]
        self.assertIn('schedule: { type: "once", runAt:', wait)
        self.assertIn("bindToCurrentThread: true", wait)
        self.assertIn("delete_scheduled_task", wait)

    def test_no_skill_is_slash_only(self):
        for path in SKILLS.glob("*/SKILL.md"):
            self.assertNotIn("disable-model-invocation", frontmatter(path.read_text()), path)


def section(text, heading):
    start = text.index(heading)
    level = heading.split(" ", 1)[0]
    nxt = re.search(rf"^#{{1,{len(level)}}} ", text[start + len(heading):], re.M)
    return text[start:start + len(heading) + nxt.start()] if nxt else text[start:]


class SplitPlanTests(unittest.TestCase):
    ticket = (SKILLS / "inspan-ticket" / "SKILL.md").read_text()
    slots = (SKILLS / "inspan-workflow" / "slots.md").read_text()
    catalog = (ROOT / "src" / "catalog.rs").read_text()

    def test_the_ticket_resolves_its_split_and_binds_it_to_the_approval_gate(self):
        split = " ".join(section(self.ticket, "## 2. Read the work and split it").split())
        self.assertIn("const split = await wf.split({", split)
        self.assertIn("{ value, inferred: true }", split)
        self.assertIn("never picks a pool account", split)
        self.assertIn('wf.send({ kind: "gate", gate: "split", body, options, plan: split.id })', split)
        self.assertLess(split.index("wf.split({"), split.index("plan: split.id"))
        self.assertIn("never the models, instances, pools or accounts", split)

    def test_each_launch_is_checked_against_the_plan_and_kept_out_of_comments(self):
        launch = " ".join(section(self.ticket, "## 3. Launch a worker").split())
        self.assertIn("wf.split.launched({ plan: split.id, pr: n, thread: <threadId>, pick:", launch)
        self.assertIn('wf.send({ kind: "note", body: r.line })', launch)
        self.assertIn("keep it out of issue and PR comments", launch)
        self.assertLess(launch.index("wf.picked"), launch.index("wf.split.launched"))

    def test_a_launch_passes_the_planned_model_and_one_outside_the_split_still_reports(self):
        launch = " ".join(section(self.ticket, "## 3. Launch a worker").split())
        self.assertIn("otherwise this ticket's own selection, read with `t3_thread_configure`", launch)
        self.assertIn("ticket with no plan skip items 6 to 8", launch)
        self.assertLess(launch.index("PR n's **profile** is `split.profiles[n - 1]`"), launch.index("1. Re-run"))
        self.assertIn("`plan` is `split.id` for a PR of the", launch)
        self.assertIn("shows as a difference", launch)
        self.assertIn("Send one line up with `wf.send({ kind: \"note\", body })` naming the worker's model, verified by that `executedModel`", launch)
        self.assertIn("10. When `r.verified` was false, call `wf.split.launched`", launch)

    def test_the_skills_name_calls_the_service_offers(self):
        for name in ('"wf.split"', '"wf.split.launched"'):
            self.assertIn(name, self.catalog)
        self.assertIn("plan?: string", self.catalog)
        self.assertIn("`await wf.split({ prs, settings, approval })`", self.slots)
        self.assertIn("`await wf.split.launched({ plan, pr, thread, pick? })`", self.slots)
        self.assertIn("### The split plan", self.slots)


class MergeRouteTests(unittest.TestCase):
    ticket = (SKILLS / "inspan-ticket" / "SKILL.md").read_text()
    worker = (SKILLS / "inspan-worker" / "procedure.md").read_text()
    reconcile = (ROOT / "src" / "reconcile.rs").read_text()

    def test_the_ticket_merges_through_wf_merge_and_reports_each_outcome(self):
        word = section(self.ticket, "### On the user's word")
        self.assertIn("wf.merge({ repo:", word)
        self.assertIn("head:", word)
        for status in ("merged", "queued", "waiting", "refused"):
            self.assertIn(f"- `{status}`:", word, status)
        self.assertIn("holds the approval as `waiting` until it finishes", " ".join(word.split()))
        self.assertNotIn("**Without inspan**", word)
        self.assertNotIn("--match-head-commit", word)

    def test_the_merge_watch_stays_for_root_and_reconcile_off_cases(self):
        word = section(self.ticket, "### On the user's word")
        self.assertIn("#### The merge watch", word)
        self.assertIn("Each merge-watch run", word)

    def test_no_skill_merges_through_t3s_merge_button_or_pr_action(self):
        rules = section(self.ticket, "## Hard rules")
        self.assertIn("never merge through `gh pr merge`, `glab mr merge`, or T3's own merge button or its PR",
                      " ".join(rules.split()))
        self.assertIn("merge queue", rules)
        codemode = " ".join((SKILLS / "inspan-workflow" / "codemode.md").read_text().split())
        self.assertIn("never with `gh pr merge`, `glab mr merge`, or T3's own merge button or PR action", codemode)
        worker = (SKILLS / "inspan-worker" / "procedure.md").read_text()
        self.assertIn("Never merge the PR yourself", worker)

    def test_every_merge_action_line_names_the_approved_head(self):
        lines = []
        for path in [*ROLE_FILES, *(SKILLS / "inspan-workflow").glob("*.md")]:
            text = " ".join(path.read_text().split())
            lines += [(path, m) for m in re.findall(r'reply \\?"merge(?: and deploy)?\\?" to (?:merge|queue) #?[^,]+', text)]
        self.assertGreaterEqual(len(lines), 6)
        for path, line in lines:
            self.assertRegex(line, r"at head (<sha>|[0-9a-f]{7,40})", f"{path.relative_to(ROOT)}: {line}")

    def test_the_worker_reports_each_pr_step_with_its_head(self):
        worker = " ".join((SKILLS / "inspan-worker" / "procedure.md").read_text().split())
        for event in ("opened", "updated", "ready"):
            self.assertIn(f'wf.pr({{ event: "{event}", repo: "<repo>", pr: <number>, head: "<', worker)
        self.assertIn('publishing: "<Publishing line>"', worker)
        self.assertIn("A merge approval holds only for the head it names", worker)
        self.assertNotIn('gate: "merge", body', worker)

    def test_the_worker_resolves_the_threads_it_answers_before_ready(self):
        wake = " ".join(section(self.worker, "## 4. On a wake").split())
        self.assertIn("reply on each thread the fix answers with the commit that fixes it, then resolve that thread", wake)
        self.assertIn("Never resolve a thread a person opened", wake)
        self.assertIn("resolveReviewThread(input: { threadId: $id })", wake)
        self.assertIn("discussions/<discussion id>?resolved=true", wake)
        read = wake.index("reviewThreads(first: 100, after: $endCursor)")
        self.assertLess(wake.index("No bot thread you answered stays open"), wake.index('wf.pr({ event: "ready"'))
        self.assertLess(read, wake.index('wf.pr({ event: "ready"'))
        self.assertIn("gh api graphql --paginate -f owner=<owner> -f name=<name> -F number=<number>", wake)
        self.assertIn("pageInfo { hasNextPage endCursor }", wake)
        self.assertIn('returns `"bot": true`', wake)
        names = wake.index("name each one still open in the ready report")
        self.assertLess(names, wake.index('wf.pr({ event: "ready"'))
        self.assertIn("the same lines with the head as an `event` before it", wake)
        self.assertIn('head: "<sha>", body: "<open threads a person opened, if any>" })', wake)

    def test_the_ticket_hands_its_pr_format_to_the_worker_link(self):
        ticket = " ".join(self.ticket.split())
        self.assertIn("wf.openChild({ role: \"worker\", label, issue, parentIssue, part, profile, plan, pr })", ticket)
        self.assertIn("{ format, sections, passes, mergeOnly, method }", ticket)
        between = " ".join(section(self.ticket, "## 4. Between workers").split())
        self.assertIn("inspan left this to the ticket: <why>", between)
        self.assertIn("### PR updated", section(self.ticket, "## 4. Between workers"))
        self.assertNotIn("misnamed", between)
        self.assertNotIn("sent under a gate of its own", between)

    def test_the_merge_wait_reads_what_the_reconcile_sends(self):
        wait = " ".join(section(self.ticket, "#### The merge wait").split())
        self.assertIn("does not poll GitHub", wait)
        self.assertIn('wf.gate({ open: "merge" })', wait)
        self.assertIn("`board.reconcileIdleMinutes` to `0`", wait)
        watch = section(self.ticket, "#### The merge watch")
        self.assertIn("`wf.cards()`", watch)
        self.assertIn("call `wf.merge` again", watch)
        self.assertIn("starts no new watch", watch)
        self.assertNotIn("has the PR URL", watch)
        for phrase in ("merged on GitHub at", "Run your post-merge steps.", "was closed on GitHub without merging"):
            self.assertIn(phrase, wait)
            sent = phrase.replace("GitHub", "{forge}")
            self.assertIn(sent, self.reconcile, f"src/reconcile.rs no longer sends {sent!r}")
        for answer in ("merge", "requeue", "ok", "hold"):
            self.assertIn(f'\\"{answer}\\"', self.reconcile, answer)
            self.assertIn(f'"{answer}"', wait, answer)

    def test_a_pending_check_on_an_approved_head_waits_in_wf_merge(self):
        word = " ".join(section(self.ticket, "### On the user's word").split())
        self.assertNotIn("end the turn; the worker reports again", word)
        self.assertNotIn('outcome `"pending"`', word)
        self.assertIn('without a second "merge"', word)
        watch = " ".join(section(self.ticket, "#### The merge watch").split())
        self.assertNotIn('"pending"', watch)
        self.assertIn("The merge watch serves three cases", watch)
        self.assertIn("Approval never carries over to a new head", watch)

    def test_the_board_merges_on_the_answer_in_code(self):
        word = " ".join(section(self.ticket, "### On the user's word").split())
        answer = (ROOT / "src" / "merge_answer.rs").read_text()
        self.assertIn("inspan runs this section in code", word)
        self.assertIn("`[inspan event from=inspan]`", word)
        for phrase in ("Remaining delivery stages for this PR, in order:", "Hand off.", "act on that outcome as"):
            self.assertIn(phrase, answer, f"src/merge_answer.rs no longer sends {phrase!r}")
        self.assertIn("Run them from item 4", word)
        self.assertIn("act on it as item 2 says", word)
        wait = " ".join(section(self.ticket, "#### The merge wait").split())
        self.assertIn('it runs "merge", "requeue" and "ok" in code', wait)

    def test_the_merge_watch_retry_repeats_the_check_gate_when_reconcile_is_off(self):
        watch = " ".join(section(self.ticket, "#### The merge watch").split())
        m = re.search(r"query='([^']+)'", watch)
        self.assertIsNotNone(m, "merge-watch GraphQL query missing")
        query = m.group(1)
        depth = 0
        for ch in query:
            if ch == "{":
                depth += 1
            elif ch == "}":
                depth -= 1
                self.assertGreaterEqual(depth, 0, f"unmatched closing brace in query: {query}")
        self.assertEqual(depth, 0, f"unbalanced braces in merge-watch query: {query}")
        self.assertIn("isDraft", query)
        self.assertIn("statusCheckRollup", query)
        self.assertIn('Before calling `wf.merge` again, repeat "On the user\'s word" item 1\'s check gate', watch)
        self.assertIn("isRequired(pullRequestNumber:<number>)", query)
        self.assertIn("a check counts when its `isRequired` is true, or every check counts when none is", watch)
        self.assertIn("including one that re-ran while `mergeStateStatus` is `CLEAN` or `HAS_HOOKS`", watch)
        self.assertIn("do not call `wf.merge` and end the turn quietly", watch)

    def test_an_untracked_forge_ticket_starts_its_merge_watch_when_the_pr_opens(self):
        start = " ".join(section(self.ticket, "## 1. Start").split())
        self.assertIn("on such an untracked forge this thread starts its own merge watch when the PR or MR opens", start)
        self.assertIn("whether or not it has a parent", start)
        opened = " ".join(section(self.ticket, "### PR opened").split())
        self.assertIn("On an untracked forge (step 1 item 3), start the merge watch now", opened)
        updated = " ".join(section(self.ticket, "### PR updated").split())
        self.assertIn("On an untracked forge, update the merge watch's prompt with the new head", updated)
        wait = " ".join(section(self.ticket, "#### The merge wait").split())
        self.assertIn("The reconcile never reads a PR or MR on an untracked forge", wait)
        self.assertIn("whether or not it has a parent and whatever `board.reconcileIdleMinutes` says", wait)
        watch = " ".join(section(self.ticket, "#### The merge watch").split())
        self.assertIn("the untracked-forge case", watch)
        self.assertIn("from the moment the PR or MR opens, with or without a parent", watch)
        self.assertIn("`glab mr view <iid> --output json`", watch)
        untracked = watch.split('On an untracked forge (the prompt says "Forge: untracked")', 1)[1]
        self.assertIn("in place of the GitHub or GitLab reads", untracked)
        for case in ("**Merged:**", "**Closed without merging:**", "**Head moved away from the head the prompt names:**",
                     "**Still open at the prompt's head:**", "**The status command fails:**"):
            self.assertIn(case, untracked, case)
        self.assertIn("approval never carries over to a new head", untracked)
        self.assertIn("Keep the task", untracked)
        self.assertIn("keep the task until that succeeds", untracked)
        self.assertIn("start the merge watch again at its current head", untracked)
        self.assertIn("clear any merge gate open for it", untracked)
        self.assertIn("it deletes the watch before it goes on from \"On the user's word\" item 3, so items 3 and 4 run once", watch)
        self.assertIn('setting "Auth gate sent" back to "no"', untracked)
        self.assertIn("The approved chain holds only when the merged head is the head it approved", untracked)

    def test_the_worker_does_not_wait_on_t3s_watcher_for_an_untracked_merge(self):
        open_pr = " ".join(section(self.worker, "## 3. Open the PR and watch it").split())
        self.assertIn('`wf.send({ kind: "event", body })` (a `note` never wakes it', open_pr)
        self.assertIn("T3's pull request watcher does not wake you on a merge there", open_pr)

    def test_the_root_merge_watch_matches_reconcile_cards_by_approval_id(self):
        watch = " ".join(section(self.ticket, "#### The merge watch").split())
        self.assertIn('c.approval === "<approval>"', watch)
        self.assertIn("Ignore cards with no `approval` or a different `approval`", watch)
        self.assertNotIn("`<owner>/<name>#<number>` in lower case", watch)


class DeliveryStepsTests(unittest.TestCase):
    ticket = (SKILLS / "inspan-ticket" / "SKILL.md").read_text()
    worker = (SKILLS / "inspan-worker" / "procedure.md").read_text()
    setup_skill = (SKILLS / "inspan-setup" / "SKILL.md").read_text()
    interview = (SKILLS / "inspan-setup" / "references" / "interview.md").read_text()
    slots = (SKILLS / "inspan-workflow" / "slots.md").read_text()
    board = (ROOT / "docs" / "src" / "board.md").read_text()
    adr = (ROOT / "docs" / "adr" / "0007-composable-delivery.md").read_text()

    def test_ticket_builds_gates_from_resolved_delivery_steps(self):
        ready = " ".join(section(self.ticket, "### Ready to merge").split())
        self.assertIn('wf.slot("delivery", { files })', ready)
        self.assertIn("`skipped`", ready)
        self.assertIn('gate: "merge"', ready)
        self.assertIn('wf.send({ kind: "gate", gate: "merge", body, options })', ready)
        self.assertIn('["merge, deploy and verify", "merge and deploy", "merge"]', ready)
        self.assertIn('mode: "merge"', ready)
        self.assertIn('mode: "tag-deploy"', ready)

        stages = " ".join(section(self.ticket, "### Delivery stages").split())
        self.assertIn('gate: "never"', stages)
        self.assertIn('gate: "chain"', stages)
        self.assertIn('gate: "always"', stages)
        self.assertIn('gate: "delivery:<id>"', stages)
        self.assertIn('"skip <id>"', stages)
        self.assertIn('kind: "skill"', stages)
        self.assertIn('kind: "manual"', stages)
        self.assertIn("watch: true", stages)
        self.assertIn("The deploy watch", stages)
        self.assertIn("8-option and 60-character-per-option limits", stages)
        self.assertIn("done and verify", stages)
        self.assertIn('state === "MERGED"', ready)
        self.assertIn("override delivery to merge-only", ready)
        self.assertIn("union of the original PR's `files` and all follow-up PRs' `files`", ready)
        handoff = " ".join(section(self.ticket, "### The handoff").split())
        self.assertIn('re-resolve `await wf.slot("delivery", { files: combinedFiles })`', handoff)
        self.assertIn("previously skipped by `paths` but now matches", handoff)
        self.assertIn("repeat any earlier completed stages invalidated by the new `main` revision", handoff)
        self.assertIn("Preserve an earlier completed stage only when its result still holds", handoff)
        self.assertIn('For a `post-handoff` stage (under `closeAfter: "all"`)', stages)

    def test_ticket_honors_scope_boundaries_and_close_after(self):
        stages = " ".join(section(self.ticket, "### Delivery stages").split())
        self.assertIn("`pr` scope", stages)
        self.assertIn("`ticket` scope", stages)
        self.assertIn("`post-handoff` scope", stages)
        self.assertIn("targeted fix worker on `main`", stages)
        self.assertIn('wf.send({ kind: "report", body })', stages)
        self.assertIn('`closeAfter`', stages)

        close = " ".join(section(self.ticket, "## 5. Close").split())
        self.assertIn("`post-handoff`", close)
        self.assertIn('`closeAfter` is `"pr"`', close)
        self.assertIn('`closeAfter` is `"ticket"`', close)
        self.assertIn('`closeAfter` is `"all"`', close)

    def test_worker_hands_off_after_its_last_pr_scoped_stage(self):
        text = " ".join(self.worker.split())
        self.assertIn("`pr`-scoped delivery stages finish", text)
        self.assertIn("never wait on `ticket`-scoped or `post-handoff` stages", text)
        self.assertIn("Merged #<number> at <sha>. Hand off.", text)
        self.assertIn("Delivered: <summary>. Hand off.", text)
        self.assertIn("Delivery stage <id> failed:", text)

    def test_setup_interview_covers_multi_step_delivery_and_repo_config(self):
        self.assertIn("inspan setup write --repo-config", self.setup_skill)
        self.assertIn(".inspan.json", self.setup_skill)
        self.assertIn("repoPath", self.setup_skill)
        self.assertIn("repoExists", self.setup_skill)
        self.assertIn("without `--asked`", self.setup_skill)

        delivery = " ".join(section(self.interview, "## Delivery").split())
        self.assertIn("inspan setup write --repo-config", delivery)
        self.assertIn(".inspan.json", delivery)
        self.assertIn("`closeAfter`", delivery)
        self.assertIn("`post-handoff`", delivery)
        self.assertIn('"steps"', delivery)

    def test_slots_and_board_docs_describe_composable_delivery(self):
        slots = " ".join(self.slots.split())
        self.assertIn(".inspan.json", slots)
        self.assertIn('wf.slot("delivery", { files? })', slots)
        self.assertIn("inspan setup write --repo-config", slots)
        self.assertIn("`closeAfter`", slots)
        self.assertIn('gate: "delivery:<id>"', slots)

        board = " ".join(self.board.split())
        self.assertIn("Delivery gates and chains", board)
        self.assertIn('wf.slot("delivery", { files })', board)
        self.assertIn('gate: "merge"', board)
        self.assertIn('gate: "delivery:<id>"', board)
        self.assertIn('["merge, deploy and verify", "merge and deploy", "merge"]', board)
        self.assertIn("0007-composable-delivery.md", board)

    def test_composable_delivery_adr_exists_and_is_accepted(self):
        fm = frontmatter(self.adr)
        self.assertEqual(fm.get("status", "").strip(), "accepted")
        self.assertIn("delivery.steps", self.adr)
        self.assertIn(".t3-workflow.json", self.adr)
        self.assertIn('gate: "delivery:<id>"', self.adr)
        self.assertIn("closeAfter", self.adr)
        for forbidden in TEAM_SKILLS:
            self.assertNotIn(forbidden, self.adr, f"ADR mentions {forbidden}")


class RemoteBoardSetupTests(unittest.TestCase):
    setup_skill = (SKILLS / "inspan-setup" / "SKILL.md").read_text()
    interview = (SKILLS / "inspan-setup" / "references" / "interview.md").read_text()
    steps = json.loads((SKILLS / "inspan-setup" / "steps.json").read_text())["steps"]
    board = (ROOT / "docs" / "src" / "board.md").read_text()

    def remote(self):
        return " ".join(section(self.interview, "## Remote board").split())

    def test_the_remote_step_is_an_interview_step_newer_than_0_7_0(self):
        step = next(s for s in self.steps if s["id"] == "board:remote")
        self.assertEqual((step["kind"], step["slot"]), ("interview", "remote"))
        self.assertNotIn("legacy", step)
        self.assertGreater(tuple(int(n) for n in step["since"].split(".")), (0, 7, 0))

    def test_setup_asks_about_the_remote_board_last_and_records_it(self):
        text = " ".join(self.setup_skill.split())
        self.assertIn("model ticket, model worker, model reviewer, profiles, flow, remote board.", text)
        self.assertIn("--asked review,passes,credentials,delivery,models,flow,remote", text)
        self.assertIn("records only `--asked flow` and `--asked remote`", text)

    def test_the_remote_interview_offers_off_tailscale_and_a_proxy(self):
        text = self.remote()
        self.assertIn("**off** (the default)", text)
        self.assertIn("**Tailscale Serve**", text)
        for proxy in ("Caddy", "nginx", "cloudflared"):
            self.assertIn(proxy, text)
        self.assertIn("""inspan config set board.remote '{"mode": "pairing", "origin": "<origin>"}'""", text)

    def test_tailscale_runs_expose_and_explains_pairing_is_not_needed(self):
        text = self.remote()
        self.assertIn("inspan board expose --tailscale", text)
        self.assertIn("--allow-user <login>", text)
        self.assertIn("--require-pairing", text)
        self.assertIn("`Tailscale-User-Login` header", text)
        self.assertIn("it is not needed here", text)
        self.assertIn('inspan board pair --label "<device>"', text)
        self.assertIn("QR code", text)

    def test_the_operator_step_runs_through_the_sudo_flow(self):
        text = self.remote()
        self.assertIn("sudo tailscale set --operator=$USER", text)
        self.assertIn("run the command with `sudo -n` first", text)
        self.assertIn("then run the same expose again", text)
        self.assertIn('`request_secret` with `delivery: "file"`', text)
        self.assertIn('sudo -S -p \'\' tailscale set --operator="$USER" < "$file"', text)
        self.assertIn("`tailscale.exe`, and the operator step does not apply", text)

    def test_every_change_restarts_and_is_checked(self):
        text = self.remote()
        self.assertIn("`restartHint`", text)
        self.assertIn("restart-only", text)
        self.assertIn("`remote.enabled` is `true`", text)
        self.assertIn("`remote.origin`", text)
        self.assertIn('curl -sS -H \'Accept: text/html\' "<origin>/"', text)
        self.assertIn("`Sign in to the Inspan board - Inspan`", text)
        self.assertIn("`inspan status` shows `remote.enabled: false`", text)

    def test_turning_it_off_reuses_the_expose_port(self):
        off = " ".join(section(self.interview, "### Turn it off").split())
        self.assertIn("inspan board unexpose", off)
        self.assertIn("same `--port` the expose used", off)
        self.assertIn("""inspan config set board.remote '{"mode": "off"}'""", off)

    def test_the_remote_interview_links_the_book(self):
        text = self.remote()
        self.assertIn("https://ottoops.com/inspan/board.html#remote-access", text)
        self.assertIn("https://ottoops.com/inspan/config.html#remote-board", text)
        self.assertIn("https://ottoops.com/inspan/board.html#reverse-proxy-examples", text)
        heads = {anchor(h) for h in re.findall(r"^#+ (.+)$", self.board, re.M)}
        self.assertTrue({"remote-access", "reverse-proxy-examples"} <= heads)


class FlowSetupTests(unittest.TestCase):
    setup_skill = (SKILLS / "inspan-setup" / "SKILL.md").read_text()
    interview = (SKILLS / "inspan-setup" / "references" / "interview.md").read_text()
    steps = json.loads((SKILLS / "inspan-setup" / "steps.json").read_text())["steps"]
    config_doc = (ROOT / "docs" / "src" / "config.md").read_text()
    board_doc = (ROOT / "docs" / "src" / "board.md").read_text()

    def flow(self):
        return " ".join(section(self.interview, "## Flow").split())

    def test_the_flow_step_is_an_interview_step_newer_than_0_10_0(self):
        step = next(s for s in self.steps if s["id"] == "board:flow")
        self.assertEqual((step["kind"], step["slot"]), ("interview", "flow"))
        self.assertNotIn("legacy", step)
        self.assertGreater(tuple(int(n) for n in step["since"].split(".")), (0, 10, 0))

    def test_the_ticket_cap_step_asks_the_flow_slot_again(self):
        step = next(s for s in self.steps if s["id"] == "board:ticket-cap")
        self.assertEqual((step["kind"], step["slot"]), ("interview", "flow"))
        self.assertNotIn("legacy", step)
        flow = next(s for s in self.steps if s["id"] == "board:flow")
        self.assertGreater(tuple(int(n) for n in step["since"].split(".")),
                           tuple(int(n) for n in flow["since"].split(".")))

    def test_setup_includes_flow_in_description_and_completion(self):
        text = " ".join(self.setup_skill.split())
        self.assertIn("project flow", text)
        self.assertIn("any flow change has saved and reloaded", text)

    def test_the_flow_interview_covers_every_flow_key_one_at_a_time(self):
        text = self.flow()
        for token in (
            "inspan config get flow",
            "inspan config set flow.<key> <value>",
            "`flow.launch`",
            "`flow.maxTickets`",
            "`flow.repos`",
            "`flow.includeRepos`",
            "`flow.excludeRepos`",
            "`flow.optIn.label`",
            "`flow.optIn.milestone`",
            "`flow.serializeFileConflicts`",
            "`maxTicketsTotal`",
            "inspan config get maxTicketsTotal",
            "inspan config set maxTicketsTotal <n>",
            "inspan config unset maxTicketsTotal",
            "`board:ticket-cap`",
            "inspan config set flow",
            "inspan config unset flow",
            "inspan config unset flow.optIn",
            "Reloaded the running service",
            "warn: not reloaded",
            "kept the config it was running",
            "--asked flow",
        ):
            self.assertIn(token, text, token)

    def test_the_flow_interview_links_the_book(self):
        text = self.flow()
        self.assertIn("https://ottoops.com/inspan/config.html#flow", text)
        self.assertIn("https://ottoops.com/inspan/board.html#the-flow", text)
        config_heads = {anchor(h) for h in re.findall(r"^#+ (.+)$", self.config_doc, re.M)}
        board_heads = {anchor(h) for h in re.findall(r"^#+ (.+)$", self.board_doc, re.M)}
        self.assertIn("flow", config_heads)
        self.assertIn("https://ottoops.com/inspan/config.html#the-ticket-cap", text)
        self.assertIn("the-ticket-cap", config_heads)
        self.assertIn("the-flow", board_heads)


class NonGithubTrackerTests(unittest.TestCase):
    ticket = (SKILLS / "inspan-ticket" / "SKILL.md").read_text()
    worker = (SKILLS / "inspan-worker" / "procedure.md").read_text()
    workflow = (SKILLS / "inspan-workflow" / "SKILL.md").read_text()
    codemode = (SKILLS / "inspan-workflow" / "codemode.md").read_text()

    def test_ticket_step_1_resolves_explicit_ref_before_repo_default(self):
        start = " ".join(section(self.ticket, "## 1. Start").split())
        for token in ("`github-issues`", "`jira`", "`gitlab-issues`", "`none`",
                      "explicit ticket ref always wins over the repo default",
                      "`533` or `#533`", 'wf.init({ role: "ticket" })', "**Untracked forge:**"):
            self.assertIn(token, start)

    def test_ticket_step_2_reads_non_github_without_gh_and_keeps_github_writes(self):
        read_split = " ".join(section(self.ticket, "## 2. Read the work and split it").split())
        for token in ("gh issue view <n>", "skip `gh issue` commands", 'gate: "ticket"',
                      "with tracker `github-issues`:", "skip `gh issue comment` and `gh issue edit`", "Refs PROJ-123"):
            self.assertIn(token, read_split)

    def test_ticket_step_3_passes_non_github_slugs_scope_and_tracker_to_worker(self):
        launch = " ".join(self.ticket.split("## 3. Launch a worker", 1)[1].split("## 4. Between workers", 1)[0].split())
        for token in ("<owner>/<repo>#<n>", "KEY-N", "<host>/KEY-N", "<host>/<scope>#<n>",
                      "Tracker:", "Scope:", "`wf.join` or `wf.init`"):
            self.assertIn(token, launch)

    def test_ticket_pr_handoff_and_close_scope_gh_issue_writes_to_github(self):
        opened = " ".join(section(self.ticket, "### PR opened").split())
        for token in ("`Refs #<n>`", "`Refs PROJ-123`", "`Refs <host>/PROJ-123`", "`Refs <host>/<scope>#<n>`"):
            self.assertIn(token, opened)

        handoff = " ".join(section(self.ticket, "### The handoff").split())
        for token in ("With tracker `github-issues`:", "skip `gh issue` comments and closes",
                      'When `closeAfter` is `"pr"` and tracker is `github-issues`'):
            self.assertIn(token, handoff)

        close = " ".join(section(self.ticket, "## 5. Close").split())
        for token in ("With tracker `github-issues`:", "skip `gh issue` comments, label edits, and closes"):
            self.assertIn(token, close)

    def test_worker_uses_refs_for_non_github_and_keeps_github_trailer(self):
        link_proto = " ".join(section(self.worker, "## The link protocol").split())
        self.assertIn("On an untracked forge, check the MR/PR state", link_proto)

        orient = " ".join(section(self.worker, "## 1. Orient").split())
        self.assertIn("Skip `gh issue` commands", orient)
        self.assertIn("Tracker:", orient)

        build = " ".join(section(self.worker, "## 2. Build").split())
        for token in ('--trailer "Github-Issue:#<number>"', "omit the `Github-Issue` trailer", "`Refs PROJ-123`"):
            self.assertIn(token, build)

        open_pr = " ".join(section(self.worker, "## 3. Open the PR and watch it").split())
        for token in ("`Refs #<number>`", "`Refs PROJ-123`", "`Refs <host>/PROJ-123`",
                      "`Refs <host>/<scope>#<n>`", "**Untracked forge:**"):
            self.assertIn(token, open_pr)

    def test_workflow_docs_describe_non_github_issue_slugs_with_valid_js(self):
        self.assertNotRegex(self.workflow, r"wf\.openChild\(\{[^}]*\?")
        for text in (" ".join(self.workflow.split()), " ".join(self.codemode.split())):
            for slug in ("<owner>/<repo>#<n>", "KEY-N", "<host>/KEY-N", "<host>/<scope>#<n>"):
                self.assertIn(slug, text)


class GitlabForgeTests(unittest.TestCase):
    ticket = (SKILLS / "inspan-ticket" / "SKILL.md").read_text()
    worker = (SKILLS / "inspan-worker" / "procedure.md").read_text()
    codemode = (SKILLS / "inspan-workflow" / "codemode.md").read_text()
    config_doc = (ROOT / "docs" / "src" / "config.md").read_text()

    def flat(self, text, heading):
        return " ".join(section(text, heading).split())

    def test_the_ticket_routes_a_listed_gitlab_host_through_wf_pr_and_wf_merge(self):
        start = self.flat(self.ticket, "## 1. Start")
        for token in ("**GitHub:**", "**Tracked GitLab:**", "**Untracked forge:**", "`inspan config get forges`",
                      'kind: "gitlab"', "`<host>/<full path>`", "the MR's `iid`",
                      "`wf.pr`, `wf.merge`, `watch_pull_request` and inspan's reconcile cover it",
                      "GitLab ones `forges` does not list included",
                      "`inspan config set 'forges.\"<host>\"' '{\"kind\": \"gitlab\", \"cli\": \"glab\"}'`"):
            self.assertIn(token, start)
        self.assertIn("### Forges", self.config_doc)
        split = self.flat(self.ticket, "## 2. Read the work and split it")
        self.assertIn("`glab mr list -R https://<repo> --source-branch <name> --all`", split)

    def test_the_ticket_reads_a_gitlab_merge_request_with_glab(self):
        opened = self.flat(self.ticket, "### PR opened")
        self.assertIn("`glab mr view <iid> -R https://<repo> --output json`", opened)
        ready = self.flat(self.ticket, "### Ready to merge")
        for token in ("**Tracked GitLab:**", "`detailed_merge_status` `mergeable`", "`refs/merge-requests/<iid>/train`",
                      "projects/<enc path>/merge_requests/<iid>/pipelines",
                      "projects/<enc path>/repository/commits/<pipeline sha>/statuses?pipeline_id=<pipeline id>&per_page=100",
                      "projects/<enc path>/repository/commits/<sha>/statuses?stage=external&per_page=100",
                      "the external read keeps it from any pipeline", "Any other status from another pipeline at the head does not count", "only the external read applies",
                      "`ref` is `refs/merge-requests/<iid>/merge`, the ref a merged-results pipeline runs on",
                      "when the head is one of the `parent_ids` of its commit", "a `failed` or `canceled` one goes back to the worker", "`success`, `skipped` and `manual` pass",
                      "merge_requests/<iid>/diffs?per_page=100", "until a page holds fewer than 100", "`changes_count`", "`old_path` and `new_path`", "--no-renames", "or the GitLab path set above",
                      "in a repo with no CI there is none", "**Untracked forge:**",
                      "`state` `merged` on a tracked GitLab host", "`squash_commit_sha`"):
            self.assertIn(token, ready)
        word = self.flat(self.ticket, "### On the user's word")
        self.assertIn('`wf.merge({ repo: "<repo>", pr: <number>, head: "<sha>", method: "<merge method>" })`', word)
        self.assertIn("(a merge train on GitLab)", word)
        self.assertIn("`glab mr merge`", word)
        handoff = self.flat(self.ticket, "### The handoff")
        self.assertIn("showing `state` `merged` on a tracked GitLab host", handoff)

    def test_the_merge_wait_and_watch_cover_a_tracked_gitlab_host(self):
        wait = self.flat(self.ticket, "#### The merge wait")
        self.assertIn("on GitHub and on a tracked GitLab host", wait)
        self.assertIn("from `github` or `gitlab`", wait)
        self.assertIn("GitLab records no reason when a car leaves a train", wait)
        self.assertIn("a host `forges` does not list, or one that is neither GitHub nor GitLab", wait)
        forge = (ROOT / "src" / "codehost.rs").read_text()
        self.assertIn('Forge::Gitlab { .. } => "GitLab"', forge)
        watch = self.flat(self.ticket, "#### The merge watch")
        for token in ("(GitHub, or the tracked GitLab host and the MR's full path)",
                      "`projects/<enc path>/merge_trains/merge_requests/<iid>`, where a 404 means none",
                      "`idle`, `fresh` or `stale` is in the queue", "`merge_when_pipeline_succeeds` true is an `autoMergeRequest`",
                      "`detailed_merge_status` `mergeable` is `CLEAN`", "`opened` is `OPEN`"):
            self.assertIn(token, watch)

    def test_the_untracked_watch_recovers_on_resume_and_resets_its_auth_flag(self):
        resume = self.flat(self.ticket, "## On the link protocol")
        self.assertIn("On an untracked forge (step 1 item 3)", resume)
        self.assertIn("when `list_scheduled_tasks` shows no merge watch for it", resume)
        self.assertIn("a stop between deleting the watch and item 3 would otherwise skip", resume)
        self.assertIn("before this thread has gone on from \"On the user's word\" item 3 for it", resume)
        self.assertIn("create the merge watch again at the head the worker last named", resume)
        watch = self.flat(self.ticket, "#### The merge watch")
        moved = watch.split("**Head moved away from the head the prompt names:**", 1)[1].split("**Still open", 1)[0]
        self.assertIn('setting "Auth gate sent" back to "no" when it holds a time', moved)

    def test_the_worker_reports_a_tracked_gitlab_merge_request_with_wf_pr(self):
        link_proto = self.flat(self.worker, "## The link protocol")
        self.assertIn("GitHub or a tracked GitLab host (step 3 item 2)", link_proto)
        self.assertIn("`glab mr view <iid> --output json`", link_proto)
        self.assertIn("projects/<enc path>/merge_requests/<iid>/pipelines", link_proto)
        self.assertIn("`refs/merge-requests/<iid>/merge`", link_proto)
        self.assertIn("with the head among the `parent_ids` of its commit", link_proto)
        self.assertIn("`detailed_merge_status` (`conflict` is a conflict)", link_proto)
        self.assertNotIn("glab ci list", link_proto)
        open_pr = self.flat(self.worker, "## 3. Open the PR and watch it")
        for token in ("`git config --get remote.origin.url`", "**Tracked GitLab:**", "`inspan config get forges`", "`<host>/<full path>`",
                      "or the MR URL with `pr` left out", "`glab mr create --source-branch <branch> --target-branch main",
                      '`glab mr update <iid> --description "$(cat <file>)"`', "**Untracked forge:**",
                      "listing the host under `forges` would let inspan follow its merge requests",
                      "When T3 refuses the watch for a GitLab MR"):
            self.assertIn(token, open_pr)
        wake = self.flat(self.worker, "## 4. On a wake")
        for token in ("`glab ci trace <job id>`", "merge_requests/<iid>/notes?per_page=100&page=<n>",
                      'wf.pr({ event: "ready", repo: "<repo>"', 'wf.pr({ event: "updated", repo: "<repo>"'):
            self.assertIn(token, wake)
        follow = self.flat(self.worker, "## 5. PR delivery stage failed: follow-up PR")
        self.assertIn("`glab mr list --source-branch <name> --all`", follow)

    def test_codemode_names_the_forges_config(self):
        text = " ".join(self.codemode.split())
        self.assertIn("listed under `forges` in inspan's config", text)
        self.assertIn("`inspan config get forges`", text)
        self.assertIn("inspan config set 'forges.\"gitlab.acme.example\"'", text)


class WorkProfileTests(unittest.TestCase):
    worker = (SKILLS / "inspan-worker" / "procedure.md").read_text()
    ticket = (SKILLS / "inspan-ticket" / "SKILL.md").read_text()
    overseer = (SKILLS / "inspan-overseer" / "SKILL.md").read_text()
    slots = (SKILLS / "inspan-workflow" / "slots.md").read_text()
    setup_skill = (SKILLS / "inspan-setup" / "SKILL.md").read_text()
    interview = (SKILLS / "inspan-setup" / "references" / "interview.md").read_text()
    globals_md = (ROOT / "docs" / "src" / "globals.md").read_text()
    config_md = (ROOT / "docs" / "src" / "config.md").read_text()
    slots_rs = (ROOT / "src" / "slots.rs").read_text()
    catalog_rs = (ROOT / "src" / "catalog.rs").read_text()

    def flat(self, text, heading=None):
        return " ".join((section(text, heading) if heading else text).split())

    def rust_list(self, name):
        m = re.search(rf"const {name}: &\[&str\] =\s*&\[([^\]]*)\]", self.slots_rs)
        return re.findall(r'"([^"]+)"', m.group(1))

    def test_the_worker_hands_the_review_skill_its_model_and_args(self):
        review = self.flat(self.worker, "### Independent review")
        for token in ("`git diff --name-only <base>`", "`git ls-files --others --exclude-standard`",
                      'await wf.slot("review", { files })', "`await wf.pick({ pool, avoidDriver, avoidFamily })`",
                      "passing `avoidDriver` and `avoidFamily` only when the selection carries them",
                      "When `models.reviewer` is a list, `model` is the entry inspan chose",
                      "`provider=<instanceId> model=<model>`", "`effort=<value>`",
                      "**`args` set:** append it, as it is, after any model arguments",
                      "**`model` and `args` both `null`:** no arguments",
                      "for `invoke: \"skill\"`, as the Skill tool's `args`",
                      "`Arguments: <arguments>` as the first line of its text",
                      "is **No reviewer** below, whatever `model` holds",
                      "a `problem` on it (such as an effort the model does not offer)",
                      "A `modelSelection` of `null` means T3 does not offer the reviewer's model"):
            self.assertIn(token, review)

    def test_the_worker_drafts_the_pr_description_before_the_review(self):
        review = self.flat(self.worker, "### Independent review")
        draft = review.index("Draft the PR description before the review")
        self.assertLess(draft, review.index("Run the skill on this branch"))
        self.assertIn("Its PR description is the draft, passed to the reviewer whole.", review)
        self.assertIn("never code not to read", review)
        self.assertIn("Finish the PR description from the review's draft", self.flat(self.worker, "## 3. Open the PR and watch it"))

    def test_the_ticket_resolves_and_passes_each_prs_profile(self):
        split = self.flat(self.ticket, "## 2. Read the work and split it")
        for token in ("**work profile**", "`profile:<name>` label", 'profile: { name, source: "link" }',
                      'await wf.slot("models", { files: [<expected paths>] })', "`Profile: <name>`",
                      'await wf.slot("models", { profile: "<name>" })', "go on without it",
                      "`split.markdown` is the only place the split names models, reviewers and publishing passes",
                      "Never list them again from `wf.slot`"):
            self.assertIn(token, split)
        self.assertNotIn('wf.slot("passes", { profile })', split)
        self.assertNotIn("the review skill's default", split)
        launch = self.flat(self.ticket, "## 3. Launch a worker")
        self.assertIn('await wf.slot("models", { profile })', launch)
        self.assertIn("wf.openChild({ role: \"worker\", label, issue, parentIssue, part, profile, plan, pr })", launch)
        self.assertIn("Profile: <the PR's work profile", self.ticket)

    def test_the_overseer_passes_a_named_profile_to_each_launch(self):
        text = self.flat(self.overseer)
        self.assertIn("wf.launchTicket({ issue: url, model, effort, profile })", text)
        self.assertIn('wf.slot("models", { repo, profile })', text)
        self.assertIn('issue: "<owner>/<repo>#<n>", profile })', text)

    def test_slots_md_covers_profiles_routes_reviewer_and_review_args(self):
        text = self.flat(self.slots)
        self.assertIn("## Work profiles", self.slots)
        self.assertIn("### The review slot's model and arguments", self.slots)
        for token in ('`"argument"`, `"link"`, `"parent"` or `"route"`', "`matchedPaths`", "`avoidDriver`",
                      'await wf.slot("review", { files })', "`inspan slots [--repo <dir>] [--json] [--no-t3] [--profile <name>]"):
            self.assertIn(token, text)

    def test_the_docs_name_every_schema_key_the_resolver_accepts(self):
        self.assertEqual(self.rust_list("MODEL_ROLES"), ["ticket", "worker", "reviewer"])
        for doc in (self.slots, self.config_md):
            for key in self.rust_list("PROFILE_KEYS"):
                self.assertIn(f"`{key}`", doc)
            for key in ("`profiles`", "`routes`", "`args`", "reviewer"):
                self.assertIn(key, doc)
        for key in ("profiles", "routes"):
            self.assertIn(key, self.rust_list("TOP_KEYS"))

    def test_the_globals_doc_matches_the_shipped_profile_api(self):
        text = self.flat(self.globals_md)
        for method in ("wf.launchTicket", "wf.dispatch", "wf.init", "wf.join", "wf.openChild"):
            self.assertRegex(self.catalog_rs, rf"{re.escape(method)}\(input: \{{[^}}]*profile\?: string")
        self.assertIn("`wf.launchTicket`, `wf.dispatch`, `wf.init`, `wf.join` and `wf.openChild` take an optional `profile`",
                      text)
        self.assertIn("avoidDriver?: string; avoidFamily?: string; avoidDrivers?: string[]; avoidFamilies?: string[]; needs?: string[] }",
                      self.catalog_rs)
        self.assertIn("`wf.pick({ pool, avoidDriver?, avoidFamily?, avoidDrivers?, avoidFamilies?, needs? })`", text)
        self.assertIn("profile ${string}", self.catalog_rs)
        self.assertIn("`modelSource` is `profile <name>`", text)
        self.assertIn("`wf.slot(name, { repo?, instance?, skills?, files?, profile?, avoidFamilies?, avoidDrivers? })`",
                      text)
        self.assertIn("avoidFamilies?: string[]; avoidDrivers?: string[] }", self.catalog_rs)
        self.assertIn("`wf.slots({ repo?, instance?, skills?, files?, profile? })`", text)
        self.assertIn("`{ pool, avoidDriver, pick }`", text)

    def test_setup_interviews_the_reviewer_model_args_and_profiles(self):
        interview = self.flat(self.interview)
        self.assertIn("## Profiles", self.interview)
        for token in ("**Model reviewer.**", '"review": {"skill": "<full name>", "args": "<arguments>"}',
                      "`worker` and `reviewer` the same way", "write with `--unset models.reviewer`",
                      "goes in the repository's `.inspan.json`", "go in the user `workflow.json`",
                      '`"profiles": {"<name>": null}` deletes that profile', "`profile:<name>`"):
            self.assertIn(token, interview)
        setup = self.flat(self.setup_skill)
        self.assertIn("`profiles` by name, where `null` deletes a profile", setup)
        self.assertIn("`models.reviewer`, `profiles.<name>`, `profiles` and `routes`", setup)

    def test_autonomous_merge_routes_through_inspan_merger(self):
        merger = self.flat((SKILLS / "inspan-merger" / "SKILL.md").read_text())
        ticket = self.flat((SKILLS / "inspan-ticket" / "SKILL.md").read_text())
        worker = self.flat((SKILLS / "inspan-worker" / "procedure.md").read_text())
        slots = self.flat(self.slots)
        self.assertIn("Reviewed with review-loop:", merger)
        self.assertIn("isCrossRepository", merger)
        self.assertIn("wf.merge", merger)
        self.assertIn("ESCALATE TO HUMAN", merger)
        self.assertIn("RETURN TO WORKER", merger)
        self.assertIn("inspan-merger", ticket)
        self.assertIn('gate: "never"', ticket)
        self.assertIn("inspan-merger", slots)
        self.assertIn("filing a tracked follow-up issue", worker)
        self.assertIn("credit restrictions", worker)

    def test_agent_pr_authorship_is_enforced_across_skills_and_docs(self):
        worker = self.flat((SKILLS / "inspan-worker" / "procedure.md").read_text())
        merger = self.flat((SKILLS / "inspan-merger" / "SKILL.md").read_text())
        ticket = self.flat((SKILLS / "inspan-ticket" / "SKILL.md").read_text())
        globals_doc = self.flat(self.globals_md)
        app_doc = self.flat((ROOT / "docs" / "src" / "github-app.md").read_text())

        for token in ("App-routed `gh pr create`", "Never use T3's `pull_request_create` tool",
                      "`expectedAuthor` vs `actualAuthor`", "On non-routed GitHub repositories",
                      "inspan github-app token --repo <owner>/<name> --read-only >/dev/null",
                      "INSPAN_REQUIRE_GITHUB_APP=1 gh pr create --repo <owner>/<name>",
                      "`GH_TOKEN`, `GITHUB_TOKEN`, and `GH_REPO` are unset", "X-OAuth-Scopes", "inconclusive",
                      "`superseded`:", "stop before creating the PR and send a `blocker`"):
            self.assertIn(token, worker)
        self.assertGreaterEqual(worker.count("`superseded`:"), 2, "both opened and ready must document superseded")
        self.assertIn("App-routed `gh pr create`", merger)
        self.assertIn("configured GitHub App's bot", merger)
        for token in ("--json author,state,isDraft,headRefOid",
                      "explicitly authorizes workers to open PRs with App-routed `gh pr create`",
                      "The user explicitly requests App-routed `gh pr create`",
                      "verify `author` is the configured App bot before opening any merge gate"):
            self.assertIn(token, ticket)
        self.assertIn("expectedAuthor", self.catalog_rs)
        self.assertIn("actualAuthor", self.catalog_rs)
        self.assertIn('| \\"superseded\\"', self.catalog_rs)
        self.assertIn("expectedAuthor", globals_doc)
        self.assertIn("## Pull request authorship", (ROOT / "docs" / "src" / "github-app.md").read_text())
        self.assertIn("pull_request_create", app_doc)

        checked_src = [ROOT / "src" / name for name in
                       ("wf_pr.rs", "github_app.rs", "github_host.rs", "codehost.rs", "catalog.rs")]
        for path in [*ROLE_FILES, *checked_src]:
            text = path.read_text()
            for identity in ("ottoops-agents", "potto007"):
                self.assertNotIn(identity, text, f"{path.relative_to(ROOT)} hardcodes {identity}")

    def test_known_jira_map_recovers_before_a_serial_split(self):
        step = self.flat(self.ticket, "## 2. Read the work and split it")
        self.assertIn("the brief or your ticket read identifies a map", step)
        self.assertIn("A standalone Jira ticket keeps the usual procedure", step)
        maps = self.flat(self.ticket, "### Jira map runs")
        offer, answer = maps.split("2. **The answer.**")
        self.assertIn("flow is disabled or `launch` is `off`", offer)
        self.assertIn("trusted browse URL", offer)
        self.assertIn("site and context path", offer)
        self.assertIn("Never guess a site from a bare key", offer)
        self.assertIn("`trackers.jira`", offer)
        self.assertIn("epicRun.unread", offer)
        self.assertIn("Direct connector reads leave Inspan's cache unchanged", offer)
        self.assertIn("open no connector requests", offer)
        self.assertIn("only for requests you receive", offer)
        self.assertIn("map, backlink search and children", offer)
        self.assertIn("signed-in Jira CLI or an upstream with its adapter under `trackers.sites`", offer)
        self.assertIn("Project routing cannot fix a Jira read", offer)
        self.assertIn("`membershipConfirmed` is `false`", offer)
        self.assertIn("`missing`", offer)
        self.assertNotRegex(offer, r"When it throws.{0,120}write the split")
        recovery = offer.index('options: ["retry", "split serially", "stop"]')
        self.assertLess(recovery, offer.index('options: ["start run", "split serially"]'))
        self.assertIn("Retry launches no children, writes nothing to Jira and grants no approval", offer)
        self.assertIn("on every retry, discover the map, then call `await wf.flow.preview({ epic })`", offer)
        self.assertNotIn("wf.flow.start(", offer)
        self.assertIn("Ask for fresh approval on success", answer)
        retry = answer.partition("Otherwise clear")[0]
        self.assertIn('On a `"retry"` reply', retry)
        self.assertIn("wf.flow.runs()", retry)
        self.assertIn("wf.cards()", retry)
        self.assertIn("keep its gate open", retry)
        self.assertIn("explicit approval call `await wf.flow.start({ epic, membership })`", answer)
        self.assertNotIn('epic: "<key or browse URL>"', maps)

    def test_jira_map_is_discovered_before_its_preview_and_again_before_a_late_start(self):
        maps = self.flat(self.ticket, "### Jira map runs")
        offer, answer = maps.split("2. **The answer.**")
        self.assertIn("Call `await wf.flow.discover({ epic })`", offer)
        self.assertIn("It starts nothing and approves nothing", offer)
        self.assertLess(offer.index("wf.flow.discover({ epic })"), offer.index("**Successful preview.**"))
        waiting, incomplete, complete = (offer.index(f"- `{s}`:") for s in ("waiting", "incomplete", "complete"))
        self.assertIn("end the turn", offer[waiting:incomplete])
        self.assertIn("then discover again", offer[waiting:incomplete])
        self.assertIn("`waitsOn`", offer[waiting:incomplete])
        self.assertRegex(offer[incomplete:complete], r"Only after the user's `\"retry\"`, pass `retry: true`")
        self.assertIn(
            "discover the map as below first, with `retry: true` once the user has corrected what failed. "
            "Then ask for **Retry**",
            offer,
        )
        self.assertIn("with `retry: true` on its first discovery", answer.partition("For other answers")[0])
        start = answer[answer.index('- `"start run"`'):answer.index('- `"split serially"`')]
        self.assertLess(start.index("discover again until `complete`"), start.index("wf.flow.start("))
        self.assertIn("for the previewed `membership` alone", start)
        self.assertIn("return to item 1 for a new preview and approval", start)

    def test_jira_map_checks_the_offer_and_matching_destinations(self):
        offer = self.flat(self.ticket, "### Jira map runs").split("2. **The answer.**")[0]
        self.assertRegex(offer, r"`card: null`.*?wf\.flow\.runs\(\).*?wf\.cards\(\).*?before waiting")
        self.assertIn("no `card` field means no offer will follow", offer)
        self.assertIn("**Retry** for a failed preview or partial read", offer)
        self.assertIn("complete read, reopen **Preview run…**", offer)
        self.assertIn("cannot change the card's project", offer)
        self.assertIn("Never bypass the card with a direct start", offer)
        self.assertIn("Close empty offer", offer)
        self.assertIn("every `unrouted` child", offer)
        self.assertIn("`skipped`", offer)
        self.assertIn("every child sharing the map's site and key prefix", offer)
        self.assertIn("confirm they all belong in that project", offer)
        self.assertIn("Never infer a blanket route from the current checkout", offer)
        self.assertIn("explicit routing decision", offer)
        self.assertIn("same `project` for preview and approved start", offer)
        self.assertLess(offer.index("`unrouted`"), offer.index("`start` and `wait` are both empty"))

    def test_inspan_ticket_covers_jira_map_watcher_protocol_and_approvals(self):
        ticket_raw = (SKILLS / "inspan-ticket" / "SKILL.md").read_text()
        ticket = self.flat(ticket_raw)
        self.assertIn("### Jira map runs", ticket_raw)
        self.assertIn("[Jira map runs](#jira-map-runs)", ticket)
        for token in (
            "wf.flow.retry",
            "wf.flow.drop",
            "wf.jira.answer",
            "blockerDropped",
            "Unapproved",
            "unresolved",
            "Launch failed",
            "stalled",
            "Keep the map open until every child has an outcome someone accounted for",
            "keep only **one** `map_decision` gate open at a time",
            "keep the map open until every child (including still-running tickets, unlaunched children, outside candidates, and children whose Jira status was unverified) has an accounted-for disposition",
            "**check `await wf.flow.runs()` first** on every terminal report",
            "ambiguous reference",
            "Comments, status transitions and closes on Jira follow the tracker's approvals",
            "Never substitute `gh issue close`, `gh issue comment`, `gh issue edit`, or `wf.issueStatus` for a Jira comment, transition or close",
        ):
            self.assertIn(token, ticket, f"inspan-ticket/SKILL.md missing Jira map rule: {token}")
        adr = ROOT / "docs" / "adr" / "0081-report-a-jira-map-run-to-its-watcher.md"
        self.assertTrue(adr.exists(), "ADR 0081 must exist")
        self.assertIn("status: accepted", adr.read_text())

    def test_ticket_checks_existing_open_prs_and_mrs_before_claiming_splitting_or_launching(self):
        raw = (SKILLS / "inspan-ticket" / "SKILL.md").read_text()
        step2 = section(raw, "## 2. Read the work and split it")
        step3 = section(raw, "## 3. Launch a worker")
        flat2 = self.flat(step2)
        flat3 = self.flat(step3)

        # Must run before epic runs, split writing, and claiming the issue.
        check_pos = step2.index("### Check for existing open PRs or MRs")
        self.assertLess(check_pos, step2.index("An **epic** is a GitHub issue"))
        self.assertLess(check_pos, step2.index("Write the split:"))
        self.assertLess(check_pos, step2.index("gh issue comment"))

        # GitHub paginated sub-issues + open PRs + paginated GraphQL closing/cross-reference queries with balanced braces.
        self.assertIn('gh api --paginate "repos/<repo>/issues/<n>/sub_issues?per_page=100"', flat2)
        self.assertIn('gh api --paginate "repos/<owner>/<name>/pulls?state=open&per_page=100"', flat2)
        check_sec = section(step2, "### Check for existing open PRs or MRs")
        queries = re.findall(r"query='([^']+)'", check_sec)
        self.assertGreaterEqual(len(queries), 2, "expected paginated closing-PR and cross-ref GraphQL queries")
        for query in queries:
            depth = 0
            for ch in query:
                if ch == "{":
                    depth += 1
                elif ch == "}":
                    depth -= 1
                    self.assertGreaterEqual(depth, 0, f"unmatched closing brace in query: {query}")
            self.assertEqual(depth, 0, f"unbalanced braces in query: {query}")
            self.assertIn("pageInfo { hasNextPage endCursor }", query)
            self.assertIn("$endCursor: String", query)
        joined_queries = "\n".join(queries)
        for field in ("closedByPullRequestsReferences", "CROSS_REFERENCED_EVENT", "isDraft", "state",
                      "isCrossRepository", "author { login }", "repository { nameWithOwner }"):
            self.assertIn(field, joined_queries)
        self.assertIn("gh api graphql --paginate", flat2)
        self.assertIn("Keep every PR whose `state` is `OPEN`", flat2)

        # GitLab paginated open MRs + related/closing MRs (never invalid `glab mr list --state`).
        self.assertNotIn("glab mr list -R https://<repo> --state", flat2)
        for token in ('glab api --hostname <host> --paginate "projects/<enc path>/merge_requests?state=opened&per_page=100"',
                      "glab api --hostname <host> --paginate \"projects/<enc path>/issues/<n>/related_merge_requests?per_page=100\"",
                      "glab api --hostname <host> --paginate \"projects/<enc path>/issues/<n>/closed_by?per_page=100\"",
                      '"opened"', "work_in_progress", "Incomplete or failed reads:", "sub-issue discovery"):
            self.assertIn(token, flat2)

        # Ownership exemption, gate options, post-approval rechecks (never skipping reread), Status deferral, and pre-launch recheck.
        for token in ("only ignore an open PR/MR that is owned by an active board ticket for this particular issue",
                      'gate: "existing_pr"', '"review PR"', '"reference PR"', '"proceed separately"', '"close"',
                      "number, URL, draft or ready state, and author",
                      "Once split approval arrives, always re-run",
                      "exempt only the individual PR/MR repo+number(s) the user already explicitly approved",
                      "defers moving the issue's Status to In progress"):
            self.assertIn(token, flat2)
        epic_sec = self.flat(section(step2, "### Epic runs"))
        self.assertGreaterEqual(
            epic_sec.count("re-run [Check for existing open PRs or MRs](#check-for-existing-open-prs-or-mrs)")
            + epic_sec.count("re-running [Check for existing open PRs or MRs](#check-for-existing-open-prs-or-mrs)"),
            3,
            "initial 'start run', 'split serially', and cancelled-run paths must all re-run the open PR/MR check",
        )
        self.assertIn("allowOpenPrs", epic_sec)
        self.assertIn("Re-run the open PR/MR check", flat3)
        self.assertIn("`existing_pr` gate", flat3)


if __name__ == "__main__":
    unittest.main()
