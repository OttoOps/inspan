import { describe, expect, it } from "vitest";
import type { BlockedIssue } from "../api/generated/BlockedIssue";
import type { GraphEdge } from "../api/generated/GraphEdge";
import type { GraphNode } from "../api/generated/GraphNode";
import { FlowIndex } from "../panes/needs";
import { dispatchOf, type Ticket } from "../panes/tickets";
import { boardState, exceptionCard, flowView } from "../test/fixtures";
import { node, NOW, ticket } from "../test/tickets";
import { queuedFlow, rootedFlow } from "../test/queued";
import { prChip } from "../panes/issues";
import { backlogOf, blockerProgressOf, cardLeftSaid, ctxOf, depsOf, find, gateClears, goneSaid, hitGroup, holdOrder, initRowOf, issueNextStep, laneSaid, prExact, refNamer, reportInsights, resolve, SHOWN_SUGGESTIONS, ticketNextGates, ticketPr, ticketRoute, ticketStory, workerMins, type Deps } from "./model";

const pr = (n: number) => ({ url: `https://github.com/acme/widgets/pull/${n}`, number: n, state: "open" });

it("inspects the ticket holding an exception and leaves loose requests on their own cards", () => {
  const ask = exceptionCard("th-12");
  const loose = exceptionCard("loose", { id: "x2", token: "tok-2" });
  const board = boardState({ tree: [ticket(12)], cards: [ask, loose] });
  const fx = new FlowIndex(null);
  const d = dispatchOf(board.tree, board.cards, fx, { stallThresholdMins: 240, now: NOW });
  const ctx = ctxOf(board, fx, d, NOW);
  const target = resolve({ kind: "card", key: ask.id }, ctx);
  expect(target).toMatchObject({ kind: "ticket", key: "th-12", card: ask.id });
  expect(cardLeftSaid(target, { kind: "ticket", t: d.tickets[0]!, settled: false }, ctx)).toBe("");
  expect(resolve({ kind: "card", key: loose.id }, ctx)).toEqual({ kind: "card", key: loose.id });
});

it("inspects an initiative with queued work and no ticket, and leads its queued issues back to it", () => {
  const board = boardState({ flow: true, tree: [ticket(12)] });
  const fx = new FlowIndex(queuedFlow());
  const d = dispatchOf(board.tree, board.cards, fx, { stallThresholdMins: board.stallThresholdMins, now: NOW });
  const ctx = ctxOf(board, fx, d, NOW);
  const hit = find({ kind: "init", key: "track:billing" }, ctx);
  if (hit?.kind !== "init") throw new Error("no initiative hit");
  expect(hit.g.id).toBe("track:billing");
  expect(initRowOf(hit, ctx)).toMatchObject({ name: "Billing", queued: 2, ready: 2, open: 0 });
  expect(backlogOf(hit.g, ctx)).toEqual([{ word: "Ready", ids: ["acme/widgets#30", "acme/widgets#31"] }]);
  expect(hitGroup({ kind: "issue", n: fx.nodes.get("acme/widgets#42")! }, ctx)?.id).toBe("epic:acme/widgets#40");
  expect(goneSaid({ kind: "init", key: "track:billing" })).toBe("This initiative has no open tickets or queued work now.");
});

it("lists an issue the flow holds blocked with no open dependency under waiting, as its row does", () => {
  const board = boardState({ flow: true, tree: [ticket(12)] });
  const base = queuedFlow();
  const nodes = (base.graph?.nodes ?? []).map((n) => (n.id === "acme/widgets#43" ? { ...n, flowList: "blocked" } : n));
  const fx = new FlowIndex({ ...base, graph: { nodes, edges: [], warnings: [] } });
  const d = dispatchOf(board.tree, board.cards, fx, { stallThresholdMins: board.stallThresholdMins, now: NOW });
  const ctx = ctxOf(board, fx, d, NOW);
  const hit = find({ kind: "init", key: "epic:acme/widgets#40" }, ctx);
  if (hit?.kind !== "init") throw new Error("no initiative hit");
  expect(initRowOf(hit, ctx)?.blockedIds).toEqual(["acme/widgets#42", "acme/widgets#43"]);
  expect(backlogOf(hit.g, ctx)).toEqual([{ word: "Waiting on dependencies", ids: ["acme/widgets#42", "acme/widgets#43"] }]);
});

it("lists an epic's queued root in the backlog of its row with no ticket, and a run's stalled members as waiting", () => {
  const board = boardState({ flow: true, tree: [ticket(12)] });
  const fx = new FlowIndex(rootedFlow());
  const d = dispatchOf(board.tree, board.cards, fx, { stallThresholdMins: board.stallThresholdMins, now: NOW });
  const ctx = ctxOf(board, fx, d, NOW);
  const hit = find({ kind: "init", key: "epic:acme/widgets#50" }, ctx);
  if (hit?.kind !== "init") throw new Error("no initiative hit");
  expect(backlogOf(hit.g, ctx)).toEqual([
    { word: "Ready", ids: ["acme/widgets#50"] },
    { word: "Done", ids: ["acme/widgets#51"] },
  ]);
  const stalled = find({ kind: "init", key: "run-7" }, ctx);
  if (stalled?.kind !== "init") throw new Error("no run hit");
  expect(stalled.g.queued?.map((q) => q.phase)).toEqual([["blocked"], ["blocked"]]);
  const phone = find({ kind: "init", key: "run-7", includeRollup: true }, ctx);
  if (phone?.kind !== "init") throw new Error("no phone initiative");
  expect(initRowOf(phone, ctx)).toMatchObject({ word: "Blocked", queued: 2, open: 0 });
  expect(backlogOf(stalled.g, ctx)).toEqual([{ word: "Waiting on dependencies", ids: ["acme/widgets#70", "acme/widgets#71"] }]);
});

describe("ticketPr", () => {
  const t: Ticket = { label: "widgets#12", thread: "th-12", pr: pr(81), otherPrs: [pr(82)], workers: [{ thread: "w-1", label: "w", pr: pr(83) }] };

  it("shows the pull request the row picked, not the ticket's first", () => {
    expect(ticketPr(t, null, pr(82).url)?.number).toBe(82);
    expect(ticketPr(t, null, pr(83).url)?.number).toBe(83);
  });

  it("keeps the picked pull request when it leaves the snapshot", () => {
    expect(ticketPr(t, null, pr(82).url)?.number).toBe(82);
    const later: Ticket = { ...t, otherPrs: [] };
    expect(ticketPr(later, null, pr(82).url)).toMatchObject({ number: 82, state: "open" });
    expect(ticketPr(later, null, "https://github.com/acme/widgets/pull/99")?.number).toBe(99);
    expect(ticketPr(later, null, "https://gitlab.acme.test/acme/widgets/-/merge_requests/184")?.number).toBe(184);
  });

  it("falls back to the ticket's own pull request", () => {
    expect(ticketPr(t, null)?.number).toBe(81);
    expect(ticketPr(t, null, "https://example.test/not-a-change")).toBeNull();
  });
});

const id = (n: number) => `acme/widgets#${n}`;
const free = (n: number, over: Partial<GraphNode> = {}) => node(n, null, { ticket: null, ...over });
const fc = (a: number, b: number, files: string[]): GraphEdge => ({ from: id(a), to: id(b), kind: "fileConflict", source: "code", files });
const cd = (a: number, b: number): GraphEdge => ({ from: id(a), to: id(b), kind: "codeDep", source: "code", modules: [`mod${b}`] });

function held(n: number, by: number[]): BlockedIssue {
  return {
    repo: "acme/widgets",
    number: n,
    label: `widgets#${n}`,
    url: `https://github.com/acme/widgets/issues/${n}`,
    title: `Issue ${n}`,
    blockers: [],
    moreBlockers: false,
    external: false,
    fileConflicts: by.map((b) => ({ repo: "acme/widgets", number: b, label: `widgets#${b}`, url: `https://github.com/acme/widgets/issues/${b}`, files: ["src/a.rs"] })),
    priority: null,
    milestone: null,
    createdAt: "2026-12-01T00:00:00Z",
    parent: null,
    unblockedBy: [],
  };
}

function deps(nodes: GraphNode[], edges: GraphEdge[], at: number, blocked: BlockedIssue[] = []): Deps {
  const view = flowView({ graph: { nodes, edges, warnings: [] }, blocked });
  const board = boardState({ flow: true, tree: [] });
  const fx = new FlowIndex(view);
  const d = dispatchOf(board.tree, board.cards, fx, { stallThresholdMins: board.stallThresholdMins, now: NOW });
  return depsOf(fx.nodes.get(id(at))!, ctxOf(board, fx, d, NOW));
}

const ids = (list: readonly { id: string }[]) => list.map((e) => e.id);

describe("depsOf", () => {
  it("keeps real links on top and moves guesses into suggestions", () => {
    const nodes = [
      free(50, { blockedBy: [id(9), id(10), id(14)], parent: id(11) }),
      free(9, { unlocks: [id(50)] }),
      free(10),
      free(11),
      node(12, null),
      free(13, { flowList: "queue" }),
      free(14, { state: "closed" }),
    ];
    const edges: GraphEdge[] = [
      { from: id(50), to: id(10), kind: "blockedBy", source: "body" },
      { from: id(50), to: id(14), kind: "blockedBy", source: "body" },
      { from: id(50), to: id(11), kind: "parent", source: "body" },
      fc(50, 12, ["src/a.rs"]),
      { from: id(50), to: id(13), kind: "codeDep", source: "code", symbols: ["parse"] },
    ];
    const d = deps(nodes, edges, 50);
    expect(d.rows.map((r) => [r.key, ids(r.list), r.list.map((e) => e.tag)])).toEqual([
      ["blockedBy", [id(9), id(10)], ["", "from issue text"]],
      ["parent", [id(11)], ["from issue text"]],
    ]);
    expect(d.suggested.total).toBe(3);
    expect(d.suggested.shown.map((e) => [e.act, e.id, e.why])).toEqual([
      ["fileConflict", id(12), "Edits the same files"],
      ["codeDep", id(13), "This issue uses its code"],
    ]);
    expect(d.suggested.shown[1]?.noun).toBe("code reference");
    expect(d.suggested.rest.map((e) => [e.act, e.id, e.why, e.tag])).toEqual([["blockedBy", id(14), "Closed blocker, from issue text", ""]]);
    expect(d.suggested.said).toBe(
      "These links come from shared files, code references and the issue text. Only a file overlap can hold this issue back, and only with file-conflict serialization on: then this issue waits while the other one runs, and the flow queue never offers or launches the two together.",
    );
    expect(deps([free(50), free(13)], [cd(13, 50)], 50).suggested.shown.concat(deps([free(50), free(13)], [cd(13, 50)], 50).suggested.rest).map((e) => [e.act, e.id, e.why])).toEqual([["codeDepBy", id(13), "Uses this issue's code"]]);
    expect(deps([free(50), free(13)], [cd(50, 13)], 50).suggested.said).toBe("These links come from code references. They do not affect launching.");
  });

  it("keeps a sub-issue whose primary parent is elsewhere out of the top group", () => {
    const nodes = [free(60, { subIssues: [id(61), id(62)] }), free(61, { parent: id(70) }), free(62, { parent: id(60) }), free(70)];
    const edges: GraphEdge[] = [
      { from: id(61), to: id(60), kind: "parent", source: "body" },
      { from: id(62), to: id(60), kind: "parent", source: "body" },
    ];
    const d = deps(nodes, edges, 60);
    expect(d.rows.map((r) => [r.key, ids(r.list)])).toEqual([["subIssues", [id(62)]]]);
    expect(d.suggested.rest.map((e) => [e.act, e.id, e.why])).toEqual([["subIssues", id(61), "Also listed here in the issue text"]]);
    expect(d.suggested.said).toBe("These links come from the issue text. They hold nothing back from launching. A sub-issue listed in the issue text still joins a run launched from this epic.");
  });

  it("marks a file conflict that holds the issue and keeps it on top", () => {
    const nodes = [free(50), node(1, null), free(2)];
    const edges = [fc(1, 50, ["src/a.rs"]), fc(50, 2, ["src/a.rs"])];
    const d = deps(nodes, edges, 50, [held(50, [1])]);
    expect(d.rows.map((r) => [r.key, r.name, r.list.map((e) => [e.id, e.hold])])).toEqual([["fileConflict", "File conflict", [[id(1), "holds"]]]]);
    expect(ids(d.suggested.rest)).toEqual([id(2)]);
    expect(d.suggested.shown).toEqual([]);

    const running = deps([node(50, null), free(2)], [fc(50, 2, ["src/a.rs"])], 50, [held(2, [50])]);
    expect(running.rows.map((r) => r.list.map((e) => [e.id, e.hold]))).toEqual([[[id(2), "waits"]]]);
    expect(running.suggested.total).toBe(0);
  });

  it("folds hub files, ranks running before queued and counts the rest", () => {
    const hub = Array.from({ length: 20 }, (_, i) => 100 + i);
    const code = Array.from({ length: 8 }, (_, i) => 200 + i);
    const nodes = [free(50, { blockedBy: [id(9)] }), free(9), node(1, null), free(2, { flowList: "queue" }), ...hub.map((n) => free(n)), ...code.map((n) => free(n))];
    const edges = [
      ...hub.map((n) => fc(50, n, ["src/board.rs", "src/web.rs"])),
      fc(50, 2, ["src/board.rs", "src/y.rs"]),
      fc(1, 50, ["src/board.rs", "src/x.rs"]),
      ...code.map((n) => cd(50, n)),
    ];
    const d = deps(nodes, edges, 50);
    expect(d.rows.flatMap((r) => r.list)).toHaveLength(1);
    expect(d.suggested.total).toBe(30);
    expect(ids(d.suggested.shown)).toEqual([id(1), id(2)]);
    expect(ids(d.suggested.rest)).toEqual(code.map(id));
    expect(d.suggested.hub?.files).toEqual(["src/board.rs", "src/web.rs"]);
    expect(ids(d.suggested.hub?.list ?? [])).toEqual(hub.map(id));
    expect(d.suggested.shown[0]?.items).toEqual(["src/board.rs", "src/x.rs"]);
  });

  it("counts hub files within the inspected issue's repository", () => {
    const other = (r: string, n: number) => ({ ...free(n), id: `acme/${r}#${n}`, repo: `acme/${r}` });
    const far = ["a", "b", "c"].flatMap((r) => [other(r, 1), other(r, 2)]);
    const edges = [fc(50, 1, ["src/index.ts"]), ...["a", "b", "c"].map((r): GraphEdge => ({ from: `acme/${r}#1`, to: `acme/${r}#2`, kind: "fileConflict", source: "code", files: ["src/index.ts"] }))];
    const d = deps([free(50), node(1, null), ...far], edges, 50);
    expect(d.suggested.hub).toBeNull();
    expect(ids(d.suggested.shown)).toEqual([id(1)]);
  });

  it("caps the shown suggestions", () => {
    const live = Array.from({ length: SHOWN_SUGGESTIONS + 2 }, (_, i) => 300 + i);
    const d = deps([free(50), ...live.map((n) => node(n, null))], live.map((n) => cd(50, n)), 50);
    expect(ids(d.suggested.shown)).toEqual(live.slice(0, SHOWN_SUGGESTIONS).map(id));
    expect(ids(d.suggested.rest)).toEqual(live.slice(SHOWN_SUGGESTIONS).map(id));
  });

  it("says the track in plain words", () => {
    expect(laneSaid(free(1, { track: "board-ux", trackBy: "label" }))).toBe("Track: board-ux.");
    expect(laneSaid(free(1, { track: "epic-a", trackBy: "epic" }))).toBe("Track: epic-a, grouped by its parent epic.");
    expect(laneSaid(free(1, { track: "", trackBy: "none" }))).toBe("");
  });
});

describe("refNamer", () => {
  it("keeps the short ref until another repo shares its name and number", () => {
    const name = refNamer(["acme/widgets#12", "acme/gadgets#12", "globex/widgets#12", "acme/widgets#13"]);
    expect(name("acme/gadgets#12")).toBe("gadgets#12");
    expect(name("acme/widgets#13")).toBe("widgets#13");
    expect(name("acme/widgets#12")).toBe("acme/widgets#12");
    expect(name("globex/widgets#12")).toBe("globex/widgets#12");
    expect(name("ACME/widgets#12")).toBe("ACME/widgets#12");
    expect(refNamer(["acme/widgets#12", "ACME/Widgets#12"])("acme/widgets#12")).toBe("widgets#12");
  });
});

describe("prExact", () => {
  it("names the repository of a pull request so two with the same number stay apart", () => {
    const name = refNamer(["acme/widgets#81", "acme/gadgets#81"]);
    expect(prExact({ url: "https://github.com/acme/widgets/pull/81", number: 81 }, name)).toBe("PR widgets#81");
    expect(prExact({ url: "https://github.com/acme/gadgets/pull/81", number: 81 }, name)).toBe("PR gadgets#81");
    expect(prExact({ url: "https://gitlab.acme.test/acme/widgets/-/merge_requests/9", number: 9 }, refNamer([]))).toBe("MR widgets!9");
    expect(prExact({ url: "", number: 5 }, name)).toBe("PR #5");
  });
});

describe("holdOrder", () => {
  const key = (x: { id: string }) => x.id;
  it("keeps a removed item in its place as gone and adds new items after the held ones", () => {
    const first = holdOrder([{ id: "a", v: 1 }, { id: "b", v: 1 }, { id: "c", v: 1 }], key, null);
    expect(first.list.map((k) => [k.key, k.gone])).toEqual([["a", false], ["b", false], ["c", false]]);
    const next = holdOrder([{ id: "c", v: 2 }, { id: "d", v: 2 }, { id: "a", v: 2 }], key, first.next);
    expect(next.list.map((k) => [k.key, k.gone, k.x.v])).toEqual([
      ["a", false, 2],
      ["b", true, 1],
      ["c", false, 2],
      ["d", false, 2],
    ]);
    const back = holdOrder([{ id: "b", v: 3 }], key, next.next);
    expect(back.list.map((k) => [k.key, k.gone])).toEqual([["a", true], ["b", false], ["c", true], ["d", true]]);
  });

  it("marks failing or conflicted PRs as alert instead of review and computes running worker minutes", () => {
    const failing = prChip({
      url: "https://github.com/acme/atlas/pull/410",
      number: 410,
      state: "open",
      verdict: "checksFailing",
      readiness: { isDraft: false, mergeStateStatus: "BLOCKED", reviewDecision: null, checks: "failing" },
    });
    expect(failing?.mark).toBe("alert");
    expect(failing?.word).toBe("CI failing");

    const dirty = prChip({
      url: "https://github.com/acme/atlas/pull/411",
      number: 411,
      state: "open",
      readiness: { isDraft: false, mergeStateStatus: "DIRTY", reviewDecision: null, checks: "passing" },
    });
    expect(dirty?.mark).toBe("alert");

    const now = Date.parse("2026-12-21T20:00:00Z");
    expect(workerMins({ upAt: "2026-12-21T19:45:00Z" }, "run", now)).toBe(15);
    expect(workerMins({ upAt: "2026-12-21T19:45:00Z" }, "idle", now)).toBeNull();
  });
});

describe("ticketRoute & ticketNextGates", () => {
  it("derives concrete unmet PR gates and downstream unlock hints without inventing data", () => {
    const raw = ticket(12, {
      status: "running",
      workers: [
        {
          thread: "w-1",
          label: "widgets#12 PR 1/2",
          status: "running",
          done: false,
          pr: { url: "https://github.com/acme/widgets/pull/150", number: 150, state: "open", readiness: { isDraft: false, checks: "pending", reviewDecision: null, mergeStateStatus: "UNKNOWN" } },
        },
        {
          thread: "w-2",
          label: "widgets#12 PR 2/2",
          status: "running",
          done: false,
          pr: { url: "https://github.com/acme/widgets/pull/153", number: 153, state: "open", readiness: { isDraft: true, checks: "passing", reviewDecision: null, mergeStateStatus: "CLEAN" } },
        },
      ],
    });
    const nodes = [node(12, null, { unlocks: [id(99)] }), free(99, { blockedBy: [id(12)], flowList: "blocked" })];
    const view = flowView({ graph: { nodes, edges: [], warnings: [] } });
    const board = boardState({ flow: true, tree: [raw] });
    const fx = new FlowIndex(view);
    const d = dispatchOf(board.tree, board.cards, fx, { stallThresholdMins: board.stallThresholdMins, now: NOW });
    const ctx = ctxOf(board, fx, d, NOW);
    const t = d.tickets[0]!;
    const story = ticketStory(t, [], false, ctx);
    const route = ticketRoute(t, [], false, story, fx.nodes.get(id(12))!, null, null, ctx);
    expect(route.stage).toBe(2);
    expect(route.waitingOn.map((g) => g.text)).toEqual(["#150 still in CI", "#153 is still a draft"]);
    expect(route.waitingOn.every((g) => !g.owner)).toBe(true);
    expect(route.stops[0]?.proven).toBe(false);
    expect(route.stops[1]?.proven).toBe(false);
    expect(route.stops[3]?.summary).toContain("Merge gate once #150 & #153 are ready");
    expect(route.stops[3]?.summary).toContain("Merging unlocks widgets#99");
  });

  it("covers every condition kind and marks owner-only waits in amber", () => {
    const makePr = (n: number, readiness: Record<string, unknown>) => ({
      url: `https://github.com/acme/widgets/pull/${n}`,
      number: n,
      state: "open",
      readiness,
    });
    const raw = ticket(12, {
      status: "running",
      paused: true,
      workers: [
        { thread: "w-1", label: "w1", status: "running", done: false, pr: makePr(10, { isDraft: true, checks: "failing", mergeStateStatus: "DIRTY", reviewDecision: "CHANGES_REQUESTED" }) },
        { thread: "w-2", label: "w2", status: "running", done: false, pr: makePr(11, { isDraft: false, checks: "pending", mergeStateStatus: "BEHIND", reviewDecision: "REVIEW_REQUIRED" }) },
      ],
    });
    const board = boardState({ tree: [raw] });
    const d = dispatchOf(board.tree, board.cards, new FlowIndex(null), { stallThresholdMins: board.stallThresholdMins, now: NOW });
    const gates = ticketNextGates(d.tickets[0]!, [], false, null);
    expect(gates.map((g) => [g.key, g.tone, g.text, Boolean(g.owner)])).toEqual([
      ["paused", "need", "Paused by you - resume to continue", true],
      ["cifail:https://github.com/acme/widgets/pull/10", "fail", "#10 needs its checks fixed", false],
      ["dirty:https://github.com/acme/widgets/pull/10", "fail", "#10 has merge conflicts", false],
      ["rc:https://github.com/acme/widgets/pull/10", "fail", "#10 has changes requested", false],
      ["draft:https://github.com/acme/widgets/pull/10", "run", "#10 is still a draft", false],
      ["ci:https://github.com/acme/widgets/pull/11", "run", "#11 still in CI", false],
      ["behind:https://github.com/acme/widgets/pull/11", "run", "#11 is behind base", false],
      ["rev:https://github.com/acme/widgets/pull/11", "run", "#11 waiting for review approval", false],
    ]);

    const openRcRaw = ticket(120, {
      status: "running",
      pr: makePr(810, {
        isDraft: false,
        checks: "passing",
        mergeStateStatus: "BLOCKED",
        reviewDecision: "CHANGES_REQUESTED",
        requestedChanges: {
          total: 2,
          items: [
            { id: 1, summary: "Keep coupon above total", path: "a.tsx", line: 10, author: "rev", excerpt: "move it" },
            { id: 2, summary: "Hide empty row", path: "b.tsx", line: 12, author: "rev", excerpt: "hide it" },
          ],
        },
      }),
    });
    const openRcD = dispatchOf(boardState({ tree: [openRcRaw] }).tree, [], new FlowIndex(null), { stallThresholdMins: 240, now: NOW });
    expect(ticketNextGates(openRcD.tickets[0]!, [], false, null)).toMatchObject([
      { key: "rc:https://github.com/acme/widgets/pull/810", tone: "fail", text: "2 requested changes to fix, then a re-review" },
    ]);

    const rcGate = (read: Record<string, unknown>) => {
      const rcRaw = ticket(121, {
        status: "running",
        pr: makePr(811, { isDraft: false, checks: "passing", mergeStateStatus: "BLOCKED", reviewDecision: "CHANGES_REQUESTED", ...read }),
      });
      const rcD = dispatchOf(boardState({ tree: [rcRaw] }).tree, [], new FlowIndex(null), { stallThresholdMins: 240, now: NOW });
      return ticketNextGates(rcD.tickets[0]!, [], false, null).map((g) => [g.tone, g.text]);
    };
    expect(rcGate({ requestedChanges: { total: 0, items: [] } })).toEqual([["run", "#811 waiting on reviewer re-review"]]);
    expect(rcGate({})).toEqual([["fail", "#811 has changes requested"]]);

    const stuckBoard = boardState({ tree: [ticket(13, { thread: null, joined: false, status: "stuck", workers: [], pr: null })] });
    const stuckD = dispatchOf(stuckBoard.tree, [], new FlowIndex(null), { stallThresholdMins: 240, now: NOW });
    expect(ticketNextGates(stuckD.tickets[0]!, [], false, null)).toMatchObject([{ key: "stuck", tone: "need", owner: true }]);

    const doneBoard = boardState({ tree: [ticket(14, { done: true, status: "done", workers: [], pr: null })] });
    const doneD = dispatchOf(doneBoard.tree, [], new FlowIndex(null), { stallThresholdMins: 240, now: NOW });
    expect(ticketNextGates(doneD.tickets[0]!, [], false, null)).toMatchObject([{ key: "settle", tone: "need", text: "Ready for you to settle", owner: true }]);
  });

  it("counts an open pull request of a finished worker", () => {
    const pull = (n: number, reviewDecision: string, mergeStateStatus = "CLEAN") => ({
      url: `https://github.com/acme/widgets/pull/${n}`,
      number: n,
      state: "open",
      readiness: { isDraft: false, checks: "passing", reviewDecision, mergeStateStatus },
    });
    const worker = (n: number, done: boolean, pr: unknown) => ({ thread: `w-${n}`, label: `w${n}`, status: done ? "done" : "running", done, pr });
    const routeOf = (...workers: unknown[]) => {
      const board = boardState({ tree: [ticket(20, { status: "running", workers, pr: null } as never)] });
      const fx = new FlowIndex(null);
      const d = dispatchOf(board.tree, board.cards, fx, { stallThresholdMins: 240, now: NOW });
      const ctx = ctxOf(board, fx, d, NOW);
      const t = d.tickets[0]!;
      return ticketRoute(t, [], false, ticketStory(t, [], false, ctx), null, null, null, ctx);
    };
    const both = routeOf(worker(1, false, pull(30, "APPROVED")), worker(2, true, pull(31, "REVIEW_REQUIRED", "BLOCKED")));
    expect(both.stage).toBe(3);
    expect(both.stops[2]?.proven).toBe(false);
    expect(both.waitingOn.map((g) => g.text)).toEqual(["#31 waiting for review approval"]);
    expect(routeOf(worker(1, true, pull(30, "APPROVED"))).waitingOn.map((g) => g.text)).toEqual(["Ready for the merge gate"]);
    expect(routeOf(worker(1, true, { ...pull(30, "APPROVED"), state: "merged" })).waitingOn.map((g) => g.key)).toEqual(["idle-build"]);
  });

  it("names the limit that holds a queued issue and its own place in the queue", () => {
    const q = (n: number) => ({ repo: "acme/widgets", number: n, label: `widgets#${n}`, url: "", title: `Issue ${n}`, priority: null, milestone: null, createdAt: "", parent: null, unblockedBy: [] });
    const said = (over: Record<string, unknown>) => {
      const nodes = [free(1, { flowList: "queue", tracked: true, ready: true }), free(2, { flowList: "queue", tracked: true, ready: true })];
      const view = flowView({ enabled: true, launch: "ask", free: 0, active: 4, maxTickets: 4, queue: [q(1), q(2)], graph: { nodes, edges: [], warnings: [] }, ...over } as never);
      const board = boardState({ flow: true });
      const fx = new FlowIndex(view);
      const d = dispatchOf(board.tree, board.cards, fx, { stallThresholdMins: 240, now: NOW });
      return issueNextStep(fx.nodes.get(id(2))!, [], ctxOf(board, fx, d, NOW));
    };
    const cap = (heldBy: string | null, room: number) => ({
      flow: { used: 1, cap: 4, free: 3 }, tickets: { used: 12, cap: 12, free: 0 }, execution: { used: 40, cap: 40, free: 0 }, room, free: room, heldBy,
      runningWorkers: 0, pendingLaunches: 0, watchers: 0, offers: 0, eligible: 2, runs: [], idleReleaseMinutes: 120,
    });
    expect(said({}).nowDetail).toBe("In the ready queue, 2 of 2.");
    expect(said({}).nextDetail).toBe("Flow limit full: 4 of 4 in use, 1 ready ahead. Waits until a flow ticket finishes or is paused.");
    expect(said({ active: 5 }).nextDetail).toBe("Flow limit full: 5 of 4 in use, 1 ready ahead. Waits until 2 flow tickets finish or are paused.");
    expect(said({ active: 1 }).nextDetail).toBe("No slot free, 1 ready ahead. Waits until one frees.");
    expect(said({ capacity: cap("tickets", 0) }).nextDetail).toBe("Ticket cap full: 12 of 12 in use, 1 ready ahead. Waits until one frees.");
    expect(said({ capacity: cap("execution", 0) }).nextDetail).toBe("Execution slots full: 40 of 40 in use, 1 ready ahead. Waits until one frees.");
    expect(said({ capacity: cap(null, 1) })).toMatchObject({ nextTitle: "Waits for a slot", nextDetail: "Room for 1 more ticket, 1 ready ahead. Waits until its turn comes." });
    expect(said({ capacity: cap(null, 3) })).toMatchObject({ nextTitle: "Offered next", nextDetail: "3 of 4 flow slots free, 1 ready ahead." });
    expect(said({ capacity: cap(null, 3), launch: "auto" }).nextTitle).toBe("Starts next");
    expect(said({ capacity: cap(null, 3), launch: "off" })).toMatchObject({ nextTitle: "Launch off", nextDetail: "Auto-launch is off. Launch it from Plan work." });
    expect(said({ enabled: false })).toMatchObject({ nowDetail: "No open blocker.", nextTitle: "Launch by hand", nextDetail: "Flow is off. Launch it from Plan work." });
    const wait = (kind: string, next: string, hold = "enforced") => ({ capacity: cap(null, 3), queue: [q(1), { ...q(2), wait: { kind, actor: "planner", hold, next, targets: [] } }] });
    expect(said(wait("runPaused", "the run resumes"))).toMatchObject({ nextTitle: "Run paused", nextDetail: "Waits until the run resumes." });
    expect(said(wait("offered", "you answer its launch card", "none"))).toMatchObject({ nextTitle: "Offered", nextDetail: "Moves on when you answer its launch card." });
    expect(said({ ...wait("flowFull", "a flow ticket finishes: 4 of 4 flow slots are in use"), capacity: undefined })).toMatchObject({ nextTitle: "Flow limit full", nextDetail: "Waits until a flow ticket finishes: 4 of 4 flow slots are in use." });
    const capped = (key: string) => {
      const w = wait("capFull", "one closes");
      return { ...w, launch: "off", capacity: cap("flow", 0), queue: w.queue.map((x) => ("wait" in x ? { ...x, wait: { ...x.wait, targets: [{ kind: "setting", key }] } } : x)) };
    };
    expect(said(capped("maxTicketsTotal")).nextDetail).toBe("Ticket cap full: 12 of 12 in use. Waits until one closes.");
    expect(said({ ...capped("maxTicketsTotal"), capacity: undefined }).nextDetail).toBe("Waits until one closes.");
    expect(said(capped("maxActiveWork")).nextDetail).toBe("Execution slots full: 40 of 40 in use. Waits until one closes.");
  });

  it("clears a condition only on positive evidence", () => {
    const url = (n: number) => `https://github.com/acme/widgets/pull/${n}`;
    const clearsOf = (pr: Record<string, unknown> | null, more: Record<string, unknown> = {}, settled = false) => {
      const raw = ticket(17, { status: "running", workers: [], pr: pr && { url: url(10), number: 10, state: "open", ...pr }, ...more } as never);
      const d = dispatchOf(boardState({ tree: [raw] }).tree, [], new FlowIndex(null), { stallThresholdMins: 240, now: NOW });
      return gateClears(d.tickets[0]!, settled);
    };
    const kinds = ["cifail", "dirty", "rc", "draft", "ci", "behind", "rev"];
    const proven = (m: Map<string, string>) => kinds.filter((k) => m.has(`${k}:${url(10)}`));

    expect(proven(clearsOf({ readiness: { isDraft: true, checks: "failing", mergeStateStatus: "UNKNOWN", reviewDecision: "CHANGES_REQUESTED" } }))).toEqual([]);
    expect(proven(clearsOf({ readiness: { isDraft: true, checks: "pending", mergeStateStatus: "DIRTY", reviewDecision: null } }))).toEqual([]);
    expect(proven(clearsOf({ readiness: null }))).toEqual([]);
    expect(proven(clearsOf({ state: "closed", readiness: { isDraft: false, checks: "passing", mergeStateStatus: "CLEAN", reviewDecision: "APPROVED" } }))).toEqual([]);
    expect(proven(clearsOf({ readiness: { isDraft: false, checks: "passing", mergeStateStatus: "BEHIND", reviewDecision: null } }))).toEqual(["cifail", "draft", "ci"]);
    for (const mergeStateStatus of ["", "BLOCKED", "DRAFT", "UNKNOWN"]) {
      expect(proven(clearsOf({ readiness: { isDraft: true, checks: null, mergeStateStatus, reviewDecision: null } }))).toEqual([]);
    }
    expect(proven(clearsOf({ readiness: { isDraft: false, checks: "passing", mergeStateStatus: "CLEAN", reviewDecision: "APPROVED" } }))).toEqual(kinds);
    const rule = (readiness: Record<string, unknown>) => clearsOf({ readiness: { isDraft: false, checks: "passing", mergeStateStatus: "CLEAN", reviewDecision: "APPROVED", ...readiness } }).get(`blocked:${url(10)}`);
    expect(rule({})).toBe("#10 can merge");
    expect(rule({ mergeStateStatus: "UNSTABLE" })).toBe("#10 can merge");
    for (const held of [{ mergeStateStatus: "UNSTABLE", checks: "failing" }, { mergeStateStatus: "UNSTABLE", checks: null }, { checks: "pending" }, { isDraft: true }, { reviewDecision: "REVIEW_REQUIRED" }, { reviewDecision: "CHANGES_REQUESTED" }, { mergeStateStatus: "BLOCKED" }]) {
      expect(rule(held)).toBeUndefined();
    }
    const merged = clearsOf({ state: "merged", readiness: null });
    expect(new Set(kinds.map((k) => merged.get(`${k}:${url(10)}`)))).toEqual(new Set(["#10 merged"]));

    expect(clearsOf(null).has("idle-build")).toBe(false);
    expect(merged.has("build")).toBe(false);
    expect(clearsOf({ readiness: null }).get("build")).toBe("#10 opened");
    expect(clearsOf(null, { done: true }).size).toBe(0);
    expect(clearsOf(null, { joined: false, pr: { url: url(10), number: 10, state: "open" } }).has("join")).toBe(false);
    expect(clearsOf(null, { paused: true }).has("paused")).toBe(false);
    expect(clearsOf(null).get("paused")).toBe("Resumed");
    expect(clearsOf(null).has("settle")).toBe(false);
    expect(clearsOf(null, {}, true).get("settle")).toBe("Settled");
  });

  it("marks passed stages as unproven unless data proves approval or merge, and times a stage only when the feed proves its start", () => {
    const rawUnproven = ticket(15, {
      status: "idle",
      pr: { url: "https://github.com/acme/widgets/pull/152", number: 152, state: "open", verdict: "ready", readiness: { isDraft: false, checks: "passing", reviewDecision: null, mergeStateStatus: "CLEAN" } },
    });
    const feed = [
      { handle: "f1", ticket: "th-15", label: "widgets#15", head: "**PR 1 worker launched**", kind: "note", activity: null, iso: "2026-12-01T08:00:00Z", at: "08:00" },
      { handle: "f2", ticket: "th-15", label: "widgets#15", head: "Implemented v2", kind: "note", activity: "implementation", iso: "2026-12-01T08:30:00Z", at: "08:30" },
      { handle: "f3", ticket: "th-15", label: "widgets#15", head: "All checks passed", kind: "note", activity: "review", iso: "2026-12-01T09:15:00Z", at: "09:15" },
    ];
    const board = boardState({ tree: [rawUnproven], feed: feed as never });
    const fx = new FlowIndex(null);
    const d = dispatchOf(board.tree, board.cards, fx, { stallThresholdMins: 240, now: NOW });
    const ctx = ctxOf(board, fx, d, NOW);
    const t = d.tickets[0]!;
    const route = ticketRoute(t, [], false, ticketStory(t, [], false, ctx), null, null, null, ctx);
    expect(route.stage).toBe(3);
    expect(route.stops[0]).toMatchObject({ status: "past", proven: false, duration: null });
    expect(route.stops[1]).toMatchObject({ status: "past", proven: false, duration: "1h 15m" });
    expect(route.stops[2]).toMatchObject({ status: "past", proven: false, duration: null });
    const cutBoard = boardState({ tree: [rawUnproven], feed: feed.slice(1) as never });
    const cutCtx = ctxOf(cutBoard, fx, d, NOW);
    expect(ticketRoute(t, [], false, ticketStory(t, [], false, cutCtx), null, null, null, cutCtx).stops.map((x) => x.duration)).toEqual([null, null, null, null]);

    const rawApproved = ticket(16, {
      status: "idle",
      pr: { url: "https://github.com/acme/widgets/pull/153", number: 153, state: "open", verdict: "ready", readiness: { isDraft: false, checks: "passing", reviewDecision: "APPROVED", mergeStateStatus: "CLEAN" } },
    });
    const b2 = boardState({ tree: [rawApproved] });
    const d2 = dispatchOf(b2.tree, [], fx, { stallThresholdMins: 240, now: NOW });
    const ctx2 = ctxOf(b2, fx, d2, NOW);
    const t2 = d2.tickets[0]!;
    const route2 = ticketRoute(t2, [], false, ticketStory(t2, [], false, ctx2), null, null, null, ctx2);
    expect(route2.stops[2]).toMatchObject({ status: "past", proven: true });

    const landed = (prs: Record<string, unknown>[], settled = false) => {
      const [first, ...rest] = prs.map((x, k) => ({ url: `https://github.com/acme/widgets/pull/${k + 1}`, number: k + 1, readiness: null, ...x }));
      const b = boardState({ tree: [ticket(18, { done: true, status: "done", pr: first ?? null, otherPrs: rest } as never)] });
      const dd = dispatchOf(b.tree, [], fx, { stallThresholdMins: 240, now: NOW });
      const c = ctxOf(b, fx, dd, NOW);
      return ticketRoute(dd.tickets[0]!, [], settled, ticketStory(dd.tickets[0]!, [], settled, c), null, null, null, c).stops[3]!.proven;
    };
    expect(landed([{ state: "merged" }])).toBe(true);
    expect(landed([{ state: "merged" }, { state: "open" }])).toBe(false);
    expect(landed([{ state: "closed" }])).toBe(false);
    expect(landed([], true)).toBe(false);
  });

  it("files a report under the stage it belongs to, not under a word in its text", () => {
    const raw = ticket(19, { status: "running", workers: [], pr: { url: "https://github.com/acme/widgets/pull/9", number: 9, state: "open", readiness: null } });
    const note = (handle: string, at: string, head: string, activity: string | null) => ({ handle, ticket: "th-19", label: "widgets#19", head, kind: "note", activity, iso: `2026-12-01T${at}:00Z`, at });
    const feed = [
      note("d", "10:20", "Started review of the merge gate", "review"),
      note("c", "10:00", "Started server and fixed the failing test", null),
      note("b", "09:40", "**PR 1 worker launched:** model-v4", null),
      note("a", "09:30", "Reindex queued.", null),
    ];
    const stopsOf = (notes: typeof feed) => {
      const board = boardState({ tree: [raw], feed: notes as never });
      const fx = new FlowIndex(null);
      const d = dispatchOf(board.tree, board.cards, fx, { stallThresholdMins: 240, now: NOW });
      const ctx = ctxOf(board, fx, d, NOW);
      const t = d.tickets[0]!;
      return ticketRoute(t, [], false, ticketStory(t, [], false, ctx), null, null, null, ctx).stops;
    };
    const stops = stopsOf(feed);
    expect(stops.map((x) => x.events.map((e) => e.key))).toEqual([["a"], ["c", "b"], ["d"], []]);
    expect(stops.map((x) => x.duration)).toEqual([null, "40m", "10m", null]);
    const second = stopsOf([feed[0]!, feed[1]!, note("b2", "09:40", "**PR 2 worker launched:** model-v4", null)]);
    expect(second.map((x) => x.events.map((e) => e.key))).toEqual([[], ["c", "b2"], ["d"], []]);
    expect(second.map((x) => x.duration)).toEqual([null, null, null, null]);
  });

  it("names every open PR's own condition, across repositories and in the merge queue", () => {
    const at = (repo: string, n: number, over: Record<string, unknown>) => ({ url: `https://github.com/acme/${repo}/pull/${n}`, number: n, state: "open", ...over });
    const ok = { isDraft: false, checks: "passing", reviewDecision: null };
    const said = (own: Record<string, unknown>, ...other: Record<string, unknown>[]) => {
      const b = boardState({ tree: [ticket(20, { status: "running", workers: [], pr: own, otherPrs: other } as never)] });
      const t = dispatchOf(b.tree, [], new FlowIndex(null), { stallThresholdMins: 240, now: NOW }).tickets[0]!;
      return ticketNextGates(t, [], false, null).map((g) => g.text);
    };
    expect(said(at("widgets", 5, { state: "queued" }))).toEqual(["#5 is in the merge queue"]);
    expect(said(at("widgets", 5, { readiness: { ...ok, mergeStateStatus: "BLOCKED" } }))).toEqual(["#5 held by a merge rule"]);
    expect(said(at("widgets", 5, { readiness: { ...ok, mergeStateStatus: "UNKNOWN" } }))).toEqual(["#5 merge state not known yet"]);
    expect(said(at("widgets", 5, { readiness: null }))).toEqual(["#5 checks and review not read yet"]);
    expect(said(at("widgets", 5, { readiness: { ...ok, mergeStateStatus: "CLEAN" } }))).toEqual(["Ready for the merge gate"]);
    expect(said(at("widgets", 5, { readiness: { ...ok, mergeStateStatus: "UNSTABLE" } }))).toEqual(["Ready for the merge gate"]);
    expect(said(at("widgets", 5, { readiness: { ...ok, checks: null, mergeStateStatus: "UNSTABLE" } }))).toEqual(["#5 checks not read yet"]);
    expect(said(at("widgets", 5, { readiness: { ...ok, isDraft: true } }), at("gizmo", 5, { readiness: { ...ok, checks: "pending" } }))).toEqual(["#5 is still a draft", "acme/gizmo#5 still in CI"]);
  });

  it("handles sparse idle tickets with no workers or PRs cleanly", () => {
    const board = boardState({ tree: [ticket(40, { status: "idle", workers: [], pr: null })] });
    const d = dispatchOf(board.tree, board.cards, new FlowIndex(null), { stallThresholdMins: board.stallThresholdMins, now: NOW });
    expect(ticketNextGates(d.tickets[0]!, [], false, null).map((g) => g.text)).toEqual(["Waiting for a worker to open a PR"]);
  });
});

describe("blockerProgressOf & issueNextStep", () => {
  it("reports live blocker stage, PRs, note and flow slot capacity for a blocked issue", () => {
    const runningBlocker = ticket(101, {
      status: "running",
      title: "Split sync write path",
      last: { kind: "note", head: "Rebased on main", iso: "2026-12-01T10:27:00Z", at: "10:27" } as never,
      pr: { url: "https://github.com/acme/widgets/pull/150", number: 150, state: "open", readiness: { isDraft: false, checks: "pending", reviewDecision: null, mergeStateStatus: "UNKNOWN" } },
    });
    const nodes = [
      node(101, null, { title: "Split sync write path", unlocks: [id(910)] }),
      free(910, { title: "Migrate checkpoints", blockedBy: [id(101)], flowList: "blocked", tracked: true }),
    ];
    const view = flowView({ enabled: true, free: 0, active: 4, maxTickets: 4, queue: [{ repo: "acme/widgets", number: 1, label: "widgets#1", url: "", title: "Next", priority: null, milestone: null, createdAt: "", parent: null, unblockedBy: [] }], graph: { nodes, edges: [], warnings: [] } });
    const board = boardState({ flow: true, tree: [runningBlocker as never] });
    const fx = new FlowIndex(view);
    const d = dispatchOf(board.tree, board.cards, fx, { stallThresholdMins: board.stallThresholdMins, now: NOW });
    const ctx = ctxOf(board, fx, d, NOW);
    const n910 = fx.nodes.get(id(910))!;
    const blockers = blockerProgressOf(n910, ctx);
    expect(blockers).toHaveLength(1);
    expect(blockers[0]?.live?.stageLabel).toBe("Review");
    expect(blockers[0]?.live?.prs).toEqual([{ num: "#150", word: "CI", mark: "pr-review" }]);
    expect(blockers[0]?.live?.note).toBe("Rebased on main");
    const next = issueNextStep(n910, blockers, ctx);
    expect(next.nowTitle).toBe("Blocked");
    expect(next.nextTitle).toBe("Joins ready queue");
    expect(next.nextDetail).toBe("Once unblocked, it joins the ready queue. Flow limit full: 4 of 4 in use, 1 ready ahead.");
  });

  it("tells an issue outside the flow the way in that is open to it", () => {
    const next = (over: Record<string, unknown>, launch = "ask", enabled = true) => {
      const nodes = [free(101), free(910, { blockedBy: [id(101)], flowList: "blocked", ...over } as never)];
      const board = boardState({ flow: true });
      const fx = new FlowIndex(flowView({ enabled, launch, graph: { nodes, edges: [], warnings: [] } } as never));
      const ctx = ctxOf(board, fx, dispatchOf(board.tree, board.cards, fx, { stallThresholdMins: 240, now: NOW }), NOW);
      const n = fx.nodes.get(id(910))!;
      return issueNextStep(n, blockerProgressOf(n, ctx), ctx).nextDetail;
    };
    const off = { optIn: { on: false, inFlow: false } };
    expect(next(off)).toBe("In flow is under Edit settings. The flow then offers you a launch card once it is unblocked.");
    expect(next(off, "auto")).toBe("In flow is under Edit settings. The flow then starts it once it is unblocked.");
    expect(next(off, "off")).toBe("Launch it from Plan work once it is unblocked.");
    expect(next(off, "auto", false)).toBe("Flow is off. Launch it from Plan work once it is unblocked.");
    expect(next({ optIn: { on: false, inFlow: false, locked: "Another board owns this issue" } })).toBe("Another board owns this issue.");
    expect(next({ optIn: { on: true, inFlow: false } })).toBe("Labelled for flow, but another flow rule keeps it out.");
  });

  it("keeps the shared files of a blocker that is also a file conflict", () => {
    const conflict = { repo: "acme/widgets", number: 101, label: "widgets#101", url: "", files: ["src/sync.rs"] };
    const row = { repo: "acme/widgets", number: 910, label: "widgets#910", url: "", title: "", priority: null, milestone: null, createdAt: "", parent: null, unblockedBy: [], blockers: [], moreBlockers: false, external: false, fileConflicts: [conflict] };
    const board = boardState({ flow: true });
    const fx = new FlowIndex(flowView({ enabled: true, blocked: [row], graph: { nodes: [free(101), free(910, { blockedBy: [id(101)], flowList: "blocked" })], edges: [], warnings: [] } } as never));
    const ctx = ctxOf(board, fx, dispatchOf(board.tree, board.cards, fx, { stallThresholdMins: 240, now: NOW }), NOW);
    expect(blockerProgressOf(fx.nodes.get(id(910))!, ctx)).toMatchObject([{ id: id(101), kind: "blocker", conflict: true, files: ["src/sync.rs"] }]);
  });

  it("counts blockers apart from a running ticket that holds the same files", () => {
    const row = { repo: "acme/widgets", number: 910, label: "widgets#910", url: "", title: "", priority: null, milestone: null, createdAt: "", parent: null, unblockedBy: [], blockers: [], moreBlockers: false, external: false, fileConflicts: [102, 103].map((number) => ({ repo: "acme/widgets", number, label: `widgets#${number}`, url: "", files: ["src/sync.rs"] })) };
    const said = (blockedBy: string[], conflicts = 1) => {
      const board = boardState({ flow: true });
      const fx = new FlowIndex(flowView({ enabled: true, blocked: [{ ...row, fileConflicts: row.fileConflicts.slice(0, conflicts) }], graph: { nodes: [free(101), free(102), free(103), free(910, { blockedBy, flowList: "blocked" })], edges: [], warnings: [] } } as never));
      const ctx = ctxOf(board, fx, dispatchOf(board.tree, board.cards, fx, { stallThresholdMins: 240, now: NOW }), NOW);
      const n = fx.nodes.get(id(910))!;
      return issueNextStep(n, blockerProgressOf(n, ctx), ctx).nowDetail;
    };
    expect(said([id(101)])).toBe("1 open blocker must finish first. It also shares files with a running ticket.");
    expect(said([id(101)], 2)).toBe("1 open blocker must finish first. It also shares files with 2 running tickets.");
    expect(said([])).toBe("Held by a file conflict with a running ticket.");
  });
});

describe("reportInsights", () => {
  it("surfaces severity, overlapping active tickets and launch capacity for a triage report", () => {
    const active = ticket(101, { status: "running", repo: "acme/widgets", title: "Split the sync engine write path" });
    const report = {
      id: "r1",
      repo: "acme/widgets",
      number: 490,
      label: "widgets#490",
      url: "https://github.com/acme/widgets/issues/490",
      title: "Sync deletes pending invoices after disconnect",
      note: "",
      thread: "th-rev",
      threadTitle: "Review",
      threadLink: null,
      at: "2026-12-01T10:00:00Z",
      atLocal: "10:00",
      dismissed: false,
      dismissedAt: null,
      dismissedAtLocal: null,
      restoredAt: null,
      checkedAtLocal: null,
      coveredBy: [],
      github: { state: "open" as const, checkedAt: "2026-12-01T10:29:00Z", stale: null, nodeId: null, repoId: null, repo: "acme/widgets", number: 490, closedAt: null, history: [] },
      disposition: "triage" as const,
      reason: "open" as const,
      why: "Open on GitHub.",
      route: null,
    };
    const board = boardState({
      tree: [active as never],
      newIssues: [report],
      capacity: {
        slotsUsed: 2,
        slotsCap: 8,
        slotsFree: 6,
        activeWorkUsed: 1,
        activeWorkCap: 8,
        activeWorkFree: 7,
        activeRunningWorkers: 1,
        waitingPersonOpenTickets: 0,
        waitingPersonLaunchOffers: 0,
      },
    });
    const fx = new FlowIndex(null);
    const d = dispatchOf(board.tree, board.cards, fx, { stallThresholdMins: board.stallThresholdMins, now: NOW });
    const ctx = ctxOf(board, fx, d, NOW);
    const ins = reportInsights(report, ctx);
    expect(ins.severity.tier).toBe(3);
    expect(ins.severity.plainReason).toContain("deletes");
    expect(ins.overlaps.map((o) => o.ticket.label)).toEqual(["widgets#101"]);
    expect(ins.room?.free).toBe(6);
  });
});
