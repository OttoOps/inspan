import { expect, test, type Page } from "@playwright/test";
import type { GraphEdge } from "../src/api/generated/GraphEdge";
import type { GraphNode } from "../src/api/generated/GraphNode";
import { FakeLayouts, gateCards, liveStream, serveBoard } from "./board";
import { loadBoard, loadFlow, loadHistory, loadTree } from "./load";

const storage = "inspan.glance.visit.v1";
const epoch = Date.parse(loadHistory().asOf);
const ago = (minutes: number) => new Date(epoch - minutes * 60_000).toISOString();
const subject = { id: "run-graph", kind: "epic_run" as const, name: "Diagram editor", repo: "acme/atlas", done: 1, total: 3, ready: 0, threads: ["th-atlas-602"] };

function issue(repo: string, number: number, title: string, fields: Partial<GraphNode>): GraphNode {
  return {
    repo, number, title, id: `${repo}#${number}`, label: `${repo}#${number}`, url: `https://github.com/${repo}/issues/${number}`,
    state: "open", tracked: true, labels: [], priority: null, milestone: null, track: "", trackBy: "", parent: null,
    subIssues: [], moreSubIssues: false, blockedBy: [], moreBlockers: false, unlocks: [], flowList: null,
    ready: false, external: false, ticket: null, warnings: [], ...fields,
  };
}

function scene({ running = false, blocked = true, returned = false, stale = false, session = "service-example" } = {}) {
  const ticket = { ...loadTree().find(t => t.thread === subject.threads[0])!, status: running ? "running" : "idle", title: "feat: trace critical paths" };
  const flow = loadFlow([subject]);
  const rollup = flow.initiatives[0]!;
  const dep = issue("acme/tools", 79, "fix: restore image uploads", { state: blocked ? "open" : "closed" });
  const work = issue(subject.repo, 604, "Enable new diagrams", { blockedBy: [dep.id], initiativeId: subject.id });
  const graph = {
    ...flow, stale, running: [], queue: [], graph: { ...flow.graph, nodes: [work, dep], edges: [] as GraphEdge[] },
    initiatives: [{ ...rollup, progress: { ...rollup.progress, graphWaiting: blocked ? [work.id] : [], waiting: Number(blocked), running: Number(running) } }],
  };
  const event = {
    kind: "merge" as const, id: "merge:github:acme/tools#84", repo: dep.repo, project: null, observedAt: ago(2), mergedAt: ago(3),
    pr: { forge: "github", repo: dep.repo, number: 84, reference: "acme/tools#84", url: "https://github.com/acme/tools/pull/84", title: "fix: restore uploads for diagrams" },
    tickets: [{ thread: "tools-79", missing: false, label: dep.label, issue: dep.id, part: null, initiative: null, done: true }],
  };
  const history = loadHistory(returned ? [event] : [], { asOf: returned ? ago(0) : ago(4) });
  const cards = gateCards(returned ? 4 : 3).map((card, i) => ({ ...card, at: ago(i === 3 ? 1 : 20 - i) }));
  const board = loadBoard(cards, [ticket], history);
  return { state: { ...board, history, service: { ...board.service, modelsSession: session } }, graph };
}

async function showGlance(page: Page) {
  const sheet = page.getByRole("dialog", { name: "Dispatch", exact: true });
  await page.locator("#vtab-dispatch").tap();
  await sheet.getByRole("tab", { name: "Glance", exact: true }).tap();
  await expect(sheet).toBeHidden();
}

async function open(page: Page, { state, graph }: ReturnType<typeof scene>) {
  await page.clock.setFixedTime(new Date(state.history.asOf));
  await serveBoard(page, state, new FakeLayouts("glance"));
  const emit = await liveStream(page, state);
  await page.route(/\/api\/flow$/, r => r.fulfill({ json: graph }));
  await page.goto("./");
  if (page.viewportSize()!.width <= 720) await showGlance(page);
  await expect(page.locator(".pg-hero .pg-summary")).toBeVisible();
  return emit;
}

const observation = (page: Page) => page.evaluate(key => localStorage.getItem(key), storage);

test("the focused comparison survives a live update until the operator refreshes", async ({ page, context }) => {
  await open(page, scene());
  await expect.poll(() => observation(page)).not.toBeNull();
  await page.close();
  const next = await context.newPage();
  const emit = await open(next, scene({ returned: true, blocked: false }));
  const summary = next.locator(".pg-changes summary");
  await expect(summary).toContainText("unblocked, still waiting");
  await summary.focus();
  await emit(scene({ returned: true, blocked: false, running: true }).state);
  const refresh = next.getByRole("button", { name: "Show updates", exact: true }).first();
  await expect(refresh).toBeVisible();
  await expect(summary).toBeFocused();
  await expect(summary).toContainText("unblocked, still waiting");
  await summary.press("Enter");
  await expect(next.locator(".pg-then").getByRole("button", { name: /Diagram editor/ })).toBeDisabled();
  await refresh.click();
  await expect(summary).toContainText("unblocked, ticket active");
  await expect(next.locator(".pg-then").getByRole("button", { name: /Diagram editor/ })).toBeEnabled();
  await next.close();
});

function working(returned: boolean) {
  const board = scene({ returned });
  const worker = { thread: "diagram-current", status: "running", done: false, label: "Diagram tests", upAt: ago(10) };
  board.state.tree = board.state.tree.map(t => ({ ...t, workers: [worker] }));
  board.state.capacity.activeRunningWorkers = 1;
  return board;
}

for (const returned of [false, true]) {
  test(`disconnect preserves focus on running work on a ${returned ? "return" : "first"} visit`, async ({ page, context }) => {
    if (returned) {
      const first = await context.newPage();
      await open(first, working(false));
      await expect.poll(() => observation(first)).not.toBeNull();
      await first.close();
    }
    const board = working(returned);
    const { state } = board;
    const emit = await open(page, board);
    if (returned) await expect(page.locator(".pg-changes summary")).toBeVisible();
    const running = page.locator(".pg-running-work");
    await running.focus();
    await emit({ ...state, rev: state.rev + 1, service: { ...state.service, t3: { connected: false } } });
    await expect(page.locator(".pg-hero")).toHaveAttribute("data-uncertain", "");
    await expect(running).toBeFocused();
    await expect(running).toBeDisabled();
    await expect(running).toContainText("Workers unconfirmed");
    await expect(page.locator(".pg-hero .pg-update")).toBeVisible();
    await emit({ ...state, rev: state.rev + 2 });
    await expect(running).toBeEnabled();
    await expect(running).toBeFocused();
    await expect(running).toContainText("Diagram editor");
    await expect(page.locator(".pg-hero .pg-update")).toHaveCount(0);
  });
}

test("a stale project list keeps the live worker count separate", async ({ page }) => {
  const board = working(false);
  const emit = await open(page, board);
  const running = page.locator(".pg-running-work");
  await running.focus();
  board.graph.stale = true;
  await emit({ ...board.state, rev: board.state.rev + 1 });
  await expect(page.locator(".pg-note")).toContainText("Board stale");
  await expect(page.locator(".pg-workers h2")).toHaveText("1 worker running");
  await expect(running).toBeFocused();
  await expect(running).toBeDisabled();
  await expect(running).toContainText("Projects unconfirmed");
});

test("resolving the last snooze keeps the focused running project", async ({ page }) => {
  const { state, graph } = scene({ blocked: false });
  const tree = loadTree().slice(0, 4).map((t, i) => ({ ...t, status: "running", workers: i ? [] : t.workers }));
  const projects = tree.map((t, i) => ({ ...subject, id: `run-${i}`, name: `Project ${i}`, repo: t.repo, threads: [t.thread] }));
  const card = { ...gateCards(1)[0]!, snoozedUntil: ago(-45) };
  const board = { ...loadBoard([card], tree, state.history), service: state.service, history: state.history };
  const { initiatives, graph: empty } = loadFlow(projects);
  const emit = await open(page, { state: board, graph: { ...graph, initiatives, graph: empty } });
  const running = page.locator(".pg-running-work");
  await expect(running).toContainText("Project 0");
  await running.focus();
  await emit({ ...board, rev: board.rev + 1, cards: [] });
  await expect(page.locator(".pg-hero")).toHaveAttribute("data-calm", "");
  await expect(running).toBeFocused();
  await expect(running).toBeEnabled();
  await expect(running).toContainText("Project 0");
});

test("a history gap keeps the focused comparison button and the running project until refresh", async ({ page, context }) => {
  const before = working(false);
  await open(page, before);
  await expect.poll(() => observation(page)).not.toBeNull();
  await page.close();
  const next = await context.newPage();
  const after = working(true);
  after.state.cards = before.state.cards;
  const emit = await open(next, after);
  const running = next.locator(".pg-running-work");
  await expect(running).toContainText("Diagram editor");
  await next.locator(".pg-changes summary").click();
  const recorded = next.locator(".pg-then button");
  await expect(recorded).toHaveText(/Recorded since then.*1 merge/);
  await recorded.focus();
  await emit({ ...after.state, rev: after.state.rev + 1, history: { ...after.state.history, staleAfter: ago(10) } });
  await expect(recorded).toHaveText(/History unavailable/);
  await expect(recorded).toBeFocused();
  await expect(recorded).toBeDisabled();
  await expect(running).toBeEnabled();
  await expect(running).toContainText("Diagram editor");
  await next.getByRole("button", { name: "Show updates", exact: true }).first().click();
  await expect(next.locator(".pg-changes")).toHaveCount(0);
  await expect(next.locator(".pg-hero")).toBeFocused();
  await next.close();
});

test("a new decision can reuse a slot or precede the later history read", async ({ page, context }) => {
  function sample(returned: boolean) {
    const board = scene({ returned });
    board.state.cards = gateCards(returned ? 4 : 3).map((card, i) => ({
      ...card,
      token: i === 2 && returned ? "replacement" : i === 1 && returned ? "tok-1.1" : card.token,
      at: i === 3 ? new Date(Date.parse(ago(4)) - 1000).toISOString() : ago(4),
    }));
    return board;
  }
  await open(page, sample(false));
  await expect.poll(() => observation(page)).not.toBeNull();
  expect(await observation(page)).not.toMatch(/tok-|"c2"/);
  await page.close();
  const next = await context.newPage();
  await open(next, sample(true));
  const summary = next.locator(".pg-changes summary");
  await expect(summary).toContainText("2 new requests");
  await summary.click();
  await next.getByRole("button", { name: "Review 2 new requests" }).click();
  await expect(next.locator('.pg-question[data-ask="c1"]')).not.toHaveAttribute("data-new");
  for (const id of ["c2", "c3"]) await expect(next.locator(`.pg-question[data-ask="${id}"]`)).toHaveAttribute("data-new", "");
  await next.close();
});

for (const [reason, symbolic] of [["unknown dependency status", false], ["a previously unresolved reference", true]] as const) {
  test(`${reason} does not imply a new prerequisite`, async ({ page, context }) => {
    function sample(returned: boolean) {
      const { state, graph } = scene();
      const [work, first] = graph.graph.nodes;
      const second = issue("acme/tools", 80, "Export formats", { state: symbolic ? "open" : returned ? null : "closed" });
      const pending = symbolic && !returned;
      const warnings = pending ? [{ kind: "unresolved", role: "blocker", raw: "Phase 1", message: "Ambiguous blocker reference" }] : [];
      const blockedBy = pending ? [first!.id] : [first!.id, second.id];
      const nodes = [{ ...work!, blockedBy, warnings }, first!, second];
      return { state, graph: { ...graph, graph: { ...graph.graph, nodes } } };
    }
    await open(page, sample(false));
    await expect.poll(() => observation(page)).not.toBeNull();
    await page.close();
    const next = await context.newPage();
    const later = sample(true);
    later.state.history.asOf = ago(0);
    later.state.cards = scene({ returned: true }).state.cards;
    await open(next, later);
    await expect(next.locator(".pg-changes summary")).toContainText("1 new request");
    await expect(next.locator(".pg-changes")).not.toContainText("more prerequisite");
    await next.close();
  });
}

test("a stacked PR replacing an issue keeps the prerequisite count steady", async ({ page, context, isMobile }) => {
  function sample(returned: boolean) {
    const board = scene({ returned });
    const graph = board.graph.graph;
    const work = graph.nodes[0]!;
    const old = issue("acme/tools", 80, "Cache support", { state: returned ? "closed" : "open" });
    const base = issue("acme/tools", 81, "Export support", {});
    graph.nodes.push(old, base);
    work.blockedBy.push(old.id);
    if (returned) graph.edges.push({ from: work.id, to: base.id, kind: "prStack", source: "git", basePr: 90 });
    return board;
  }
  await open(page, sample(false));
  await expect.poll(() => observation(page)).not.toBeNull();
  await page.close();
  const next = await context.newPage();
  await open(next, sample(true));
  await expect(next.locator(".pg-changes summary")).toContainText("1 new request");
  await expect(next.locator(".pg-changes")).not.toContainText("fewer prerequisite");
  const row = next.locator('.pg-work[data-work="run-graph"]');
  await expect(row).toContainText("Export support");
  await row.click();
  if (!isMobile) await next.getByRole("button", { name: "Open full inspector" }).click();
  const dialog = next.getByRole("dialog");
  await expect(dialog).toContainText("PR #90");
  await dialog.getByRole("button", { name: /Inspect dependency acme\/tools#81/ }).click();
  await expect(dialog.getByRole("link", { name: "Open issue acme/tools#81 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/tools/issues/81");
  await next.close();
});

test("partial merge history still marks arrivals without recounting the same second", async ({ page, context }) => {
  function partial(returned: boolean) {
    const board = scene({ returned });
    board.state.history.staleAfter = ago(10);
    board.state.cards = gateCards(returned ? 4 : 3).map((card, index) => ({ ...card, at: ago(index >= 2 ? 4 : 20) }));
    return board;
  }
  await open(page, partial(false));
  await expect.poll(() => observation(page)).not.toBeNull();
  await page.close();
  const next = await context.newPage();
  await open(next, partial(true));
  const comparison = next.locator(".pg-changes");
  await expect(comparison.locator("summary")).toContainText("1 new request");
  await comparison.locator("summary").click();
  await expect(comparison).not.toContainText("1 merge");
  await comparison.getByRole("button", { name: "Review 1 new request" }).click();
  await expect(next.locator('.pg-question[data-ask="c3"]')).toBeFocused();
  await expect(next.locator('.pg-question[data-ask="c2"]')).not.toHaveAttribute("data-new");
  await next.close();
});

test("two visits distinguish merges at the previous timestamp", async ({ page, context }) => {
  const earlier = scene({ returned: true });
  earlier.state.cards = scene().state.cards;
  const first = { ...earlier.state.history.events[0]!, observedAt: ago(4), mergedAt: ago(4) };
  earlier.state.history = loadHistory([first], { asOf: ago(4) });
  await open(page, earlier);
  await expect.poll(() => observation(page)).not.toBeNull();
  await page.close();
  const next = await context.newPage();
  const later = scene({ returned: true });
  later.state.cards = earlier.state.cards;
  const pr = { ...first.pr!, number: 85, url: "https://github.com/acme/tools/pull/85", reference: "acme/tools#85" };
  later.state.history = loadHistory([first, { ...first, id: "merge:github:acme/tools#85", pr }], { asOf: ago(0) });
  await open(next, later);
  await expect(next.locator(".pg-changes summary")).toContainText("1 merge");
  await next.close();
});

test("a project can lose a prerequisite and gain a worker while still blocked", async ({ page, context }) => {
  function change(returned: boolean) {
    const { state, graph } = scene({ returned });
    const workers = Array.from({ length: returned ? 2 : 1 }, (_, i) => ({
      thread: `diagram-worker-${i}`, status: "running", done: false, label: "Trace critical paths", upAt: ago(8),
    }));
    const [work, first] = graph.graph.nodes;
    const second = issue("acme/tools", 80, "Prepare export formats", { state: returned ? "closed" : "open" });
    const nodes = [{ ...work!, blockedBy: [first!.id, second.id] }, first!, second];
    const live = { ...state, tree: state.tree.map(t => ({ ...t, workers })), capacity: { ...state.capacity, activeRunningWorkers: workers.length } };
    return { state: live, graph: { ...graph, graph: { ...graph.graph, nodes } } };
  }
  await open(page, change(false));
  await expect.poll(() => observation(page)).not.toBeNull();
  expect(await observation(page)).not.toMatch(/diagram-worker|run-graph|acme|uploads|export/);
  await page.close();
  const next = await context.newPage();
  await open(next, change(true));
  const summary = next.locator(".pg-changes summary");
  await expect(summary).toContainText("1 fewer prerequisite");
  await expect(summary).toContainText("2 workers");
  await expect(summary).not.toContainText("unblocked");
  await summary.click();
  await expect(next.locator(".pg-then")).toContainText("1 worker → 2 workers");
  await expect(next.locator(".pg-then")).toContainText("2 prerequisites → 1 prerequisite");
  await next.close();
});

test("a return distinguishes a newly arrived request and a stopped task from a continuing block", async ({ page, context }) => {
  await open(page, scene({ running: true }));
  const current = page.locator('.pg-work[data-work="run-graph"]');
  await expect(current).toContainText("Ticket active · trace critical paths");
  await expect(page.locator(".pg-workers h2")).toHaveText("No workers running");
  await expect(current).toContainText("Waiting on image uploads");
  await expect.poll(() => observation(page)).not.toBeNull();
  expect(await observation(page)).not.toMatch(/service-example|run-graph|acme|Diagram editor|uploads|paths|tok-/);
  await page.goto("about:blank");

  const next = await context.newPage();
  await open(next, scene({ returned: true }));
  const changes = next.locator(".pg-changes");
  await expect(changes.locator("summary")).toContainText("Diagram editor · ticket no longer active");
  await expect(changes.locator("summary")).toContainText("1 new request");
  await expect(next.locator(".pg-event")).toContainText("Merged · restore uploads for diagrams");
  await changes.locator("summary").click();
  await expect(changes).toContainText("blocked, ticket active → blocked");
  await expect(changes).toContainText("1 merge");
  await changes.getByRole("button", { name: "Review 1 new request" }).click();
  const arrival = next.locator('.pg-question[data-ask="c3"]');
  await expect(arrival).toBeFocused();
  await expect(arrival.locator(".pg-new")).toHaveText("New");
  await expect(next.locator('.pg-question[data-ask="c0"]')).not.toHaveAttribute("data-new");
  await next.close();
});

test("a recorded merge cannot move a blocked route, and the reason opens its exact source", async ({ page, isMobile }) => {
  const fixture = scene({ returned: true });
  await open(page, fixture);
  const row = page.locator('.pg-work[data-work="run-graph"]');
  await expect(row).toHaveAttribute("data-state", "blocked");
  await expect(row).not.toContainText("Running");
  await expect(page.locator(".pg-event")).toContainText("restore uploads for diagrams");
  await row.click();
  if (!isMobile) await page.getByRole("button", { name: "Open full inspector" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("acme/atlas#604");
  await expect(dialog).toContainText("acme/tools#79 · fix: restore image uploads");
  await dialog.getByRole("button", { name: "Inspect dependency acme/tools#79 · fix: restore image uploads" }).click();
  await expect(dialog).toContainText("restore image uploads");
  await expect(dialog.getByRole("link", { name: "Open issue acme/tools#79 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/tools/issues/79");
});

test("clearing a recorded dependency and running downstream work are separate transitions", async ({ page, context }) => {
  await open(page, scene());
  await expect.poll(() => observation(page)).not.toBeNull();
  await page.goto("about:blank");

  const next = await context.newPage();
  const emit = await open(next, scene({ returned: true, blocked: false }));
  const summary = next.locator(".pg-changes summary");
  await expect(summary).toContainText("Diagram editor · unblocked, still waiting");
  await expect(next.locator(".pg-flow .pg-pulse")).toHaveCount(0);
  await emit(scene({ returned: true, blocked: false, running: true }).state);
  await expect(summary).toContainText("Diagram editor · unblocked, ticket active");
  const { state } = scene({ returned: true, blocked: false, running: true });
  const worker = { thread: "diagram-worker", status: "running", done: false, label: "Trace critical paths" };
  await emit({ ...state, rev: 3, tree: state.tree.map(t => ({ ...t, workers: [worker] })), capacity: { ...state.capacity, activeRunningWorkers: 1 } });
  await expect(summary).toContainText("Diagram editor · unblocked and running");
  const pulse = next.locator('.pg-flow [data-state="moving"] .pg-pulse');
  await expect(pulse).toHaveCSS("animation-name", "pg-travel");
  await next.emulateMedia({ reducedMotion: "reduce" });
  await expect(pulse).toBeHidden();
  await expect(next.locator('.pg-work[data-work="run-graph"]')).toHaveAttribute("data-state", "moving");
  await next.close();
});

test("a stale view never becomes a visit and a new service starts fresh", async ({ page, context }) => {
  await open(page, scene({ stale: true }));
  await expect(page.locator(".pg-hero")).toHaveAttribute("data-uncertain", "");
  await page.waitForTimeout(1700);
  expect(await observation(page)).toBeNull();
  await page.goto("about:blank");
  const first = await context.newPage();
  await open(first, scene());
  await expect.poll(() => observation(first)).not.toBeNull();
  await first.close();
  const other = await context.newPage();
  await open(other, scene({ session: "other-board", returned: true, running: true }));
  await expect.poll(() => observation(other)).toContain(String(epoch));
  await expect(other.locator(".pg-changes")).toHaveCount(0);
  await other.close();
});

test("a snooze leaves nothing due while work outside the current projects stays visible", async ({ page, isMobile }) => {
  const { state, graph } = scene({ blocked: false });
  const ticket = state.tree[0]!;
  const standalone = { ...loadTree().find(t => t.thread === "th-ledger-102")!, repo: "", issue: "", pr: null };
  const snoozed = {
    ...gateCards(1)[0]!, ticket: ticket.thread, label: ticket.label,
    snoozedUntil: ago(-45), readyWhen: "Review after lunch",
  };
  const board = loadBoard([snoozed], [ticket, standalone], state.history);
  await open(page, { graph, state: { ...board, service: state.service, history: state.history } });
  const overview = page.locator(".pg-hero");
  await expect(overview.locator(".pg-clear")).toContainText("Nothing due · 1 snoozed");
  await expect(overview.locator(".pg-work")).toContainText(/Review after lunch · Wakes/);
  await expect(overview.locator(".pg-question")).toHaveCount(0);
  const outside = overview.getByRole("button", { name: /Standalone · Running · Batch conflict resolution/ });
  await expect(outside).toBeInViewport({ ratio: 1 });
  await outside.click();
  if (!isMobile) await page.getByRole("button", { name: "Open full inspector" }).click();
  await expect(page.getByRole("dialog")).toContainText("ledger#102");
});

test("the request count expands to the remaining decisions without losing focus", async ({ page }) => {
  await open(page, scene({ returned: true }));
  const requests = page.locator(".pg-hero");
  const more = requests.getByRole("button", { name: "See all 4 requests" });
  await expect(requests.locator(".pg-request")).toHaveCount(3);
  await expect(requests.locator(".pg-front .pg-request")).toHaveCount(1);
  await expect(requests.locator(".pg-follow .pg-request")).toHaveCount(2);
  await more.focus();
  await page.keyboard.press("Enter");
  const less = requests.getByRole("button", { name: "Show fewer requests" });
  await expect(less).toBeFocused();
  await expect(requests.locator(".pg-request")).toHaveCount(4);
  await page.keyboard.press("Enter");
  await expect(more).toBeFocused();
  await expect(requests.locator(".pg-request")).toHaveCount(3);
});

test("the cause stands apart from the projects running workers and both lead to evidence", async ({ page, isMobile }) => {
  const { state, graph } = scene({ running: true });
  const [work, first] = graph.graph.nodes;
  const second = issue("acme/tools", 80, "Add export support", {});
  const signer = { thread: "diagram-signer", label: "Check diagram signatures", status: "running", done: false, upAt: ago(1) };
  const ledger = loadTree().find(t => t.thread === "th-ledger-102")!;
  const extra = { ...subject, id: "run-ledger", repo: ledger.repo, name: "Ledger", threads: [ledger.thread] };
  const flow = loadFlow([subject, extra]);
  const tree = [{ ...state.tree[0]!, workers: [signer] }, ledger];
  const board = loadBoard(gateCards(3), tree, state.history);
  const live = { ...board, service: state.service, history: state.history };
  const updated = {
    ...graph, initiatives: [...graph.initiatives, flow.initiatives[1]!],
    graph: { ...graph.graph, nodes: [{ ...work!, blockedBy: [first!.id, second.id] }, first!, second] },
  };
  await open(page, { state: live, graph: updated });
  const front = page.locator(".pg-front");
  const project = front.getByRole("button", { name: /Diagram editor.*is blocked by image uploads and export support/ });
  await expect(project.locator("strong")).toHaveText(["image uploads", "export support"]);
  const activity = front.getByRole("button", { name: /^Running.*2 workers/ });
  await expect(activity).toContainText("Diagram editor");
  await expect(activity).toContainText("Ledger");
  await expect(project).not.toContainText("Ledger");
  await expect(activity).toBeInViewport({ ratio: 1 });
  await project.click();
  if (!isMobile) await page.getByRole("button", { name: "Open full inspector" }).click();
  const details = page.getByRole("dialog");
  await expect(details).toContainText(first!.id);
  await expect(details).toContainText(second.id);
  if (isMobile) await page.goBack();
  else await page.keyboard.press("Escape");
  if (!isMobile) await page.keyboard.press("Escape");
  await expect(project).toBeFocused();
  await activity.click();
  const list = page.getByRole("list", { name: "Running workers" });
  await expect(list.getByRole("button")).toHaveCount(2);
  await expect(list).toContainText(signer.label);
  await expect(list).toContainText(ledger.label);
});

test("a bend in the chart opens the status of the line it belongs to", async ({ page, isMobile }) => {
  const { state, graph } = scene();
  const extra = loadTree().find(t => t.thread === "th-ledger-102")!;
  const board = loadBoard([], [...state.tree, extra], state.history);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await open(page, { graph, state: { ...board, service: state.service, history: state.history } });
  const chart = page.locator(".pg-summary");
  await expect(chart.getByRole("button", { name: "1 moving" })).toBeVisible();
  const path = chart.locator('g[data-state="moving"] .pg-route');
  const point = await path.evaluate((line: SVGPathElement) => {
    const p = line.getPointAtLength(line.getTotalLength() * .16).matrixTransform(line.getScreenCTM()!);
    return { x: p.x, y: p.y };
  });
  if (isMobile) await page.touchscreen.tap(point.x, point.y);
  else await page.mouse.click(point.x, point.y);
  await expect(chart.getByRole("button", { name: "1 moving" })).toHaveAttribute("aria-pressed", "true");
  await expect(chart.getByRole("button", { name: "1 blocked" })).toHaveAttribute("aria-pressed", "false");
});

test("a silent stall and the active worker stay in view among multiple blockers", async ({ page, isMobile }) => {
  if (!isMobile) await page.setViewportSize({ width: 1024, height: 768 });
  const { state, graph } = scene();
  const labels = ["Diagram editor", "Mobile clients", "Search index", "Document sharing", "Accessibility review for offline mode"];
  const groups = labels.map((name, i) => ({ ...subject, id: "run-" + i, threads: ["project-" + i], name }));
  const tree = groups.map((g, i) => ({
    ...state.tree[0]!, thread: g.threads[0]!, issue: "acme/atlas#" + (600 + i), label: "atlas#" + (600 + i),
    status: i === 0 ? "running" : "idle", title: g.name, lastProgressAt: ago(i === 4 ? 36 * 60 : 12),
    workers: i === 0 ? [{ thread: "diagram-worker", status: "running", label: "Check images", done: false, upAt: ago(5) }] : [],
  }));
  const nodes = groups.slice(0, 4).flatMap((g, i) => {
    const dep = issue("acme/tools", 80 + i, "Restore export support for large documents", {});
    return [issue(subject.repo, 700 + i, "Check exports", { blockedBy: [dep.id], initiativeId: g.id }), dep];
  });
  const initiatives = loadFlow(groups).initiatives.map((g, i) => ({
    ...g, progress: { ...g.progress, running: Number(!i), waiting: Number(i < 4), graphWaiting: i < 4 ? [nodes[2 * i]!.id] : [] },
  }));
  const cards = gateCards(3);
  cards[0]!.text = "Paste the current submission status and the store link";
  await open(page, {
    state: { ...loadBoard(cards, tree, state.history), service: state.service, history: state.history },
    graph: { ...graph, initiatives, graph: { ...graph.graph, nodes } },
  });
  const front = page.locator(".pg-front");
  const stall = front.locator('.pg-work[data-state="stalled"]');
  await expect(stall).toContainText("Accessibility review");
  await expect(stall).toContainText("Cause unknown");
  await expect(stall).toBeInViewport({ ratio: 1 });
  await expect(front.getByRole("button", { name: /Running.*Diagram editor/ })).toBeInViewport({ ratio: 1 });
  await expect(front.locator(".pg-question")).toContainText(cards[0]!.text);
  await expect(front.locator(".pg-question")).toBeInViewport({ ratio: 1 });
  if (isMobile) {
    await page.setViewportSize({ width: 320, height: 640 });
    await page.evaluate(() => document.documentElement.style.setProperty("--sans", 'Verdana, "DejaVu Sans", sans-serif'));
    const readings = page.getByRole("group", { name: "Whole board" });
    await expect(readings).toHaveText(/3 due.*4 blocked.*1 stalled.*1 worker running/);
    expect(await readings.evaluate((el) => new Set([...el.children].map((c) => c.getBoundingClientRect().top)).size)).toBe(1);
    await expect(front.locator(".pg-question")).toBeInViewport({ ratio: 1 });
  }
  await front.getByRole("button", { name: "See all 5", exact: true }).click();
  await expect(front.locator('.pg-work[data-state="blocked"]')).toHaveCount(4);
});
