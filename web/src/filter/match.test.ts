import { describe, expect, it } from "vitest";
import type { BoardState } from "../api/generated/BoardState";
import { FlowIndex } from "../panes/needs";
import { prRows } from "../panes/prs";
import { dispatchOf, ticketsOf, type Ticket } from "../panes/tickets";
import { boardState, card, exceptionCard, newIssue } from "../test/fixtures";
import { flowWith, node, NOW, pr, rollup, ticket, worker } from "../test/tickets";
import { billing, queuedFlow } from "../test/queued";
import { describeSpec, filterOf, normSpec, specKey } from "./contexts";
import { gitlabRepos, lookupOf, reposOf } from "./lookup";
import { cardDesc, extOf, filterCtx, filtering, groupMatches, knownPlaces, matches, NO_FILTER, phaseOf, placeMatch, prDesc, projectValues, settledDesc, shownCount, ticketDesc, type Filter, termsOf, textHit, withQueuedRepos } from "./match";

const f = (over: Partial<{ projects: string[]; statuses: string[]; kinds: string[]; q: string }> = {}): Filter => filterOf(over);
const tix = (b: BoardState) => ticketsOf(b.tree);
const one = (b: BoardState, i = 0) => tix(b)[i] as Ticket;

function board(over: Partial<BoardState> = {}) {
  return boardState({
    tree: [
      ticket(12, { status: "running", workers: [worker("w-12", { status: "running", pr: pr(605, { readiness: { checks: "pending" } }) })] }),
      ticket(30, { issue: "acme/gizmo#30", label: "gizmo#30", repo: "acme/gizmo", title: "Gizmo crash fix", paused: true, status: "paused" }),
      ticket(40, { repo: null, project: { id: "p-40", title: "Ledger" }, label: "ledger#40", issue: null, title: "Ledger import" }),
    ],
    cards: [card({ id: "c1", ticket: "th-30", kind: "blocker", label: "gizmo#30", repo: "acme/gizmo", text: "Tests fail on main" })],
    ...over,
  });
}

describe("filter matching", () => {
  it("knows when a filter is on", () => {
    expect(filtering(NO_FILTER)).toBe(false);
    expect(filtering(f({ q: "  " }))).toBe(false);
    expect(filtering(f({ q: "x" }))).toBe(true);
    expect(filtering(f({ kinds: ["gate"] }))).toBe(true);
  });

  it("works out every phase a ticket holds", () => {
    const b = board();
    const ext = new Set(["th-12"]);
    const running = one(b);
    expect(phaseOf(running, [], ext).sort()).toEqual(["external", "pr-review", "running"]);
    const green = { ...running, workers: [worker("w", { pr: pr(1, { readiness: { checks: "passing", mergeStateStatus: "CLEAN" } }) })] };
    expect(phaseOf(green, [], new Set())).toContain("pr-green");
    expect(phaseOf(one(b, 1), b.cards, new Set()).sort()).toEqual(["blocked", "paused", "waiting"]);
    expect(phaseOf({ ...running, done: true }, [], new Set())).toEqual(["done"]);
    expect(phaseOf({ ...running, workers: [], status: "stuck" }, [], new Set())).toEqual(["blocked"]);
    expect(phaseOf({ ...running, workers: [] }, [card({ kind: "gate" })], new Set())).toEqual(["waiting"]);
  });

  it("shows an exception on its requesting ticket in dispatch and filters without making it a gate", () => {
    const ask = exceptionCard("th-12");
    const b = board({ cards: [ask, exceptionCard("loose", { id: "x2" })] });
    const ctx = filterCtx(b, new Set());
    const d = dispatchOf(b.tree, b.cards, new FlowIndex(null), { stallThresholdMins: 240, now: NOW });
    expect(d.needs.get("th-12")).toEqual([ask]);
    expect(d.groups.flatMap((g) => g.rows).find((r) => r.t.thread === "th-12")).toMatchObject({ st: "need", open: [ask] });
    expect(ticketDesc(one(b), ctx).phase).toContain("waiting");
    expect(cardDesc(ask, ctx).phase).toContain("pr-review");
    expect(cardDesc(ask, ctx).kind).toBe("exception");
    expect(ask.ticket).toBeNull();
  });

  it("matches statuses through the ticket a card belongs to", () => {
    const b = board();
    const ctx = filterCtx(b, new Set());
    expect(matches(ticketDesc(one(b, 1), ctx), f({ statuses: ["blocked"] }), ctx.known)).toBe(true);
    expect(matches(ticketDesc(one(b), ctx), f({ statuses: ["blocked"] }), ctx.known)).toBe(false);
    expect(matches(cardDesc(b.cards[0]!, ctx), f({ statuses: ["paused"] }), ctx.known)).toBe(true);
    expect(matches(cardDesc(card({ ticket: null, kind: "escalate" }), ctx), f({ statuses: ["blocked"] }), ctx.known)).toBe(true);
    expect(matches(cardDesc(card({ ticket: null }), ctx), f({ statuses: ["waiting"] }), ctx.known)).toBe(true);
  });

  it("finds a card by the cause it shares with other cards", () => {
    const b = board();
    const ctx = filterCtx(b, new Set());
    const held = card({ kind: "blocker", text: "Fix main first?", cause: "acme/gizmo main red: pools" });
    expect(matches(cardDesc(held, ctx), f({ q: "pools" }), ctx.known)).toBe(true);
    expect(matches(cardDesc(card({ kind: "blocker", text: "Fix main first?" }), ctx), f({ q: "pools" }), ctx.known)).toBe(false);
  });

  it("narrows only cards by kind", () => {
    const b = board();
    const ctx = filterCtx(b, new Set());
    const kinds = f({ kinds: ["gate"] });
    expect(matches(cardDesc(b.cards[0]!, ctx), kinds, ctx.known)).toBe(false);
    expect(matches(cardDesc(card({ kind: "gate" }), ctx), kinds, ctx.known)).toBe(true);
    expect(matches(ticketDesc(one(b), ctx), kinds, ctx.known)).toBe(true);
  });

  it("matches a place by project id, repo or title, ignoring case", () => {
    const b = board();
    const ctx = filterCtx(b, new Set());
    expect(matches(ticketDesc(one(b), ctx), f({ projects: ["ACME/Widgets"] }), ctx.known)).toBe(true);
    expect(matches(ticketDesc(one(b, 2), ctx), f({ projects: ["p-40"] }), ctx.known)).toBe(true);
    expect(matches(ticketDesc(one(b, 2), ctx), f({ projects: ["ledger"] }), ctx.known)).toBe(true);
    expect(matches(ticketDesc(one(b, 2), ctx), f({ projects: ["acme/widgets"] }), ctx.known)).toBe(false);
  });

  it("holds a project id pick once the repo arrives, and a repo pick for a ticket with the id", () => {
    const known = knownPlaces(boardState({ tree: [ticket(1, { repo: "acme/widgets", project: { id: "p1", title: "Widgets" } })] }));
    expect(placeMatch({ id: "", repo: "acme/widgets", title: "" }, "p1", known)).toBe(true);
    expect(placeMatch({ id: "p1", repo: "", title: "" }, "acme/widgets", known)).toBe(true);
    expect(placeMatch({ id: "p2", repo: "", title: "" }, "acme/widgets", known)).toBe(false);
  });

  it("needs every search word somewhere in the text, PR numbers included", () => {
    const b = board();
    const ctx = filterCtx(b, new Set());
    const hit = (t: Ticket, q: string) => matches(ticketDesc(t, ctx), f({ q }), ctx.known);
    expect(hit(one(b, 1), "gizmo crash")).toBe(true);
    expect(hit(one(b, 1), "crash widgets")).toBe(false);
    expect(hit(one(b), "605")).toBe(true);
    expect(hit(one(b), "#605")).toBe(true);
    expect(hit(one(b), "acme/widgets#12")).toBe(true);
    expect(hit(one(b), "https://github.com/acme/widgets/issues/12")).toBe(true);
    expect(hit(one(b, 2), "LEDGER import")).toBe(true);
    expect(matches(cardDesc(b.cards[0]!, ctx), f({ q: "fail main" }), ctx.known)).toBe(true);
  });

  it("matches a PR row by its worker and its number", () => {
    const b = board();
    const ctx = filterCtx(b, new Set());
    const rows = prRows(tix(b), b.cards);
    const row = rows.find((r) => r.pr?.number === 605)!;
    expect(matches(prDesc(row, ctx), f({ q: "605" }), ctx.known)).toBe(true);
    expect(matches(prDesc(row, ctx), f({ q: "w-12 label" }), ctx.known)).toBe(true);
    expect(matches(prDesc(row, ctx), f({ q: "gizmo" }), ctx.known)).toBe(false);
    expect(matches(prDesc(row, ctx), f({ q: "https://github.com/acme/widgets/pull/605" }), ctx.known)).toBe(true);
    expect(matches(prDesc(row, ctx), f({ q: "https://github.com/acme/gizmo/pull/605" }), ctx.known)).toBe(false);
    expect(matches(prDesc(row, ctx), f({ q: "https://github.com/acme/widgets/pull/60" }), ctx.known)).toBe(false);
    expect(textHit(["see https://github.com/acme/widgets/pull/82 first"], termsOf("https://github.com/acme/widgets/pull/82"))).toBe(true);
    expect(textHit(["see https://github.com/acme/widgets/pull/82 first"], termsOf("https://github.com/acme/widgets/pull/8"))).toBe(false);
    expect(textHit(["see https://github.com/acme/widgets/issues/8#top"], termsOf("https://github.com/acme/widgets/pull/8"))).toBe(true);
    expect(textHit(["see https://github.com/acme/widgets/pull/8abc"], termsOf("https://github.com/acme/widgets/pull/8"))).toBe(false);
    expect(textHit(["see https://github.com/acme/widgets/pull/8%30"], termsOf("https://github.com/acme/widgets/pull/8"))).toBe(false);
  });

  it("matches an initiative by its name or through its tickets", () => {
    const flow = flowWith([rollup("run-a", { name: "Pane port" })], [node(12, "run-a"), node(13, "run-a")]);
    const b = boardState({ flow: true, tree: [ticket(12), ticket(13, { title: "Card styling" }), ticket(50, { repo: "acme/gizmo", issue: "acme/gizmo#50" })] });
    const d = dispatchOf(b.tree, b.cards, new FlowIndex(flow), { stallThresholdMins: 240, now: NOW });
    const ctx = filterCtx(b, extOf(flow));
    const g = d.groups.find((x) => x.id === "run-a")!;
    expect(groupMatches(g, f({ q: "pane port" }), ctx)).toBe(true);
    expect(groupMatches(g, f({ q: "styling" }), ctx)).toBe(true);
    expect(groupMatches(g, f({ q: "zzzqqq" }), ctx)).toBe(false);
    expect(groupMatches(g, f({ q: "pane", projects: ["acme/gizmo"] }), ctx)).toBe(false);
    expect(groupMatches(g, f({ q: "pane", projects: ["acme/widgets"] }), ctx)).toBe(true);
    expect(groupMatches(g, f({ statuses: ["paused"] }), ctx)).toBe(false);
    expect(groupMatches(g, f({ kinds: ["gate"] }), ctx)).toBe(true);
  });

  it("matches an initiative with no ticket by its name or its queued issues, with their flow phase", () => {
    const flow = queuedFlow();
    const b = boardState({ flow: true, tree: [ticket(12)] });
    const d = dispatchOf(b.tree, b.cards, new FlowIndex(flow), { stallThresholdMins: 240, now: NOW });
    const ctx = filterCtx(b, extOf(flow));
    const track = d.ticketless.find((x) => x.id === "track:billing")!;
    const epic = d.ticketless.find((x) => x.id === "epic:acme/widgets#40")!;
    expect(groupMatches(track, f({ q: "billing" }), ctx)).toBe(true);
    expect(groupMatches(track, f({ q: "invoice" }), ctx)).toBe(true);
    expect(groupMatches(track, f({ q: "zzzqqq" }), ctx)).toBe(false);
    expect(groupMatches(track, f({ statuses: ["ready"] }), ctx)).toBe(true);
    expect(groupMatches(track, f({ q: "billing", statuses: ["running"] }), ctx)).toBe(false);
    expect(groupMatches(track, f({ q: "billing", projects: ["acme/widgets"] }), ctx)).toBe(true);
    expect(groupMatches(track, f({ q: "billing", projects: ["acme/gizmo"] }), ctx)).toBe(false);
    expect(groupMatches(epic, f({ statuses: ["blocked"] }), ctx)).toBe(true);
    expect(groupMatches(epic, f({ statuses: ["ready"] }), ctx)).toBe(false);
  });

  it("offers a repository whose only presence is an initiative's queued work as a project", () => {
    const flow = queuedFlow([{ ...billing, progress: { ...billing.progress, graphReady: [...billing.progress.graphReady, "acme/payroll#5"] } }]);
    const b = boardState({ flow: true, tree: [ticket(12)] });
    const d = dispatchOf(b.tree, b.cards, new FlowIndex(flow), { stallThresholdMins: 240, now: NOW });
    const labels = (known: ReturnType<typeof knownPlaces>) => projectValues(known, new Set()).map((v) => v.label);
    expect(labels(knownPlaces(b))).toEqual(["acme/widgets"]);
    expect(labels(withQueuedRepos(knownPlaces(b), d.ticketless))).toEqual(["acme/payroll", "acme/widgets"]);
    expect(groupMatches(d.ticketless[0]!, f({ projects: ["acme/payroll"] }), filterCtx(b, extOf(flow)))).toBe(true);
  });

  it("finds the externally blocked threads in the flow graph", () => {
    const flow = flowWith([], [node(12, null, { external: true }), node(13, null)]);
    expect([...extOf(flow)]).toEqual(["th-12"]);
    expect(extOf(null).size).toBe(0);
  });

  it("lists projects by repo, folding a repo into its T3 project, and keeps a stale pick", () => {
    const b = boardState({
      tree: [ticket(1, { project: { id: "p1", title: "Widgets app" } }), ticket(2, { project: null }), ticket(3, { repo: "acme/gizmo" })],
      cards: [card({ repo: null, project: { id: "p9", title: "Loose" } as never })],
    });
    const vals = projectValues(knownPlaces(b), new Set(["gone/repo"]));
    expect(vals.map((v) => [v.value, v.label, v.title])).toEqual([
      ["acme/gizmo", "acme/gizmo", null],
      ["p1", "acme/widgets", "T3 project Widgets app"],
      ["gone/repo", "gone/repo", null],
      ["p9", "Loose", null],
    ]);
  });

  it("reads counts as visible/total only while a filter is on", () => {
    expect(shownCount(2, 5, true)).toBe("2/5");
    expect(shownCount(2, 5, false)).toBe(5);
  });
});

describe("context specs", () => {
  it("normalises, keys and describes a spec", () => {
    expect(normSpec({ projects: ["b", "a", "a"], q: "  x " })).toEqual({ projects: ["a", "b"], statuses: [], kinds: [], q: "x" });
    expect(specKey({ statuses: ["waiting", "blocked"] })).toBe(specKey({ statuses: ["blocked", "waiting"], q: null }));
    const known = knownPlaces(boardState({ tree: [ticket(1, { project: { id: "p1", title: "Widgets" } })] }));
    expect(describeSpec({ projects: ["p1"], statuses: ["pr-green"], kinds: ["gate"], q: "pane" }, known)).toBe(
      "Project: acme/widgets; Status: ready to merge; Card kind: gate; Search: pane",
    );
    expect(describeSpec({}, known)).toBe("No filter");
  });
});

describe("GitHub lookups", () => {
  it("resolves a URL, an owner/repo reference or a number against the one known repo", () => {
    expect(lookupOf("https://github.com/acme/widgets/pull/605", [])).toEqual({ label: "acme/widgets#605", url: "https://github.com/acme/widgets/pull/605" });
    expect(lookupOf("https://github.com/acme/widgets/issues/7#issuecomment-1", [])).toEqual({ label: "acme/widgets#7", url: "https://github.com/acme/widgets/issues/7" });
    expect(lookupOf("acme/widgets#605", [])).toEqual({ label: "acme/widgets#605", url: "https://github.com/acme/widgets/issues/605" });
    expect(lookupOf("#605", ["acme/widgets"])).toEqual({ label: "acme/widgets#605", url: "https://github.com/acme/widgets/issues/605" });
    expect(lookupOf("605", ["acme/widgets", "acme/gizmo"])).toEqual({
      label: "#605",
      url: null,
      choices: [
        { label: "acme/widgets#605", url: "https://github.com/acme/widgets/issues/605" },
        { label: "acme/gizmo#605", url: "https://github.com/acme/gizmo/issues/605" },
      ],
    });
    expect(lookupOf("605", [])).toEqual({ label: "#605", url: null });
    expect(lookupOf("zzzqqq", ["acme/widgets"])).toBeNull();
    expect(reposOf(knownPlaces(board()))).toEqual(["acme/widgets", "acme/gizmo"]);
  });

  it("offers no GitHub lookup for a GitLab project's repository path", () => {
    const tree = [ticket(1, { repo: "acme/widgets" }), ticket(7, { tracker: "gitlab", repo: "group/gizmo", issue: "gitlab.acme.example/group/gizmo#7", label: "gizmo#7" })];
    const b = boardState({ tree });
    const repos = reposOf(knownPlaces(b), gitlabRepos(b.tree));
    expect(repos).toEqual(["acme/widgets"]);
    expect(lookupOf("#48", reposOf(knownPlaces(boardState({ tree: [tree[1]!] })), gitlabRepos([tree[1]!])))).toEqual({ label: "#48", url: null });
    const pending = ticket(8, { tracker: null, repo: "group/gizmo", issue: "gitlab.acme.example/group/gizmo#8", label: "gizmo#8" });
    expect(gitlabRepos([pending])).toEqual(new Set(["group/gizmo"]));
  });

  it("knows the repository of a standalone pull request from a thread inspan did not launch", () => {
    const loose = (n: number, repo: string) => ({ ...pr(n, { url: `https://github.com/${repo}/pull/${n}` }), thread: "solo", issueRef: `${repo}#4` });
    const b = boardState({ tree: [ticket(1, { repo: "acme/widgets" })], loosePrs: [loose(7, "acme/plugin"), loose(8, "acme/widgets")] as never });
    expect(reposOf(knownPlaces(b))).toEqual(["acme/widgets", "acme/plugin"]);
  });

  it("offers a repository seen only in New issues, open or dismissed, in the Project picker", () => {
    const b = boardState({
      tree: [ticket(1, { repo: "acme/widgets" })],
      newIssues: [newIssue("n1", "acme/tools", 3)],
      dismissedIssues: [newIssue("n2", "acme/docs", 4, { dismissed: true, dismissedAt: "2026-12-01T11:00:00Z" })],
    });
    expect(reposOf(knownPlaces(b))).toEqual(["acme/widgets", "acme/tools", "acme/docs"]);
    expect(projectValues(knownPlaces(b), new Set()).map((v) => v.label)).toEqual(["acme/docs", "acme/tools", "acme/widgets"]);
  });
});

describe("settledDesc", () => {
  it("finds a settled ticket by its issue title and number", () => {
    const t = ticketsOf([ticket(5, { title: "", humanTitle: "Ledger export", issueTitle: "Export the ledger" } as never)])[0]!;
    const d = settledDesc({ kind: "t", key: "t:th-5", t } as never);
    expect(textHit(d.text, termsOf("ledger export"))).toBe(true);
    expect(textHit(d.text, termsOf("export the ledger"))).toBe(true);
  });
});
