import { describe, expect, it } from "vitest";
import type { BulkFlowResponse } from "../api/generated/BulkFlowResponse";
import type { FlowView } from "../api/generated/FlowView";
import type { GraphNode } from "../api/generated/GraphNode";
import { flowView } from "../test/fixtures";
import { blocked, issue, ref, run } from "../test/flow";
import { node } from "../test/tickets";
import { capacityOf } from "./queue";
import { type Candidate, candidates, compareQueueOrder, coveredRepos, epicPick, itemResults, laneNamed, optInRule, planForecast, planItem, planRefs, policyLines, predictedPlace, readyHeaderWhy, runningTally, runPicks, search, searchRuns, UNCOVERED_LOCK } from "./plan";

const open = (n: number, over: Partial<GraphNode> = {}) => node(n, null, { ticket: null, optIn: { on: false, inFlow: false }, createdAt: "2026-12-05T00:00:00Z", ...over });

function view(over: Partial<FlowView> = {}): FlowView {
  return flowView({
    launch: "ask",
    queue: [issue(1, { priority: "high", milestone: { title: "M1", dueOn: "2026-12-20T00:00:00Z" } }), issue(2)],
    blocked: [blocked(3, { blockers: [ref(9)] })],
    skipped: [issue(4)],
    graph: {
      nodes: [
        open(1, { optIn: { on: true, inFlow: true } }),
        open(2, { optIn: { on: true, inFlow: true } }),
        open(3, { optIn: { on: true, inFlow: true }, blockedBy: ["acme/widgets#9"] }),
        open(4, { optIn: { on: true, inFlow: true } }),
        open(5, { priority: "low", blockedBy: ["acme/widgets#9", "acme/widgets#10"] }),
        open(6, { subIssues: ["acme/widgets#7", "acme/widgets#8"] }),
        open(9, { title: "Blocker nine" }),
        open(10, { state: "closed" }),
        open(11, { ticket: { thread: "th-11", link: null, status: "running" }, optIn: { on: false, inFlow: false, locked: "A ticket is running for this issue" } }),
        open(12, { repo: "acme/other", id: "acme/other#12", label: "other#12", optIn: { on: false, inFlow: false, locked: UNCOVERED_LOCK } }),
        open(13, { state: "closed", optIn: { on: false, inFlow: false, locked: "Closed issues stay out of the flow" } }),
      ],
      edges: [],
      warnings: [],
    },
    ...over,
  });
}

const ctx = (v: FlowView | null = view(), flowOn = true) => ({ flowOn, v });

describe("plan items", () => {
  it("places a ready issue in the queue with its ordering inputs", () => {
    const i = planItem("acme/widgets#1", ctx())!;
    expect(i).toMatchObject({ key: "acme/widgets#1", ref: "acme/widgets#1", label: "acme/widgets#1", state: "ready", line: "In the queue: 1st of 2 ready.", add: { ok: false, why: "Already in the queue." }, launch: { ok: true } });
    expect(i.order).toBe("priority high · milestone M1, due 2026-12-20 · opened 2026-12-01");
  });

  it("reads a pasted GitHub URL like a typed reference", () => {
    expect(planItem("https://github.com/acme/widgets/issues/2", ctx())).toMatchObject({ key: "acme/widgets#2", state: "ready", line: "In the queue: 2nd of 2 ready." });
  });

  it("names the blockers of a waiting issue", () => {
    expect(planItem("acme/widgets#3", ctx())).toMatchObject({ state: "blocked", blockers: ["acme/widgets#9"], line: "In the queue, but held: blocked by widgets#9." });
    const conflicted = view({ blocked: [blocked(3, { fileConflicts: [{ ...ref(2), files: ["src/a.rs"] }], unresolved: ["acme/gone#1"] })] });
    expect(planItem("acme/widgets#3", ctx(conflicted))!.line).toBe("In the queue, but held: file conflict with widgets#2 (src/a.rs); unresolved: acme/gone#1.");
    const twins = view({ blocked: [blocked(3, { blockers: [ref(9), { ...ref(9), repo: "beta/widgets", url: "https://github.com/beta/widgets/issues/9" }] })] });
    twins.graph!.nodes.push(open(9, { repo: "beta/widgets", id: "beta/widgets#9" }));
    expect(planItem("acme/widgets#3", ctx(twins))!.line).toBe("In the queue, but held: blocked by acme/widgets#9, beta/widgets#9.");
  });

  it("explains a skipped issue", () => {
    expect(planItem("acme/widgets#4", ctx())!.line).toMatch(/skipped on a launch card/);
  });

  it("offers the opt-in for an issue outside the queue and lists its open blockers only", () => {
    const i = planItem("acme/widgets#5", ctx())!;
    expect(i).toMatchObject({ state: "optedOut", add: { ok: true }, launch: { ok: true }, blockers: ["acme/widgets#9"] });
    expect(i.order).toBe("priority low · opened 2026-12-05");
  });

  it("refuses both actions for running and closed issues", () => {
    expect(planItem("acme/widgets#11", ctx())).toMatchObject({ state: "running", add: { ok: false }, launch: { ok: false, why: "A ticket is already open for it." } });
    expect(planItem("acme/widgets#13", ctx())).toMatchObject({ state: "closed", add: { ok: false }, launch: { ok: false, why: "It is closed." } });
  });

  it("says why an issue outside coverage cannot join the queue, and still launches", () => {
    expect(planItem("acme/other#12", ctx())).toMatchObject({ state: "uncovered", add: { ok: false, why: `${UNCOVERED_LOCK}.` }, launch: { ok: true } });
    expect(planItem("acme/elsewhere#1", ctx())).toMatchObject({ state: "unread", line: expect.stringMatching(/the flow may not cover acme\/elsewhere/), add: { ok: false }, launch: { ok: true } });
  });

  it("does not offer the label to an issue that has it but misses the milestone", () => {
    const v = view({ graph: { ...view().graph!, nodes: [open(5, { optIn: { on: true, inFlow: false } })] } });
    expect(planItem("acme/widgets#5", ctx(v))).toMatchObject({ state: "locked", add: { ok: false, why: expect.stringMatching(/milestone/) } });
  });

  it("reads a pasted URL the way the browser resolves it", () => {
    expect(planItem("https://github.com/acme/widgets/issues/5/../../../other/issues/6", ctx())).toMatchObject({ key: "acme/other#6", ref: "acme/other#6" });
  });

  it("names the flow run that holds a ready issue and leaves it out of the ordinary order", () => {
    const v = view({ runs: [run("r1", "paused", { members: [{ status: "ready", why: "", id: "acme/widgets#1", repo: "acme/widgets", number: 1, label: "widgets#1", url: "", title: "" }] })] });
    expect(planItem("acme/widgets#1", ctx(v))).toMatchObject({ state: "held", line: expect.stringMatching(/^Ready, but held by the paused .* flow run until it resumes or is cancelled,/) });
    expect(planItem("acme/widgets#1", ctx(v))!.line).not.toMatch(/launches/);
    expect(planItem("acme/widgets#2", ctx(v))!.line).toBe("In the queue: 1st of 1 ready outside flow runs.");
  });

  it("reads a pasted URL with a default port or dot segments as one reference", () => {
    expect(planRefs("https://github.com:443/acme/widgets/issues/5 https://github.com/acme/./widgets/issues/6")).toEqual({ refs: ["https://github.com/acme/widgets/issues/5", "https://github.com/acme/widgets/issues/6"], bad: [] });
  });

  it("says a cancelled run holds an issue until its label comes off", () => {
    const v = view({ runs: [run("r2", "cancelled", { held: ["acme/widgets#1"] })] });
    expect(planItem("acme/widgets#1", ctx(v))!.line).toMatch(/held by the cancelled .* flow run until its opt-in label comes off/);
  });

  it("keeps Jira context paths that differ only by case apart", () => {
    expect(planItem("https://jira.example.com/A/browse/PROJ-1", ctx())!.key).not.toBe(planItem("https://jira.example.com/a/browse/PROJ-1", ctx())!.key);
  });

  it("keeps Jira sites and GitLab ports apart", () => {
    expect(planItem("https://jira.example.com/a/browse/PROJ-1", ctx())!.key).not.toBe(planItem("https://jira.example.com/b/browse/PROJ-1", ctx())!.key);
    expect(planItem("https://gitlab.example.com/g/w/-/issues/4", ctx())!.key).not.toBe(planItem("https://gitlab.example.com:8443/g/w/-/issues/4", ctx())!.key);
  });

  it("asks for a fresh read when a covered issue is missing from the last one", () => {
    expect(planItem("acme/widgets#77", ctx())).toMatchObject({ state: "unread", add: { ok: false }, launch: { ok: true } });
  });

  it("marks an epic as one issue, not its sub-issues", () => {
    expect(planItem("acme/widgets#6", ctx())!.subIssues).toBe(2);
  });

  it("sends a Jira or GitLab reference to Launch", () => {
    expect(planItem("PROJ-12", ctx())).toMatchObject({ github: false, state: "other", add: { ok: false }, launch: { ok: false } });
    expect(planItem("https://gitlab.example.com/g/widgets/-/issues/4", ctx())).toMatchObject({ github: false, word: "GitLab" });
  });

  it("works with the flow queue off: launch only", () => {
    expect(planItem("acme/widgets#5", ctx(null, false))).toMatchObject({ state: "noFlow", add: { ok: false, why: "The flow queue is off." }, launch: { ok: true } });
  });

  it("rejects text that is not a reference", () => {
    expect(planItem("fix the login page", ctx())).toBeNull();
    expect(planRefs("acme/widgets#1, acme/widgets#2")).toEqual({ refs: ["acme/widgets#1", "acme/widgets#2"], bad: [] });
    expect(planRefs("https://github.com/acme/widgets/issues/5?labels=bug,triage")).toEqual({ refs: ["https://github.com/acme/widgets/issues/5?labels=bug,triage"], bad: [] });
    expect(planRefs("https://github.com/acme/widgets/issues/5,acme/widgets#6")).toEqual({ refs: ["https://github.com/acme/widgets/issues/5", "acme/widgets#6"], bad: [] });
    expect(planRefs("login page")).toEqual({ refs: [], bad: ["login page"] });
  });
});

describe("policy", () => {
  it("explains each launch setting and the opt-in rule", () => {
    expect(policyLines(ctx())[0]).toMatch(/^Launch is ask: .*launch card in Needs you/);
    expect(policyLines(ctx(view({ launch: "auto" })))[0]).toMatch(/^Launch is auto: .*can start work on its own\.$/);
    expect(policyLines(ctx(view({ launch: "off" })))[0]).toMatch(/^Launch is off: .*Only Launch now starts work\.$/);
    expect(policyLines(ctx(view({ launch: "ask" })))[0]).toMatch(/Members of an active flow run launch on their own, with no card\./);
    expect(policyLines(ctx())[1]).toMatch(/opt-in label/);
    expect(policyLines(ctx()).at(-2)).toMatch(/The order you pick issues in here changes nothing\.$/);
    expect(policyLines(ctx()).at(-1)).toMatch(/^A flow run takes one epic's open sub-issues or one lane's issues .*only once you preview it and confirm\.$/);
    expect(policyLines(ctx(view({ launch: "off" }))).at(-1)).toMatch(/launch is off, so a run would launch nothing\.$/);
    expect(policyLines(ctx(null, false))).toEqual([expect.stringMatching(/^The flow queue is off/)]);
    expect(policyLines(ctx(view({ enabled: false })))[0]).toMatch(/not enabled/);
  });

  it("tells a label opt-in from a milestone-only or missing one", () => {
    expect(optInRule(view())).toBe("label");
    const nodes = view().graph!.nodes;
    expect(optInRule(view({ graph: { nodes: nodes.map((n) => ({ ...n, optIn: { on: false, inFlow: false, locked: "flow.optIn sets no label to toggle" } })), edges: [], warnings: [] } }))).toBe("fixed");
    expect(optInRule(view({ graph: { nodes: nodes.map((n) => ({ ...n, optIn: null })), edges: [], warnings: [] } }))).toBe("none");
  });

  it("collects the covered repositories", () => {
    expect([...coveredRepos(view())]).toEqual(["acme/widgets"]);
  });
});

describe("picking", () => {
  it("lists the flow's open issues once, queue first, and searches them", () => {
    const list = candidates(view());
    expect(list.slice(0, 4).map((c) => [c.label, c.where])).toEqual([
      ["acme/widgets#1", "Ready"],
      ["acme/widgets#2", "Ready"],
      ["acme/widgets#3", "Waiting"],
      ["acme/widgets#4", "Skipped"],
    ]);
    expect(list.map((c) => c.label)).not.toContain("acme/widgets#10");
    expect(list.find((c) => c.label === "acme/widgets#11")?.where).toBe("Running");
    expect(search(list, "blocker nine").map((c) => c.label)).toEqual(["acme/widgets#9"]);
    expect(search(list, "widgets#5").map((c) => c.label)).toEqual(["acme/widgets#5"]);
  });
});

describe("results", () => {
  it("keeps one result per issue", () => {
    const res: BulkFlowResponse = {
      ok: false,
      action: "addToFlow",
      flow: null,
      results: [
        { issue: "acme/widgets#5", ok: true, status: "added", permission: false },
        { issue: "acme/widgets#6", ok: true, status: "unchanged", permission: false },
        { issue: "Acme/Widgets#7", ok: false, status: "error", error: "no access", permission: true },
      ],
    };
    const m = itemResults("addToFlow", res);
    expect([...m]).toEqual([
      ["acme/widgets#5", { ok: true, text: "Added the opt-in label.", action: "addToFlow", retry: false }],
      ["acme/widgets#6", { ok: true, text: "Already had the opt-in label.", action: "addToFlow", retry: false }],
      ["acme/widgets#7", { ok: false, text: "[permission] no access", action: "addToFlow", retry: true }],
    ]);
  });

  it("does not offer a retry for a launch T3 has not confirmed", () => {
    const res: BulkFlowResponse = { ok: false, action: "launch", flow: null, results: [{ issue: "acme/widgets#5", ok: false, status: "error", error: "unconfirmed", permission: false, launch: { ok: false, pending: true } }] };
    expect(itemResults("launch", res).get("acme/widgets#5")).toMatchObject({ ok: false, retry: false, text: expect.stringMatching(/not confirmed/) });
  });
});

describe("run targets", () => {
  const twins = () =>
    view({
      runs: [run("run-2", "active", { target: { kind: "lane", lane: "core" } })],
      graph: {
        nodes: [
          open(1, { track: "core" }),
          open(2, { track: "core", repo: "acme/gadgets", id: "acme/gadgets#2", label: "gadgets#2" }),
          open(3, { track: "Core" }),
          open(4, { track: "done", state: "closed" }),
          open(5, { title: "Gizmo epic", subIssues: ["acme/widgets#1", "acme/widgets#4"] }),
          open(5, { title: "Gizmo epic", repo: "beta/widgets", id: "beta/widgets#5", label: "widgets#5", subIssues: ["beta/widgets#6"] }),
          open(6, { repo: "beta/widgets", id: "beta/widgets#6", label: "widgets#6" }),
          open(7, { subIssues: ["acme/widgets#4"] }),
        ],
        edges: [],
        warnings: [],
      },
    });

  it("lists each track lane and each epic with open sub-issues by its full reference", () => {
    const picks = runPicks(twins());
    expect(picks.map((p) => [p.key, p.name, p.where])).toEqual([
      ["lane:core", "Lane core", "2 open issues in acme/gadgets and acme/widgets"],
      ["lane:Core", "Lane Core", "1 open issue in acme/widgets"],
      ["epic:acme/widgets#5", "Epic acme/widgets#5", "1 open sub-issue"],
      ["epic:beta/widgets#5", "Epic beta/widgets#5", "1 open sub-issue"],
    ]);
    expect(picks[0]!.open?.id).toBe("run-2");
    const byUrl = runPicks(view({ ...twins(), runs: [run("run-3", "paused", { target: { kind: "epic", epic: "https://github.com/beta/widgets/issues/5" } })] }));
    expect(byUrl.find((p) => p.key === "epic:beta/widgets#5")?.open?.id).toBe("run-3");
    expect(byUrl.find((p) => p.key === "epic:acme/widgets#5")?.open).toBeNull();
    expect(picks[1]!.open).toBeNull();
    expect(runPicks(view({ enabled: false }))).toEqual([]);
  });

  it("finds a lane by its exact name and an epic by reference or URL", () => {
    const picks = runPicks(twins());
    expect(laneNamed(picks, " core ")?.key).toBe("lane:core");
    expect(laneNamed(picks, "Core")?.key).toBe("lane:Core");
    expect(laneNamed(picks, "CORE")).toBeNull();
    expect(laneNamed(picks, "")).toBeNull();
    expect(epicPick(picks, "Beta/Widgets#5")?.key).toBe("epic:beta/widgets#5");
    expect(searchRuns(picks, "https://github.com/beta/widgets/issues/5", ["https://github.com/beta/widgets/issues/5"]).map((p) => p.key)).toEqual(["epic:beta/widgets#5"]);
    expect(searchRuns(picks, "gizmo", []).map((p) => p.key)).toEqual(["epic:acme/widgets#5", "epic:beta/widgets#5"]);
    expect(searchRuns(picks, "gadgets", []).map((p) => p.key)).toEqual(["lane:core"]);
  });
});

describe("forecast and placement", () => {
  it("predicts where an unblocked issue joins the ready queue by priority, milestone and age", () => {
    const v = view();
    const highEarly = open(20, { priority: "high", milestone: { title: "M0", dueOn: "2026-12-10T00:00:00Z" }, createdAt: "2026-12-05T00:00:00Z" });
    const med = open(21, { priority: "medium", createdAt: "2026-12-05T00:00:00Z" });
    const low = open(22, { priority: "low", createdAt: "2026-12-05T00:00:00Z" });
    expect(predictedPlace(v, highEarly)).toEqual({ place: 1, total: 3 });
    expect(predictedPlace(v, med)).toEqual({ place: 2, total: 3 });
    expect(predictedPlace(v, low)).toEqual({ place: 2, total: 3 });
  });

  const items = (v: FlowView, ...ns: number[]) => ns.map((n) => planItem(`acme/widgets#${n}`, ctx(v))!);
  const cast = (v: FlowView, room: number | null, ...ns: number[]) => planForecast(items(v, ...ns), { ...ctx(v), room });

  it("summarizes what Launch skips, why a disabled button is off, and slot overflow", () => {
    const full = view({ maxTickets: 2, active: 2, free: 0 });
    const f1 = cast(full, 3, 1);
    expect(f1.add.offReason).toBe("Already in the queue");
    expect(f1.launch.summary).toBe("Skips the wait for a flow slot · uses 1 of 3 free");
    const f2 = cast(full, 0, 1);
    expect(f2.lead.tone).toBe("blocked");
    expect(f2.launch).toMatchObject({ warnTone: "bad", warning: "No ticket slot is free now, so the board will refuse these launches." });
  });

  it("names the first queued issue a launch passes over", () => {
    const v = (over: Partial<FlowView> = {}) => view({ queue: [issue(1, { priority: "high" }), issue(2, { priority: "medium" }), issue(14)], ...over });
    expect(cast(v(), 9, 1).launch.summary).toMatch(/^Starts with no launch card · /);
    expect(cast(v({ launch: "auto" }), 9, 1).launch.summary).toMatch(/^Starts ahead of auto-launch · /);
    expect(cast(v(), 9, 1, 14).launch.summary).toMatch(/^Skips ahead of #2 \(widgets#2\) · /);
    expect(cast(v(), 9, 6).launch.summary).toMatch(/^Skips ahead of #1 \(widgets#1\) · /);
    expect(cast(v({ launch: "off" }), 9, 2).launch.summary).toMatch(/^Starts while flow launch is off · /);
    const twins = v({ queue: [issue(1, { repo: "beta/widgets", label: "widgets#1", priority: "high" }), issue(2)] });
    expect(cast(twins, 9, 2).launch.summary).toMatch(/^Skips ahead of #1 \(beta\/widgets#1\) · /);
  });

  it("promises no way past a full ticket cap, which a launch also needs", () => {
    const v = view();
    const base = capacityOf(v);
    const capped = (heldBy: "tickets" | "execution") => ({ ...v, capacity: { ...base, free: 0, heldBy } });
    expect(cast(capped("execution"), 3, 1).launch.summary).toMatch(/^Skips the wait for a worker slot · /);
    expect(cast(capped("tickets"), 0, 1).launch.summary).toBe("Starts with no launch card · 0 slots free (will be refused)");
    const bothFull = { ...v, capacity: { ...base, free: 0, heldBy: "flow" as const, tickets: { used: 4, cap: 4, free: 0 } } };
    expect(cast(bothFull, 0, 1).launch.summary).toBe("Starts with no launch card · 0 slots free (will be refused)");
    expect(cast(bothFull, null, 1).launch.summary).toMatch(/^Starts with no launch card · /);
    expect(cast(bothFull, null).lead.sub).toBe("The queue waits for a flow slot.");
    expect(cast(view({ maxTickets: 2, active: 2, free: 0 }), 0, 1).launch.summary).toBe("Starts with no launch card · 0 slots free (will be refused)");
  });

  it.each([
    ["a blocked label", { labels: ["blocked"] }, true],
    ["blockers GitHub cut short", { moreBlockers: true }, true],
    ["its parent's open ticket", { parent: "acme/widgets#11" }, true],
    ["nothing", {}, false],
  ])("warns before launching an unqueued issue held by %s", (_, over, held) => {
    const base = view();
    const v = { ...base, graph: { ...base.graph!, nodes: [...base.graph!.nodes, open(30, over)] } };
    expect(planForecast([planItem("acme/widgets#30", ctx(v))!], ctx(v)).launch.warning).toBe(held ? "acme/widgets#30 is on hold and launches anyway." : null);
  });

  it("warns of a held issue even when only part of the picks fit", () => {
    expect(cast(view(), 1, 3, 2).launch.warning).toBe("Only 1 ticket slot free. Sent in picked order; the board refuses the rest. acme/widgets#3 is on hold and launches anyway.");
  });

  it("gives no queue place to an issue the flow would hold", () => {
    const joins = (over: Partial<GraphNode>, more: Partial<FlowView> = {}, edges: NonNullable<FlowView["graph"]>["edges"] = []) => {
      const base = view(more);
      const v = { ...base, graph: { ...base.graph!, nodes: [...base.graph!.nodes, open(30, over)], edges } };
      const item = planItem("acme/widgets#30", ctx(v))!;
      const row = candidates(v).find((c) => c.key === "acme/widgets#30")!;
      return { at: item.predictedAt, hold: item.hold?.text, row: row.detail, says: planForecast([item], ctx(v)).add.summary };
    };
    const edge = (kind: string, from: number, to: number) => ({ from: `acme/widgets#${from}`, to: `acme/widgets#${to}`, kind, source: "git" });
    expect(joins({})).toEqual({ at: 3, hold: undefined, row: "Joins queue #3", says: "Adds opt-in label (joins at #3) · asks in Needs you" });
    for (const [over, edges, text] of [
      [{ moreBlockers: true }, [], "Blocked by more than GitHub lists"],
      [{ blockedBy: ["acme/widgets#1", "acme/widgets#2", "acme/widgets#9"], moreBlockers: true }, [], "Blocked by widgets#1, widgets#2 +1 and more"],
      [{ labels: ["Blocked"] }, [], "Labelled blocked"],
      [{ parent: "acme/widgets#11" }, [], "Held while its parent's ticket is open"],
      [{ warnings: [{ kind: "unresolved", message: "", role: "blocker" }] }, [], "Names a blocker the flow cannot find"],
      [{}, [edge("prStack", 30, 9)], "Stacked on widgets#9"],
      [{}, [edge("fileConflict", 11, 30)], "May wait on a file conflict with widgets#11"],
    ] as const) {
      const got = joins(over as Partial<GraphNode>, {}, [...edges]);
      expect(got).toMatchObject({ at: undefined, hold: text, row: text });
      expect(got.says).toBe(`Adds opt-in label (${text.charAt(0).toLowerCase()}${text.slice(1)}) · once ready, asks in Needs you`);
    }
    const closedBase = view();
    const stackedOnClosed = { ...closedBase, graph: { ...closedBase.graph!, nodes: [...closedBase.graph!.nodes, open(30), open(32, { state: "closed" })], edges: [edge("prStack", 30, 32)] } };
    expect(planItem("acme/widgets#30", ctx(stackedOnClosed))).toMatchObject({ hold: { text: "Stacked on widgets#32" } });
    const m = { title: "M1", dueOn: null };
    const dated = { queue: [issue(1, { milestone: m }), issue(2, { milestone: m })], blocked: [], skipped: [] };
    expect(joins({}, dated).hold).toBe("May also need milestone M1");
    const labelled = open(31, { optIn: { on: true, inFlow: false } });
    const graph = { nodes: [open(30), labelled], edges: [], warnings: [] };
    const holdIn = (over: Partial<FlowView>) => planItem("acme/widgets#30", ctx(view({ blocked: [], skipped: [], graph, ...over })))!.hold?.text;
    expect(holdIn({ queue: [issue(1, { milestone: m })] })).toBe("Also needs milestone M1");
    expect(holdIn({ queue: [] })).toBe("May also need the flow's milestone");
    expect(holdIn({ queue: [issue(1, { milestone: m }), issue(2)] })).toBeUndefined();
    expect(joins({ milestone: m }, dated).at).toBeGreaterThan(0);
  });

  it("says which picks wait when only some can join the queue", () => {
    const f = cast(view(), 9, 5, 6);
    expect(f.add.summary).toBe("Adds opt-in label (joins at #3) · asks in Needs you");
    expect(f.add).toMatchObject({ warnTone: "warn", warning: "acme/widgets#5: blocked by widgets#9." });
  });

  it("names the limit that holds the flow, not only the flow's own", () => {
    const budget = (used: number, cap: number) => ({ used, cap, free: cap - used });
    const capacity = { flow: budget(1, 4), tickets: budget(1, 9), execution: budget(2, 2), room: 0, free: 0, heldBy: "execution" as const, runningWorkers: 2, pendingLaunches: 0, watchers: 0, offers: 0, eligible: 0, runs: [], idleReleaseMinutes: 120 };
    const v = view({ launch: "auto", capacity });
    expect(readyHeaderWhy(v)).toBe("Waiting for a worker slot");
    expect(cast(v, 8).lead.sub).toBe("The queue waits for a worker slot. Launch now skips the wait.");
    expect(cast(v, 8, 6).add.summary).toBe("Adds opt-in label (joins at #3) · auto-launches once a worker slot frees");
    expect(readyHeaderWhy(view({ launch: "auto" }))).toBe("Auto-launches in order");
  });

  it("orders like the server: bytes, not locale, and an unknown date first", () => {
    const at = (repo: string, createdAt: string | null) => ({ repo, number: 1, priority: null, milestone: null, createdAt });
    expect(compareQueueOrder(at("acme/a-b", "2026"), at("acme/a_b", "2026"))).toBe(-1);
    expect(compareQueueOrder(at("acme/a", null), at("acme/b", "2026"))).toBe(-1);
  });

  it("counts paused, waiting and idle tickets apart from active ones", () => {
    const rows = (["run", "launch", "pause", "idle", "wait", "need", "fail"] as const).map((mark) => ({ mark }) as Candidate);
    expect(runningTally(rows)).toEqual({
      total: 7,
      parts: [
        { key: "blocked", mark: "fail", text: "1 blocked" },
        { key: "need", mark: "need", text: "1 need you" },
        { key: "active", mark: "run", text: "2 active" },
        { key: "paused", mark: "pause", text: "1 paused" },
        { key: "waiting", mark: "wait", text: "1 waiting" },
        { key: "idle", mark: "idle", text: "1 idle" },
      ],
    });
  });
});
