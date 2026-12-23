import { describe, expect, it } from "vitest";
import type { FlowTicket } from "../api/generated/FlowTicket";
import type { RunEntry } from "../api/generated/RunEntry";
import { card, exceptionCard, flowView } from "../test/fixtures";
import { at, blocked, capacity, issue, ref, run, wait } from "../test/flow";
import { node } from "../test/tickets";
import {
  ACTOR_SAYS,
  blockedFacts,
  applySaid,
  capacityRows,
  blockerSegs,
  cancelSays,
  childWait,
  dueOf,
  executionNote,
  fileConflictDetail,
  heldSays,
  hotBlocked,
  memberNote,
  memberWait,
  openPrMeta,
  prLinkLabel,
  runConflicted,
  prStackDetail,
  readyCount,
  readyFacts,
  readyWhy,
  refText,
  runCounts,
  runLeft,
  runName,
  runNames,
  runPrompt,
  runDecision,
  runStuck,
  slotFrees,
  slotlessLine,
  slotReason,
  slotsLine,
  slotsShort,
  sortRuns,
  triageOf,
  triageTitle,
  waitLinks,
  waitSentence,
  waitTone,
  watcherAsks,
  type MemberWait,
  type Seg,
} from "./queue";

const segText = (s: Seg) => (typeof s === "string" ? s : "pr" in s ? prLinkLabel(s.pr, s.home) : refText(s.ref, s.home, s.near));
const text = (segs: readonly Seg[] | null) => (segs ?? []).map(segText).join("");

describe("flow queue helpers", () => {
  it("shortens a ref in its own repository only", () => {
    expect(refText(ref(4), "acme/widgets")).toBe("#4");
    expect(refText(ref(4), "ACME/Widgets")).toBe("#4");
    expect(refText(ref(4, "acme/gizmo"), "acme/widgets")).toBe("gizmo#4");
    expect(refText(ref(4), null)).toBe("widgets#4");
  });

  it("states unblockers and the milestone due date", () => {
    expect(readyFacts(issue(1))).toEqual([]);
    const i = issue(1, { priority: "high", unblockedBy: [ref(2), ref(3, "acme/gizmo")], milestone: { title: "M1", dueOn: "2026-12-09T00:00:00Z" } });
    expect(readyFacts(i).map((f) => text(f))).toEqual(["unblocked by #2, gizmo#3", "M1 · due Dec 9"]);
    expect(dueOf(issue(1, { milestone: { title: "M2", dueOn: null } }))).toBe("M2");
  });

  it("qualifies a ref with its owner when another owner has a repository of the same name", () => {
    expect(refText(ref(7, "other/widgets"), "acme/widgets")).toBe("other/widgets#7");
    expect(refText(ref(7, "acme/widgets"), "other/widgets")).toBe("acme/widgets#7");
    expect(refText(ref(7, "acme/gizmo"), "other/widgets")).toBe("gizmo#7");
  });

  it("says who acts and when each wait moves on, in the server's words", () => {
    const off = wait("manual", [], { next: "a person launches it from Plan work." });
    expect(waitSentence(off)).toBe("Waits until a person launches it from Plan work.");
    expect(waitSentence(wait("starts", [], { next: "the next flow pass launches it while a slot stays free" }))).toBe("Moves on when the next flow pass launches it while a slot stays free.");
    expect(waitSentence(wait("launching", [], { next: "its launch is under way" }))).toBe("Its launch is under way.");
    expect(ACTOR_SAYS.person).toBe("You act");
    expect([waitTone(off), waitTone(wait("runStarts")), waitTone(wait("blocker")), waitTone(wait("conflict"))]).toEqual(["act", "next", "hold", "hold"]);
  });

  it("lists what to open for a wait once each, leaving out the issue's own row", () => {
    const w = wait("queued", [at.card("c2"), at.issue(1), at.issue(2), at.run("r1"), at.card("c2"), at.setting("maxTicketsTotal")], { advisory: [at.issue(3, "acme/gizmo"), at.issue(1)] });
    expect(waitLinks(w, issue(1))).toEqual({
      links: [{ kind: "card", id: "c2" }, { kind: "issue", ref: { repo: "acme/widgets", number: 2, label: "widgets#2", url: "https://github.com/acme/widgets/issues/2" }, self: false }, { kind: "run", id: "r1", state: "active" }, { kind: "setting", key: "maxTicketsTotal" }],
      advisory: [{ repo: "acme/gizmo", number: 3, label: "gizmo#3", url: "https://github.com/acme/gizmo/issues/3" }],
    });
    const mine = wait("external", [at.issue(1)], { actor: "person" });
    expect(waitLinks(mine, issue(1)).links).toEqual([{ kind: "issue", ref: { repo: "acme/widgets", number: 1, label: "widgets#1", url: "https://github.com/acme/widgets/issues/1" }, self: true }]);
  });

  it("names the owner when two shown refs share a repo name and number", () => {
    const facts = blockedFacts(blocked(9, { repo: "acme/gizmo", label: "gizmo#9", blockers: [ref(7, "acme/widgets"), ref(7, "other/widgets")] }));
    const shown = facts.map((f) => f.map(segText).join(""));
    expect(shown).toContain("blocked by acme/widgets#7, other/widgets#7");
    const stacked = blockedFacts(blocked(9, { repo: "acme/gizmo", label: "gizmo#9", blockers: [ref(7, "other/widgets")], prStack: [{ ...ref(7, "acme/widgets"), branch: "feat/b", baseBranch: "feat/a", pr: 11, basePr: 10, part: "2/2" }] }));
    const said = stacked.map((f) => f.map(segText).join(""));
    expect(said.join(" | ")).toMatch(/blocked by other\/widgets#7.*stacked on acme\/widgets#7/);
    expect(refText(ref(5, "acme/widgets"), "acme/gizmo", [ref(5, "other/widgets")])).toBe("acme/widgets#5");
    expect(refText(ref(5, "other/widgets"), "acme/gizmo", [ref(5, "acme/widgets")])).toBe("other/widgets#5");
    expect(refText(ref(5, "acme/widgets"), "acme/gizmo", [ref(9, "acme/tools")])).toBe("widgets#5");
  });

  it("sums the ready queue by who acts", () => {
    const queue = [issue(1, { wait: wait("offered") }), issue(2, { wait: wait("starts") }), issue(3, { wait: wait("flowFull") }), issue(4)];
    expect(readyWhy(queue)).toBe("4 · 1 needs you, 1 starts next, 2 waiting");
    expect(readyWhy([issue(1, { wait: wait("offerNext") }), issue(2, { wait: wait("queued") })])).toBe("2 · 1 offered next, 1 waiting");
    expect(readyWhy([issue(1, { wait: wait("runStarts") }), issue(2, { wait: wait("offerNext") })])).toBe("2 · 1 starts next, 1 offered next");
    expect(readyWhy([])).toBe("");
  });

  it("names free flow slots and the launch mode from the capacity breakdown", () => {
    expect(slotsLine(flowView({ capacity: capacity(), launch: null }))).toBe("1 of 2 flow slots free · launch: ask");
    expect(slotsShort(flowView({ capacity: capacity({ free: 0 }) }))).toBe("0 of 2 free");
    expect(slotsLine(flowView({ free: 0, maxTickets: 1, active: 1, launch: "auto" }))).toBe("0 of 1 flow slot free · launch: auto");
  });

  it("says which limit holds the queue below its own room", () => {
    expect(heldSays(capacity({ flow: { used: 8, cap: 8, free: 0 }, free: 0, heldBy: "flow" }))).toBe("The flow limit is full: 8 of 8 flow slots are in use, so the queue launches nothing until a flow ticket finishes, is paused or stays idle for 120 minutes.");
    expect(heldSays(capacity({ flow: { used: 3, cap: 8, free: 5 }, free: 2, heldBy: "tickets" }))).toBe("The ticket cap leaves room for only 2 more tickets, fewer than the 5 the flow limit leaves.");
    expect(heldSays(capacity({ flow: { used: 3, cap: 8, free: 5 }, free: 1, heldBy: "execution" }))).toBe("The execution slots leave room for only 1 more ticket, fewer than the 5 the flow limit leaves.");
    expect(heldSays(capacity())).toBe("The flow limit leaves 1 free, and the global caps have room for them.");
  });

  it("names what frees a flow slot under the limits in force", () => {
    const full = (used: number, idleReleaseMinutes: number) => slotFrees(capacity({ flow: { used, cap: 2, free: 0 }, idleReleaseMinutes }));
    expect(full(2, 120)).toBe("a flow ticket finishes, is paused or stays idle for 120 minutes");
    expect(full(2, 1)).toBe("a flow ticket finishes, is paused or stays idle for 1 minute");
    expect(full(2, 0)).toBe("a flow ticket finishes or is paused");
    expect(full(4, 120)).toBe("3 flow tickets finish, are paused or stay idle for 120 minutes");
    expect(full(4, 0)).toBe("3 flow tickets finish or are paused");
  });

  it("mentions the idle limit in the counted notes only while it releases slots", () => {
    const notes = (idleReleaseMinutes: number) => {
      const c = capacity({ idleReleaseMinutes });
      return [capacityRows(c, "auto").find((r) => r.key === "flow.maxTickets")!.note, executionNote(c)];
    };
    for (const note of notes(120)) expect(note).toContain("idle past flow.idleReleaseMinutes");
    for (const note of notes(0)) expect(note).not.toMatch(/idle/i);
  });

  it("gives each uncounted ticket a reason and sums them, unknown ones included", () => {
    const t = (uncounted?: string) => ({ ...ref(1), thread: null, link: null, ...(uncounted ? { uncounted } : {}) }) as FlowTicket;
    expect(["idle", "paused", "watchesRun", "notInFlow", "pullRequest", "snoozed"].map((u) => slotReason(t(u)))).toEqual([
      "idle past the limit",
      "paused",
      "watching a run",
      "not in the flow",
      "for a pull request",
      "takes no slot",
    ]);
    expect(slotReason(t())).toBeNull();
    expect(slotlessLine([t()])).toBeNull();
    expect(slotlessLine([t(), t("watchesRun")])).toBe("1 open ticket takes no slot: watching a run.");
    expect(slotlessLine([t("idle"), t("idle")])).toBe("2 open tickets take no slot: idle past the limit.");
    expect(slotlessLine([t("paused"), t("idle"), t(), t("idle"), t("snoozed")])).toBe("4 open tickets take no slot: 2 idle past the limit, 1 paused, 1 for another reason.");
    expect(slotlessLine([t("snoozed")])).toBe("1 open ticket takes no slot.");
  });

  it("breaks the capacity down row by row with what each number counts", () => {
    const rows = capacityRows(capacity({ pendingLaunches: 1, offers: 2, runs: [{ id: "r1", state: "paused", slots: 2, busy: 2, free: 0 }] }), "auto");
    expect(rows.map((r) => [r.term, r.value])).toEqual([
      ["Free flow slots", "1"],
      ["Launch mode", "auto"],
      ["Flow limit", "1 of 2 used, 1 free"],
      ["In line", "1 launch under way · 2 launch cards open · 2 ready issues the flow may launch"],
      ["Run r1", "2 of 2 busy, 0 free, paused"],
    ]);
    expect(rows.every((r) => r.note.length > 0)).toBe(true);
    expect(rows.filter((r) => r.full).map((r) => r.key)).toEqual(["run:r1"]);
  });

  it("explains every kind of blocker", () => {
    expect(blockerSegs(blocked(1))).toBeNull();
    expect(text(blockerSegs(blocked(1, { external: true })))).toBe("blocked: external");
    expect(text(blockerSegs(blocked(1, { blockers: [ref(2)], moreBlockers: true })))).toBe("blocked by #2, and more");
    expect(text(blockerSegs(blocked(1, { moreBlockers: true })))).toBe("blocked by more than GitHub lists");
    expect(text(blockerSegs(blocked(1, { blockedLabel: true })))).toBe("labelled blocked (no blocker linked)");
    const stacked = blocked(1, {
      blockers: [ref(2), ref(5)],
      prStack: [{ ...ref(2), branch: "feat/b", baseBranch: "feat/a", pr: 11, basePr: 10, part: "2/3" }],
      fileConflicts: [{ ...ref(6), files: ["a.rs", "b.rs", "c.rs", "d.rs"] }],
      unresolved: ["acme/x#1"],
    });
    expect(text(blockerSegs(stacked))).toBe(
      "blocked by #5; stacked on #2 (feat/b (PR #11) on feat/a (PR #10) · part 2/3); file conflict with #6 (a.rs, b.rs, c.rs (+1 more)); unresolved: acme/x#1",
    );
    const withPrs = blocked(1, {
      openPrs: [
        { repo: "acme/widgets", number: 42, url: "https://github.com/acme/widgets/pull/42", draft: true, author: "contributor", title: "WIP fix" },
        { repo: "acme/tools", number: 9, url: "https://github.com/acme/tools/pull/9", draft: false, author: null },
      ],
    });
    expect(text(blockerSegs(withPrs))).toBe("open PR #42 (draft by @contributor), PR acme/tools#9 (ready)");
    expect(openPrMeta({ draft: true, author: "alice" })).toBe("draft by @alice");
    expect(openPrMeta({ draft: false, author: null })).toBe("ready");
    expect(prLinkLabel({ repo: "acme/widgets", number: 42 }, "acme/widgets")).toBe("PR #42");
    expect(prLinkLabel({ repo: "acme/tools", number: 9 }, "acme/widgets")).toBe("PR acme/tools#9");
  });

  it("includes open PR wait targets once each", () => {
    const pr = at.pr(42, { draft: true, author: "alice", title: "WIP" });
    const w = wait("openPr", [pr, pr]);
    expect(waitLinks(w, issue(1)).links).toEqual([
      { kind: "pr", pr: { repo: "acme/widgets", number: 42, url: "https://github.com/acme/widgets/pull/42", draft: true, author: "alice", title: "WIP" } },
    ]);
  });

  it("describes stacked PRs and file conflicts", () => {
    expect(prStackDetail({ ...ref(1), baseBranch: "main", basePr: 3 })).toBe("branch main (PR #3)");
    expect(prStackDetail({ ...ref(1), branch: "feat/x" })).toBe("branch feat/x");
    expect(prStackDetail({ ...ref(1), pr: 4 })).toBe("PR #4");
    expect(prStackDetail({ ...ref(1), basePr: 4 })).toBe("stacked on PR #4");
    expect(fileConflictDetail([])).toBe("");
    expect(fileConflictDetail(["a", "b"], 3)).toBe("a, b");
  });

  it("marks blocked issues held by the top bottleneck", () => {
    const v = flowView({ topBottleneck: { issueId: "acme/widgets#2", initiativeId: "", directCount: 1, directIssues: [], transitiveCount: 1, transitiveIssues: [], crossScopeIssues: [] } });
    expect(hotBlocked(v, blocked(1, { blockers: [ref(2)] }))).toBe(true);
    expect(hotBlocked(v, blocked(1, { blockers: [ref(3)] }))).toBe(false);
  });

  it("counts the flow queue's ready list, the same list the pane shows", () => {
    expect(readyCount(null)).toBe(0);
    expect(readyCount(flowView({ enabled: false, queue: [issue(1)] }))).toBe(0);
    expect(readyCount(flowView({ queue: [issue(1), issue(2)] }))).toBe(2);
    expect(readyCount(flowView({ queue: [issue(1)], graph: { nodes: [node(1, null, { ready: true }), node(2, null, { ready: true })], edges: [], warnings: [] } }))).toBe(1);
  });
});

describe("flow run helpers", () => {
  it("lists open runs first, then finished runs newest first", () => {
    expect(sortRuns([run("r1", "done"), run("r2", "active"), run("r3", "cancelled"), run("r4", "paused")]).map((r) => r.id)).toEqual(["r2", "r4", "r3", "r1"]);
  });

  it("names lanes and epics", () => {
    const v = flowView({ graph: { nodes: [node(7, null)], edges: [], warnings: [] } });
    expect(runName({ kind: "lane", lane: "b" }, v)).toBe("lane b");
    expect(runName({ kind: "epic", epic: "acme/widgets#7" }, v)).toBe("epic widgets#7");
    expect(runName({ kind: "epic", epic: "acme/widgets#8" }, v)).toBe("epic acme/widgets#8");
  });

  it("names a run by its full epic id only when another run shares its short name", () => {
    const v = flowView({ graph: { nodes: [node(7, null), { ...node(7, null), id: "beta/widgets#7", repo: "beta/widgets" }], edges: [], warnings: [] } });
    const runs = [run("a", "active", { target: { kind: "epic", epic: "acme/widgets#7" } }), run("b", "done", { target: { kind: "epic", epic: "beta/widgets#7" } }), run("c", "active")];
    expect([...runNames(runs, v)]).toEqual([
      ["a", "epic acme/widgets#7"],
      ["b", "epic beta/widgets#7"],
      ["c", "lane a"],
    ]);
    expect(runNames([runs[0]!, run("d", "done", { target: { kind: "epic", epic: "ACME/widgets#7" } })], v).get("a")).toBe("epic widgets#7");
  });

  it("names the next event a run waits for", () => {
    const m = (n: number, status: string, over: Record<string, unknown> = {}) => ({ ...ref(n), id: `acme/widgets#${n}`, title: "", status, why: "", ...over });
    const at = (members: ReturnType<typeof m>[], slots = 1, starts: ReturnType<typeof ref>[] = []) => runPrompt(run("r", "active", { slots, members }), "ask", starts);
    expect(runPrompt(run("r", "paused", { members: [m(1, "ready")] }), "ask", [])).toEqual({ next: null, need: "Resume to launch more." });
    expect(runPrompt(run("r", "paused", { members: [m(1, "ready")] }), "off", [])).toEqual({ next: null, need: "Enable launches and resume." });
    expect(at([m(1, "ready"), m(2, "ready"), m(3, "ready")], 2, [ref(3), ref(1)]).next).toBe("widgets#3 and widgets#1 launch.");
    expect(at([m(1, "running"), m(2, "ready")]).next).toBe("A ready issue takes the next free run slot.");
    expect(runPrompt(run("r", "active", { slots: 2, members: [m(1, "ready"), m(2, "ready")] }), "ask", [ref(1), ref(2)], true).next).toBe("Queue order as slots free up. File conflicts may delay launches.");
    expect(runPrompt(run("r", "active", { slots: 1, members: [m(1, "ready")] }), "ask", [], true).next).toBe("Queue order as slots free up. File conflicts may delay launches.");
    expect(runPrompt(run("r", "active", { slots: 1, members: [m(1, "running"), m(2, "ready")] }), "ask", [], true).next).toBe("A ready issue takes the next free run slot.");
    expect(at([m(2, "ready")], 2).next).toBe("A ready issue starts when ticket limits allow.");
    expect(runPrompt(run("r", "active", { members: [m(2, "ready")] }), "off", [ref(2)]).next).toBe("Launch is off. Enable it to start.");
    expect(at([m(1, "running"), m(2, "running")], 3).next).toBe("One of 2 tickets finishes.");
    const held = (n: number) => runPrompt(run("r", "active", { slots: 3, progress: { total: n, running: 0, blocked: n, ready: 0, waiting: 0, skipped: 0, stalled: 0, done: 0 }, members: [m(1, "running"), m(2, "running")].slice(0, n) }), "ask", []);
    expect(held(1).need).toBe("Answer for widgets#1.");
    expect(held(2).need).toBe("Answer for widgets#1 and widgets#2.");
    expect(at([m(2, "waiting", { on: ["widgets#5", "Phase 9"] })]).next).toBe("widgets#2 waits on widgets#5 and Phase 9.");
    expect(at([m(2, "waiting", { why: "Labelled blocked" })]).next).toBe("widgets#2 waits for the hold to clear (Labelled blocked).");
    expect(at([m(2, "stalled"), m(3, "done")]).need).toBe("Ticket closed. widgets#2 still open. Relaunch or close.");
    expect(at([m(2, "skipped")]).next).toBe("No launches. 1 issue skipped.");
    expect(at([m(2, "done")]).next).toBe("Done. The next pick closes the run if nothing remains open.");
    expect(runPrompt(run("r", "active", { members: [m(2, "done")] }), "off", []).next).toBe("Done. Enable launches to finish the run.");
  });

  it("names a map child's file conflict as what its run waits on", () => {
    const kid = (key: string, status: string, reason?: string) => ({ site: "jira.acme.example", key, url: `https://jira.acme.example/browse/${key}`, status, why: "", ...(reason ? { reason } : {}) });
    const mapped = (children: ReturnType<typeof kid>[]) => run("m", "active", { slots: 2, target: { kind: "map", site: "jira.acme.example", key: "PROJ-1" }, map: { url: "https://jira.acme.example/browse/PROJ-1", watchers: [], children } });
    const held = mapped([kid("PROJ-2", "running"), kid("PROJ-3", "ready", "fileConflict")]);
    expect(runConflicted(held, null)).toBe(true);
    expect(runPrompt(held, "auto", [], false, runConflicted(held, null)).next).toBe("A ready issue starts after the conflicting launch.");
    const capped = mapped([kid("PROJ-2", "running"), kid("PROJ-3", "ready")]);
    expect(runConflicted(capped, null)).toBe(false);
    expect(runPrompt(capped, "auto", [], false, runConflicted(capped, null)).next).toBe("A ready issue starts when ticket limits allow.");
  });

  it("says what a cancel does to running tickets and labels", () => {
    const m = (n: number, status: string) => ({ ...ref(n), id: `acme/widgets#${n}`, title: "", status, why: "" });
    expect(cancelSays(run("r", "active", { members: [m(1, "running"), m(2, "running")] }))).toContain("2 running tickets carry on to the end, and cancelling leaves their issues as they are.");
    expect(cancelSays(run("r", "active", { members: [m(1, "waiting")] }))).toContain("No ticket of this run is running.");
  });

  it("lists the labels a cancelled run could not remove", () => {
    const members = [{ ...ref(2), id: "acme/widgets#2", title: "", status: "waiting", why: "" }];
    expect(runLeft(run("c", "cancelled", { members, held: ["ACME/widgets#2", "acme/widgets#9"] }))).toEqual(["widgets#2", "acme/widgets#9"]);
    expect(runLeft(run("a", "active", { members, held: ["acme/widgets#2"] }))).toEqual([]);
  });

  it("reads progress counts", () => {
    expect(runCounts({ total: 5, running: 1, blocked: 0, ready: 1, waiting: 2, skipped: 0, stalled: 0, done: 1 })).toBe("1 of 5 done · 1 running · 1 ready · 2 waiting");
    expect(runCounts({ total: 5, running: 1, blocked: 1, ready: 0, waiting: 1, skipped: 1, stalled: 0, done: 1 })).toBe("1 of 5 done · 1 running · 1 blocked · 0 ready · 1 waiting · 1 skipped");
    expect(runCounts({ total: 3, running: 0, blocked: 0, ready: 0, waiting: 1, skipped: 0, stalled: 1, done: 1 })).toBe("1 of 3 done · 0 running · 1 stalled · 0 ready · 1 waiting");
  });

  it("treats a refusal for a running ticket as settled", () => {
    expect(runStuck({ status: "error" })).toBe(true);
    expect(runStuck({ status: "refused", error: "no access" })).toBe(true);
    expect(runStuck({ status: "refused", error: "A ticket is running" })).toBe(false);
    expect(runStuck({ status: "removed" })).toBe(false);
  });
});

describe("run member waits", () => {
  const member = (n: number, status: string, over: Partial<RunEntry> = {}): RunEntry => ({ ...ref(n), id: `acme/widgets#${n}`, title: `Issue ${n}`, status, why: "", ...over });
  const tk = (n: number, thread: string, repo = "acme/widgets") => ({ ...ref(n, repo), thread, link: `https://t3.example/thread/${thread}` });
  const said = (w: MemberWait | null) =>
    w
      ? `${w.kind}: ${w.parts
          .map((p) => (typeof p === "string" ? p : "card" in p ? `[card ${p.card.id}]` : "issue" in p ? `[issue ${p.issue.label}]` : "pr" in p ? `[pr ${prLinkLabel(p.pr, p.home)} ${p.pr.url}]` : "ticket" in p ? `[ticket ${p.ticket} ${p.link ?? "-"}]` : "setting" in p ? `[setting ${p.setting}]` : "[resume]"))
          .join("")}`
      : null;
  const none = { cards: [] };

  it("offers a direct reply only for one current request on the blocked member", () => {
    const active = run("r", "active", { members: [member(4, "running")] });
    const r = { ...active, progress: { ...active.progress, blocked: 1, total: 1 } };
    const target = tk(4, "th-4");
    const v = flowView({ running: [target, tk(4, "other", "beta/widgets")] });
    const ask = card({ id: "b7", ticket: "th-4", kind: "blocker" });
    const other = card({ id: "b6", ticket: "other", kind: "blocker" });
    const input = { v, cards: [ask, other], live: true };
    expect(runDecision(r, input)).toEqual({ card: ask, target: "widgets#4" });
    expect(runDecision(r, { ...input, live: false })).toBeNull();
    expect(runDecision(r, { ...input, cards: [other] })).toBeNull();
    expect(runDecision(r, { ...input, cards: [{ ...ask, resolved: "yes" }] })).toBeNull();
    expect(runDecision(r, { ...input, cards: [ask, { ...ask, id: "b8" }] })).toBeNull();
    expect(runDecision({ ...r, state: "paused" }, input)).toBeNull();
    expect(runDecision({ ...r, members: [...r.members, member(5, "running")] }, input)).toBeNull();
    expect(runDecision({ ...r, progress: { ...r.progress, stalled: 1 } }, input)).toBeNull();
  });

  it("names the open blockers and gates on the running ticket", () => {
    const r = run("r", "active", { slots: 2, members: [member(4, "running"), member(5, "running")] });
    const v = flowView({ running: [tk(4, "th-4"), tk(5, "th-5")] });
    const cards = [card({ id: "b7", ticket: "th-4" }), card({ id: "b8", kind: "blocker", ticket: "th-4" }), card({ id: "r1", kind: "report", ticket: "th-5" }), card({ id: "g9", ticket: "th-5", resolved: "2026-12-01 03:00" })];
    expect(said(memberWait(r, r.members[0]!, { v, cards }))).toBe("person: Its ticket waits on you: [card b7] and [card b8]");
    expect(memberWait(r, r.members[1]!, { v, cards })).toBeNull();
  });

  it.each(["th-4", "worker"])("links a request by %s to its ticket in GitHub runs and Jira maps", (thread) => {
    const r = run("r", "active", { members: [member(4, "running"), member(5, "running")] });
    const v = flowView({ running: [tk(4, "th-4"), tk(5, "th-5")] });
    const ask = exceptionCard(thread, { id: "x4" });
    if (thread !== "th-4") ask.exception!.ticket = "th-4";
    const cards = [exceptionCard("other"), ask, exceptionCard("th-5", { id: "x5", resolved: "2026-12-01 03:00" })];
    const ticket = { label: "ACME-4", thread: "th-4", status: "running" };
    const child = { site: "acme", key: ticket.label, url: "https://jira.example/ACME-4", ticket, status: "running", why: "" };
    const reason = "person: Its ticket waits on you: [card x4]";
    expect(said(memberWait(r, r.members[0]!, { v, cards }))).toBe(reason);
    expect(memberWait(r, r.members[1]!, { v, cards })).toBeNull();
    expect(said(childWait(r, child, cards))).toBe(reason);
    expect(watcherAsks(ticket, cards)).toEqual([ask]);
    expect(watcherAsks({ ...ticket, thread: "th-5" }, cards)).toEqual([]);
  });

  it("links a dependency hold to each issue it waits on, and says when one is outside the run", () => {
    const r = run("r", "active", { members: [member(4, "running"), member(6, "waiting", { on: ["widgets#4", "gizmo#2"], why: "Waits on widgets#4, gizmo#2 (some outside this run)" })] });
    const v = flowView({ blocked: [blocked(6, { blockers: [ref(4), ref(2, "acme/gizmo")] })] });
    const w = memberWait(r, r.members[1]!, { v, ...none });
    expect(said(w)).toBe("dependency: Waits on [issue widgets#4] and [issue gizmo#2], some outside this run.");
    expect(w!.parts.flatMap((p) => (typeof p === "object" && "issue" in p ? [p.issue.url] : []))).toEqual(["https://github.com/acme/widgets/issues/4", "https://github.com/acme/gizmo/issues/2"]);
  });

  it("links a parent hold to the parent and its ticket", () => {
    const r = run("r", "active", { members: [member(6, "waiting", { why: "Waits for its parent's ticket to finish" })] });
    const v = flowView({ running: [tk(3, "th-3")], graph: { nodes: [node(6, null, { parent: "acme/widgets#3", ticket: null }), node(3, null)], edges: [], warnings: [] } });
    expect(said(memberWait(r, r.members[0]!, { v, ...none }))).toBe("dependency: Waits for the ticket on its parent [issue widgets#3] to finish: [ticket widgets#3 https://t3.example/thread/th-3].");
  });

  it("reads a queued member's slot wait from the server and links what holds it", () => {
    const r = run("r", "active", { slots: 2, members: [member(4, "running"), member(1, "ready"), member(2, "ready"), member(3, "ready"), member(7, "ready")] });
    const v = flowView({
      running: [tk(4, "th-4")],
      queue: [
        issue(1, { wait: wait("runStarts", [at.run("r")]) }),
        issue(2, { wait: wait("runSlot", [at.run("r"), at.issue(1)], { next: "one of the run's tickets finishes: run r uses 1 of its 2 slots and the next pass launches 1 more into it" }) }),
        issue(3, { wait: wait("conflict", [at.card("a5"), at.run("r")], { next: "a person answers launch card a5, whose issue changes the same files" }) }),
        issue(7, { wait: wait("capFull", [at.setting("maxTicketsTotal"), at.run("r")], { next: "a ticket anywhere on the board closes" }) }),
      ],
    });
    const offer = card({ id: "a5", kind: "flow", ticket: null });
    expect(memberWait(r, r.members[1]!, { v, ...none })).toBeNull();
    expect(memberNote(r, r.members[1]!, v)).toBe("Launches at the next pick.");
    expect(said(memberWait(r, r.members[2]!, { v, ...none }))).toBe(
      "slot: Waits until one of the run's tickets finishes: run r uses 1 of its 2 slots and the next pass launches 1 more into it. Launching next: [issue widgets#1]. Running now: [ticket widgets#4 https://t3.example/thread/th-4].",
    );
    expect(said(memberWait(r, r.members[3]!, { v, cards: [offer] }))).toBe("slot: Waits until a person answers launch card a5, whose issue changes the same files. Changes the same files: [card a5].");
    expect(said(memberWait(r, r.members[3]!, { v, ...none }))).toContain("Changes the same files: launch card a5.");
    expect(said(memberWait(r, r.members[4]!, { v, ...none }))).toBe("slot: Waits until a ticket anywhere on the board closes. See [setting maxTicketsTotal].");
    expect(memberWait(r, r.members[2]!, { v: { ...v, launch: "off" }, ...none })).toBeNull();
    expect(memberNote(r, r.members[2]!, { ...v, launch: "off" })).toBe("Launch is off, so it waits until launch is turned back on.");
    expect(memberWait(r, r.members[2]!, { v: flowView({ running: [tk(4, "th-4")] }), cards: [offer] })).toBeNull();
    expect(memberNote(r, r.members[2]!, null)).toBeNull();
  });

  it("reads launching, dependency, stale and colliding server waits exactly", () => {
    const r = run("r", "active", { slots: 1, members: [member(4, "running"), member(3, "ready"), member(2, "ready"), member(6, "ready"), member(7, "ready")] });
    const twin = { kind: "issue" as const, repo: "other/widgets", number: 1, label: "widgets#1", url: "https://github.com/other/widgets/issues/1" };
    const v = flowView({
      running: [tk(4, "th-4")],
      queue: [
        issue(3, { wait: wait("launching", [at.issue(3)]) }),
        issue(2, { wait: wait("runSlot", [at.run("r")], { next: "one of the run's tickets finishes" }) }),
        issue(6, { wait: wait("parentHeld", [at.issue(5)], { next: "the ticket on its parent finishes" }) }),
        issue(7, { wait: wait("queued", [at.issue(1), twin, at.run("r")], { next: "the 2 issues ahead of it take the free slots first" }) }),
      ],
    });
    expect(memberNote(r, r.members[1]!, v)).toBe("Its launch is under way.");
    expect(memberWait(r, r.members[1]!, { v, ...none })).toBeNull();
    expect(said(memberWait(r, r.members[2]!, { v, ...none }))).toBe(
      "slot: Waits until one of the run's tickets finishes. Running now: [ticket widgets#4 https://t3.example/thread/th-4]. Launching now: [issue widgets#3].",
    );
    expect(said(memberWait(r, r.members[3]!, { v, ...none }))).toBe("dependency: Waits until the ticket on its parent finishes. See [issue widgets#5].");
    expect(said(memberWait(r, r.members[4]!, { v, ...none }))).toBe("slot: Waits until the 2 issues ahead of it take the free slots first. Ahead of it: [issue acme/widgets#1] and [issue other/widgets#1].");
    expect(memberWait(r, r.members[2]!, { v, cards: [], live: false })).toBeNull();
    const resumed = flowView({ queue: [issue(2, { wait: wait("runPaused", [at.run("r", "paused")]) }), issue(3, { wait: wait("runStarts", [at.run("r", "paused")]) })] });
    expect(memberWait(r, r.members[2]!, { v: resumed, ...none })).toBeNull();
    expect(memberNote(r, r.members[1]!, resumed)).toBeNull();
    const starts = flowView({ queue: [issue(3, { wait: wait("runStarts", [at.run("r")]) })] });
    expect(memberNote(r, r.members[1]!, starts)).toBe("Launches at the next pick.");
    expect(memberNote(r, r.members[1]!, starts, false)).toBeNull();
  });

  it("says a run's Next waits on a shared-files launch, not the ticket caps", () => {
    const r = run("r", "active", { slots: 2, members: [member(2, "ready")] });
    const v = flowView({ queue: [issue(2, { wait: wait("conflict", [at.issue(1)]) })] });
    expect(runConflicted(r, v)).toBe(true);
    expect(runConflicted(r, v, false)).toBe(false);
    expect(runPrompt(r, "auto", [], false, true).next).toBe("A ready issue starts after the conflicting launch.");
    expect(runPrompt(r, "auto", []).next).toBe("A ready issue starts when ticket limits allow.");
  });

  it("points a paused run's ready members at Resume, and keeps their holds", () => {
    const r = run("p", "paused", { members: [member(1, "ready"), member(2, "start"), member(6, "waiting", { on: ["widgets#1"] })] });
    expect(said(memberWait(r, r.members[0]!, { v: null, ...none }))).toBe("paused: The run is paused, so it launches nothing until you [resume] it.");
    expect(memberWait(r, r.members[1]!, { v: null, ...none })?.kind).toBe("paused");
    expect(memberWait(r, r.members[2]!, { v: null, ...none })?.kind).toBe("dependency");
  });

  it("links a stalled member to its open-issue card, or to the issue when no card is up", () => {
    const r = run("r", "active", { members: [member(4, "stalled")] });
    const open = card({ id: "o3", kind: "report", ticket: null, openIssue: { issue: "Acme/Widgets#4", ticket: "th-4" } });
    expect(said(memberWait(r, r.members[0]!, { v: null, cards: [card({ id: "o2", kind: "report", ticket: null, openIssue: { issue: "acme/widgets#9", ticket: "th-9" } }), open] }))).toBe(
      "stalled: Its ticket closed while the issue is still open. Close the issue or launch it again: [card o3]",
    );
    expect(said(memberWait(r, r.members[0]!, { v: null, ...none }))).toBe("stalled: Its ticket closed while the issue is still open. Close [issue widgets#4] on GitHub or launch a ticket for it again.");
  });

  it("keeps the epic watcher's own card off its members and names it as the closer of a nested epic", () => {
    const r = run("e", "active", {
      target: { kind: "epic", epic: "acme/widgets#5" },
      slots: 2,
      nested: [{ ...ref(8), id: "acme/widgets#8", title: "Nested epic" }],
      members: [member(9, "running"), member(10, "waiting", { on: ["widgets#8"], why: "Waits on widgets#8 (some outside this run)" })],
    });
    const v = flowView({ running: [tk(5, "th-epic"), tk(9, "th-9")], blocked: [blocked(10, { blockers: [ref(8)] })] });
    const cards = [card({ id: "w1", ticket: "th-epic" })];
    expect(memberWait(r, r.members[0]!, { v, cards })).toBeNull();
    expect(said(memberWait(r, r.members[1]!, { v, cards }))).toBe(
      "dependency: Waits on [issue widgets#8]. widgets#8 is a nested epic of this run, and the epic's watcher [ticket widgets#5 https://t3.example/thread/th-epic] closes it once its sub-issues are done.",
    );
  });

  it("links each of two blockers that share a short label to its own issue, and finds nested epics by identity", () => {
    const r = run("e", "active", {
      target: { kind: "epic", epic: "acme/widgets#5" },
      nested: [{ ...ref(8), id: "acme/widgets#8", title: "Nested" }],
      members: [member(10, "waiting", { on: ["widgets#8", "widgets#8"] })],
    });
    const v = flowView({ blocked: [blocked(10, { blockers: [ref(8, "other/widgets")] })] });
    const w = memberWait(r, r.members[0]!, { v, ...none });
    expect(said(w)).toBe("dependency: Waits on [issue widgets#8], some outside this run.");
    expect(w!.parts.flatMap((p) => (typeof p === "object" && "issue" in p ? [p.issue.url] : []))).toEqual(["https://github.com/other/widgets/issues/8"]);
    const both = flowView({ blocked: [blocked(10, { blockers: [ref(8), ref(8, "other/widgets")] })] });
    const w2 = memberWait(r, r.members[0]!, { v: both, ...none });
    expect(w2!.parts.flatMap((p) => (typeof p === "object" && "issue" in p ? [p.issue.url] : []))).toEqual(["https://github.com/acme/widgets/issues/8", "https://github.com/other/widgets/issues/8"]);
    expect(said(w2)).toContain("widgets#8 is a nested epic of this run, and no ticket watches the epic to close it, so close it on GitHub once its sub-issues are done.");
  });

  it("matches tickets and open-issue cards by node before slug", () => {
    const r = run("r", "active", { slots: 2, members: [member(4, "running", { node: "N-new" }), member(7, "stalled", { node: "S-new" })] });
    const v = flowView({ running: [{ ...tk(4, "th-old"), node: "N-old" }, { ...tk(4, "th-new"), node: "N-new" }] });
    const cards = [
      card({ id: "g-old", ticket: "th-old" }),
      card({ id: "g-new", ticket: "th-new" }),
      card({ id: "o-other", kind: "report", ticket: null, openIssue: { issue: "acme/widgets#7", ticket: "t1", node: "S-other" } }),
      card({ id: "o-stale", kind: "report", ticket: null, openIssue: { issue: "old/widgets#7", ticket: "t2", node: "S-new" } }),
      card({ id: "o-new", kind: "report", ticket: null, openIssue: { issue: "acme/widgets#7", ticket: "t3", node: "S-new" } }),
    ];
    expect(said(memberWait(r, r.members[0]!, { v, cards }))).toBe("person: Its ticket waits on you: [card g-new]");
    expect(said(memberWait(r, r.members[1]!, { v, cards }))).toContain("[card o-new]");
    expect(said(memberWait(r, r.members[1]!, { v, cards: cards.slice(0, 4) }))).toContain("Close [issue widgets#7] on GitHub");
  });

  it("spells out colliding labels, keeps a truncated blocker list open-ended, and names a watcher still launching", () => {
    const r = run("e", "active", {
      target: { kind: "epic", epic: "acme/widgets#5" },
      nested: [{ ...ref(8), id: "acme/widgets#8", title: "Nested" }],
      members: [member(10, "waiting", { on: ["widgets#8"] })],
    });
    const v = flowView({ running: [{ ...ref(5), thread: null, link: null }], blocked: [blocked(10, { blockers: [ref(8), ref(8, "other/widgets")], moreBlockers: true })] });
    expect(said(memberWait(r, r.members[0]!, { v, ...none }))).toBe(
      "dependency: Waits on [issue acme/widgets#8] and [issue other/widgets#8], and more blockers that [issue widgets#10] lists on GitHub. widgets#8 is a nested epic of this run, and the epic's ticket widgets#5, still launching, closes it once it joins and its sub-issues are done.",
    );
  });

  it("picks the epic's watcher by node and names blockers it cannot list", () => {
    const r = run("e", "active", {
      target: { kind: "epic", epic: "acme/widgets#5" },
      epicNode: "E-1",
      nested: [{ ...ref(8), id: "acme/widgets#8", title: "Nested" }],
      members: [member(10, "waiting", { on: ["widgets#8"] }), member(11, "waiting"), member(4, "running"), member(1, "ready")],
    });
    const v = flowView({
      running: [{ ...tk(5, "th-other"), node: "E-0" }, { ...tk(5, "th-epic"), node: "E-1" }, tk(4, "th-4")],
      blocked: [blocked(10, { blockers: [ref(8)] }), blocked(11, { moreBlockers: true })],
    });
    expect(said(memberWait(r, r.members[0]!, { v, ...none }))).toContain("[ticket widgets#5 https://t3.example/thread/th-epic]");
    expect(said(memberWait(r, r.members[1]!, { v, ...none }))).toBe("dependency: Waits on blockers that [issue widgets#11] lists on GitHub.");
  });

  it("links a waiting run member held by an open PR with draft state and author", () => {
    const r = run("r", "active", { members: [member(6, "waiting", { why: "Held by open PR #42 (draft by @alice)" })] });
    const v = flowView({
      blocked: [blocked(6, { openPrs: [{ repo: "acme/widgets", number: 42, url: "https://github.com/acme/widgets/pull/42", draft: true, author: "alice" }] })],
    });
    expect(said(memberWait(r, r.members[0]!, { v, ...none }))).toBe("dependency: Held by open [pr PR #42 https://github.com/acme/widgets/pull/42] (draft by @alice).");
  });

  it("keeps open PR links on a waiting run member when GitHub truncates blockers", () => {
    const r = run("r", "active", { members: [member(6, "waiting")] });
    const v = flowView({
      blocked: [
        blocked(6, {
          moreBlockers: true,
          openPrs: [{ repo: "acme/widgets", number: 42, url: "https://github.com/acme/widgets/pull/42", draft: true, author: "alice" }],
        }),
      ],
    });
    expect(said(memberWait(r, r.members[0]!, { v, ...none }))).toBe(
      "dependency: Held by open [pr PR #42 https://github.com/acme/widgets/pull/42] (draft by @alice), and waits on blockers that [issue widgets#6] lists on GitHub.",
    );
  });

  it("says nothing for a finished run or a member that is not waiting", () => {
    const r = run("r", "cancelled", { members: [member(1, "ready"), member(2, "stalled")] });
    expect(memberWait(r, r.members[0]!, { v: null, ...none })).toBeNull();
    expect(memberWait(r, r.members[1]!, { v: null, ...none })).toBeNull();
    const a = run("a", "active", { members: [member(3, "done"), member(4, "skipped", { reason: "epic" })] });
    expect(memberWait(a, a.members[0]!, { v: null, ...none })).toBeNull();
    expect(memberWait(a, a.members[1]!, { v: null, ...none })).toBeNull();
  });
});

describe("DAG triage helpers", () => {
  it("reads a triage record and counts its changes", () => {
    expect(triageOf(null)).toBeNull();
    expect(triageOf({ status: "ready" })).toBeNull();
    const t = triageOf({
      id: "t3",
      status: "ready",
      changes: [
        { id: "c1", kind: "parent", issue: "acme/widgets#1", issueLabel: "widgets#1", target: "acme/widgets#2", reason: "same epic", status: "pending" },
        { id: "c2", kind: "priority", issue: "acme/widgets#3", value: "high", status: "applied", reason: "" },
        { id: "c3", kind: "track", issue: "acme/widgets#4", value: "ui", status: "alreadySet", reason: "" },
        { kind: "track" },
      ],
    })!;
    expect(t.changes.map((c) => c.id)).toEqual(["c1", "c2", "c3"]);
    expect([t.pending, t.applied]).toEqual([1, 2]);
    expect(triageTitle(t)).toBe("Triage DAG proposals (1 pending, 2 confirmed)");
    expect(triageTitle({ ...t, pending: 0, applied: 0 })).toBe("Triage DAG proposals");
    expect(triageOf({ id: "t4", status: "ready", counts: { pending: 4, applied: 0 }, changes: [] })!.pending).toBe(4);
  });

  it("reports how an apply went", () => {
    expect(applySaid({ ok: true, applied: 1, alreadySet: 0 })).toBe("Confirmed 1 triage change.");
    expect(applySaid({ ok: true, applied: 1, alreadySet: 2 })).toBe("Confirmed 3 triage changes.");
    expect(applySaid({ ok: false, failed: 2 })).toBe("Triage apply finished with 2 failed.");
  });
});
