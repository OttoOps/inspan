import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { expect, test, type Page } from "@playwright/test";
import type { GraphNode } from "../src/api/generated/GraphNode";
import { boardState, FakeLayouts, fromMenu, gateCards, liveStream, pinFonts, searchBox, serveBoard, visibleWords, watchCsp } from "./board";
import { asksFor, loadBoard, loadFlow, loadHistory, mixedGlance, pilotDecision } from "./load";
import { setPrefs } from "./parity";

interface Scene {
  name: string;
  projects: { name: string; done: number; total: number; running: number; work: string; blocked?: string }[];
  asks: { project: number; age: number; text: string; action: string }[];
  events: [number, "start" | "merge", number, string][] | null;
}

const json = readFileSync(new URL("./glance-boards.json", import.meta.url), "utf8");
const scenes: Scene[] = JSON.parse(json);
const reviewTime = Date.parse("2026-12-15T17:00:00Z");
const phoneSizes = [[320, 568], [390, 844], [430, 932]] as const;
const desktopSizes = [[1024, 768], [1280, 800]] as const;
const running = (s: Scene) => s.projects.reduce((n, p) => n + p.running, 0);

function issueNode(number: number, title: string, initiativeId: string, fields: Partial<GraphNode>): GraphNode {
  return {
    id: "acme/widgets#" + number, repo: "acme/widgets", label: "widgets#" + number, number, title, initiativeId,
    url: "https://github.com/acme/widgets/issues/" + number, state: "open", tracked: true, ticket: null,
    labels: [], priority: null, milestone: null, track: "", trackBy: "", parent: null, flowList: null,
    external: false, ready: false, blockedBy: [], moreBlockers: false, subIssues: [], moreSubIssues: false, unlocks: [], warnings: [],
    ...fields,
  };
}

function snapshot(s: Scene, incomplete = false, now = Date.now()) {
  const ago = (mins: number) => new Date(now - mins * 60000).toISOString();
  const thread = (i: number) => "th-" + (10 + i);
  const cards = gateCards(s.asks.length).map((c, i) => {
    const q = s.asks[i]!;
    const cause = s.projects[q.project]!.blocked;
    return {
      ...c, ...(cause ? { kind: "blocker", cause, ask: q.text } : {}),
      ticket: thread(q.project), label: "widgets#" + (10 + q.project), text: q.text, at: ago(q.age), options: [q.action, "Hold"],
    };
  });
  const tree = s.projects.map((p, i) => ({
    thread: thread(i), label: "widgets#" + (i + 10), issue: "acme/widgets#" + (i + 10), repo: "acme/widgets",
    title: p.work, lastProgressAt: ago(10), upAt: ago(10), activeSlots: p.done === p.total ? 0 : Math.max(1, p.running),
    status: p.running ? "running" : p.blocked ? "waiting" : "idle", done: p.done === p.total,
    workers: Array.from({ length: p.running }, (_, j) => ({ thread: "w-" + i + "-" + j, label: p.work, status: "running", done: false, upAt: ago(1) })),
  }));
  const nodes = s.projects.flatMap((p, i) => {
    if (!p.blocked || s.asks.some(q => q.project === i)) return [];
    const { issue, thread, status } = tree[i]!;
    const dependency = issueNode(70 + i, p.blocked, "run-" + i, { unlocks: [issue] });
    const work = issueNode(10 + i, p.work, "run-" + i, { ticket: { thread, status, link: null }, blockedBy: [dependency.id] });
    return [work, dependency];
  });
  const edges = nodes.flatMap(n => n.blockedBy.map(to => ({ from: n.id, to, kind: "blockedBy", source: "github" })));
  const initiatives = s.projects.map((p, i) => {
    const t = tree[i]!;
    const ask = cards.find(c => c.ticket === t.thread);
    const status = ask ? (ask.kind === "blocker" ? "blocked" : "needsYou") : t.status;
    const health = status === "blocked" ? "blocked_on_operator" : ask ? "needs_you" : status === "idle" ? "idle" : "advancing";
    return {
      id: "run-" + i, kind: "epic_run", runId: "run-" + i, name: p.name, repo: t.repo, ticketThreads: [t.thread],
      completed: t.done || undefined, health: { state: health, reason: "" },
      progress: {
        done: p.done, total: incomplete && i === 0 ? null : p.total, moreSubIssues: incomplete && i === 1,
        running: Number(status === "running"), blocked: Number(status === "blocked"), needsYou: Number(status === "needsYou"),
        idle: Number(!t.done && status === "idle"), waiting: Number(status === "waiting"), failed: 0, paused: 0, ready: 0, skipped: 0,
        graphWaiting: [], graphReady: [], graphDone: [], graphSkipped: [],
      },
      slots: { used: Number(!t.done), activeWork: t.activeSlots, activeWorkers: p.running, includesWatcher: false },
    };
  });
  const events = (s.events ?? []).map(([minutes, kind, i, title], k) => {
    const number = 50 + k;
    const ticket = { thread: "past-" + k, missing: false, label: title, issue: "acme/widgets#" + number, part: null, initiative: s.projects[i]!.name, done: kind === "merge" };
    const pr = { forge: "github", repo: "acme/widgets", number, reference: "acme/widgets#" + number, url: "https://github.com/acme/widgets/pull/" + number };
    return { kind, id: kind + k, observedAt: ago(minutes), mergedAt: kind === "merge" ? ago(minutes) : null, pr: kind === "merge" ? pr : null, tickets: [ticket], repo: "acme/widgets", project: null };
  });
  const tally = (kind: string) => {
    const total = events.filter(e => e.kind === kind).length;
    return { total, shown: total };
  };
  const history = {
    status: s.events ? "complete" : "unavailable", windowMins: 60, from: ago(60), asOf: ago(0), recordedSince: ago(180),
    observedThrough: ago(1), staleAfter: ago(-30), gaps: [], merges: tally("merge"), starts: tally("start"), truncated: false, events,
    error: s.events ? null : "History unavailable",
  };
  const b = boardState(cards);
  const open = tree.filter(t => !t.done);
  const slots = open.reduce((sum, t) => sum + t.activeSlots, 0);
  const cap = Math.max(12, slots);
  const state = {
    ...b, cards, tree, flow: true, history, openTickets: open.length, maxTicketsTotal: 30, maxActiveWork: cap,
    counts: { ...b.counts, running: open.filter(t => t.status === "running").length, tickets: open.length },
    capacity: {
      ...b.capacity, slotsUsed: open.length, slotsCap: 30, slotsFree: 30 - open.length,
      activeWorkUsed: slots, activeWorkCap: cap, activeWorkFree: cap - slots,
      activeRunningWorkers: running(s), waitingPersonOpenTickets: cards.length,
    },
  };
  const flow = {
    enabled: true, launch: "auto", maxTickets: cap, maxTicketsTotal: 30, active: open.length, free: cap - open.length, running: [], queue: [], blocked: [], skipped: [], runs: [],
    graph: { nodes, edges, warnings: [] }, initiatives, syncedAt: ago(1), stale: false,
  };
  return { state, flow };
}

async function show(page: Page, state: object, flow: object) {
  const emit = await liveStream(page, state);
  await serveBoard(page, state, new FakeLayouts(null));
  await page.route(/\/api\/flow$/, r => r.fulfill({ json: flow }));
  await page.goto("./");
  if (page.viewportSize()!.width <= 720) await page.getByRole("tab", { name: "Glance", exact: true }).tap();
  await expect(page.locator(".mv-head")).toBeVisible();
  return emit;
}

async function openBoard(page: Page, s: Scene, incomplete = false) {
  const { state, flow } = snapshot(s, incomplete);
  const emit = await show(page, state, flow);
  return { state, emit };
}

test("Glance leads with the whole request and target before a long ticket title or status", async ({ page, isMobile }) => {
  await pinFonts(page);
  const { title, status, request, card, state } = pilotDecision();
  const layouts = new FakeLayouts();
  layouts.buckets.set("desktop", { bucket: "desktop", active: "glance", layout: null, updatedAt: card.at });
  await serveBoard(page, state, layouts);
  await liveStream(page, state);
  await page.route("**/api/msg/m0", route => route.fulfill({ json: { body: card.glanceText, from: card.ticket } }));
  await page.route("**/api/cards/c0/context", route => route.fulfill({ json: { thread: card.ticket, message: "" } }));
  const replies: string[] = [];
  await page.route("**/api/cards/c0/answer", route => {
    replies.push(route.request().postDataJSON().text);
    return route.fulfill({ json: { ok: true } });
  });
  await page.goto("./");
  const jump = page.locator('.pg-question[data-ask="c0"]');
  const tile = page.locator('article[data-card="c0"]');
  if (isMobile) await page.getByRole("tab", { name: "Glance", exact: true }).tap();
  await expect(page.locator(".nc-glance")).toContainText("1 due");
  await expect(jump).toBeInViewport({ ratio: 1 });
  await expect.poll(() => visibleWords(jump.locator("strong"))).toBe(request.toLowerCase());
  expect(await visibleWords(jump.locator(".pg-meta b"))).toBe("pr acme/widgets#81");
  await expect(jump).not.toContainText(status);
  if (isMobile) {
    await jump.tap();
    await expect(page.getByRole("tab", { name: "Needs you" })).toHaveAttribute("aria-selected", "true");
    await expect(tile).toBeFocused();
  } else {
    const lead = tile.getByText(request, { exact: true });
    const heading = tile.getByText(title, { exact: true });
    await expect(heading).toBeVisible();
    expect((await lead.boundingBox())!.y).toBeLessThan((await heading.boundingBox())!.y);
    await lead.click();
    await expect(page.locator(".insp")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.locator(".insp")).toBeHidden();
  }
  await expect(tile.locator(".nc-request")).toHaveText(request);
  await expect(tile.getByRole("link", { name: "Open PR acme/widgets#81" })).toHaveAttribute("href", card.prUrl);
  await tile.getByRole("button", { name: "Open full message" }).press("Enter");
  const dialog = page.locator("dialog.nc-dlg");
  await expect(dialog).toContainText(status);
  await expect(dialog).toContainText(request);
  await page.keyboard.press("Escape");
  await tile.getByRole("button", { name: /^hold, reply to c0/ }).press("Enter");
  await tile.getByRole("button", { name: "Undo reply “hold” to c0" }).click();
  await expect(tile.getByRole("button", { name: /^hold, reply to c0/ })).toBeVisible();
  expect(replies).toEqual([]);
});

function answers(s: Scene, text: string, preview: { target: string; request: string } | null) {
  const p = s.projects[0]!;
  const blocks = s.projects.filter(x => x.blocked);
  const first = [...s.asks].sort((a, b) => b.age - a.age)[0];
  const latest = s.events?.[0];
  const event = latest && (latest[1] === "merge" ? "merged · acme/widgets#50 · " : "started · ") + latest[3].toLowerCase();
  const count = (n: number, noun: string) => new RegExp("\\b" + n + " (?:" + noun + ")\\b").test(text);
  const changes = (kind: string) => s.events?.filter(e => e[1] === kind).length ?? 0;
  return {
    running: count(running(s), "(?:workers? )?running") || (running(s) === 0 && text.includes("no workers running")),
    progress: text.includes(p.name.toLowerCase()) && text.includes(p.done + "/" + p.total),
    blocks: blocks.length
      ? blocks.every(b => text.includes(b.name.toLowerCase()) && text.includes(b.blocked!.toLowerCase())) && /\bblocked\b/.test(text)
      : /\b(no|0) (blocks?|blockers?|blocked)\b/.test(text),
    decisions: first
      ? preview?.target === "acme/widgets#" + (10 + first.project) && preview.request === first.text.toLowerCase()
        && count(s.asks.length, "due|decisions?|need[s]? you") && text.includes(s.asks[0]!.text.toLowerCase())
      : /nothing (needs you|due)|no decisions|0 (due|decisions)/.test(text),
    hour: text.includes("last hour") && (s.events === null ? /unknown|unavailable/.test(text)
      : event ? text.includes(event) && count(changes("merge"), "(?:prs? )?merged") && count(changes("start"), "(?:tickets? )?started")
      : /no (recorded )?changes|no activity|0 (prs? )?merged.*0 (tickets? )?started/.test(text)),
  };
}

test("five visible answers in Glance", async ({ page, isMobile }, info) => {
  const sizes = isMobile ? phoneSizes : desktopSizes;
  test.setTimeout(120000);
  expect(createHash("sha256").update(json).digest("hex")).toBe("16a5af64843dca7846f4c869c60488addc9c38609673c0c2fa3eebd62dc3cbc6");
  const errors: string[] = [];
  page.on("pageerror", e => errors.push(e.message));
  const all: unknown[] = [];
  let misses = 0;
  for (const [index, scene] of scenes.entries()) {
    for (const [width, height] of sizes) {
      const fresh = await page.context().newPage();
      fresh.on("pageerror", e => errors.push(e.message));
      await fresh.setViewportSize({ width, height });
      await pinFonts(fresh);
      await fresh.clock.setFixedTime(reviewTime);
      const { state, flow } = snapshot(scene, false, reviewTime);
      await show(fresh, state, flow);
      await measure(fresh);
      await fresh.close();
      async function measure(view: Page) {
        await view.evaluate(() => document.fonts.ready);
        await view.waitForTimeout(950);
        const hero = view.locator(".pg-hero");
        const text = await visibleWords(hero);
        const first = hero.locator(".pg-question").first();
        const result = answers(scene, text, scene.asks.length ? {
          target: await visibleWords(first.locator(".pg-meta b")),
          request: await visibleWords(first.locator("strong")),
        } : null);
        const missing = Object.entries(result).filter(([, value]) => !value).map(([key]) => key);
        misses += missing.length;
        if (missing.length) console.log(scene.name, width, missing, text);
        all.push({ scene: scene.name, width, result, text });
        await view.screenshot({ path: info.outputPath(index + "-" + width + ".png"), scale: "css" });
        expect(await view.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBeTruthy();
      }
    }
  }
  await info.attach("first screen", { body: JSON.stringify(all, null, 2), contentType: "application/json" });
  console.log("Missing answers:", misses, "out of", 5 * scenes.length * sizes.length);
  expect(errors).toEqual([]);
  expect(misses).toBe(0);
});

const translation = "Translate the shipping address and order confirmation screens for international checkout";
const external = ["Invoice export", "Return labels", "Refund audits", "Tax rounding", translation];
const stalledSince = new Date(reviewTime - 80 * 3600_000).toISOString();

function releaseReview() {
  const { state, flow } = snapshot({
    name: "Release review",
    projects: [
      { name: "Queue redesign", done: 8, total: 16, running: 0, work: "Run workflow tests", blocked: "Tests need the dependency graph and triage fixes." },
      { name: "Media storage", done: 18, total: 20, running: 0, work: "Check a second checkout", blocked: "The second checkout needs the clone migration." },
      { name: "Build and release guidelines", done: 12, total: 25, running: 0, work: "Finalize the checklist", blocked: "The build team is waiting on a release certificate." },
      { name: "Consistency review", done: 6, total: 7, running: 0, work: "Check the final module" },
      { name: "Ship signed desktop builds", done: 3, total: 4, running: 0, work: "Review the store listing" },
      { name: "Type safety", done: 0, total: 2, running: 0, work: "Compare the new compiler output with the last release before enabling strict checks on all workspaces" },
    ],
    asks: [
      { project: 4, age: 175, text: "Share the store submission status and link?", action: "Share" },
      { project: 5, age: 22, text: "The packaging check passed. The next test compares the new compiler output with the last release. Action: pause local builds for ten minutes, then reply when the queue is clear.", action: "Ready" },
    ],
    events: [[9, "merge", 4, "Restore automatic updates on Windows"]],
  }, false, reviewTime);
  state.tree[3]!.lastProgressAt = stalledSince;
  const standalone = { ...state.tree[0]!, thread: "side", label: "Update the build image", title: "Update the build image", issue: null, repo: null, status: "idle" };
  const plans = [...external, "Gift cards", "Express checkout", "Order tracking", "Address lookup", "Cart sync",
    "Discount codes", "Order history", "Saved baskets", "Guest checkout", "Receipt emails"];
  const later = plans.map((name, i) => {
    const base = flow.initiatives[0]!;
    const completed = name === "Receipt emails";
    return {
      ...base, id: "plan-" + i, kind: "epic", runId: null, epicId: "acme/widgets#" + (100 + i),
      name, ticketThreads: [], completed, health: { state: "idle", reason: "No open ticket" },
      slots: { ...base.slots, used: 0, activeWork: 0 },
      progress: { ...base.progress, done: completed ? 5 : 0, total: 5, waiting: 0 },
    };
  });
  const nodes = external.map((title, i) => issueNode(100 + i, title, later[i]!.id, { external: true, labels: ["blocked: external"] }));
  const tree = [...state.tree, standalone];
  const capacity = {
    ...state.capacity, slotsUsed: tree.length, slotsFree: state.maxTicketsTotal - tree.length,
    activeWorkUsed: tree.length, activeWorkFree: state.maxActiveWork - tree.length,
  };
  return {
    state: { ...state, tree, counts: { ...state.counts, tickets: tree.length }, openTickets: tree.length, capacity },
    flow: { ...flow, initiatives: [...flow.initiatives, ...later], graph: { ...flow.graph, nodes: [...flow.graph.nodes, ...nodes] } },
  };
}

async function captureOverview(page: Page, path: string) {
  const panes = page.locator(".bench-dock, .phone-pane:visible");
  await expect(panes.first()).toBeVisible();
  await page.screenshot({ path, scale: "css", mask: [panes], maskColor: "#111a26" });
}

test.describe("the same dashboard on both layouts", () => {
  test.beforeEach(async ({ page, isMobile }) => {
    await page.setViewportSize(isMobile ? { width: 390, height: 844 } : { width: 1366, height: 768 });
    await pinFonts(page);
  });

  test("first look at idle work with seven occupied slots and two decisions", async ({ page, isMobile }, info) => {
    await page.clock.setFixedTime(reviewTime);
    const { state, flow } = releaseReview();
    await show(page, state, flow);
    const hero = page.locator(".pg-hero");
    await expect(hero.getByRole("button", { name: "Current work 6" })).toHaveAttribute("aria-pressed", "true");
    await expect(hero.locator("h2")).toHaveText("No workers running");
    await expect(hero.locator(".pg-heading")).toContainText("4 idle tickets");
    if (!isMobile) await expect(page.getByRole("button", { name: /^Capacity:/ })).toContainText("7/12 execution slots · 0 workers running");
    await expect(hero.locator(".pg-activity button")).toHaveText(["0 workers running", "7 open tickets"]);
    await expect(hero.locator(".pg-summary button")).toHaveText(["3 blocked", "1 stalled", "2 need you"]);
    await expect(hero.locator(".pg-counts")).toContainText("1 PR merged · 0 tickets started");
    const visible = await visibleWords(hero);
    expect(visible).toContain("merged · acme/widgets#50 · restore automatic updates on windows");
    expect(visible).toContain("release certificate");
    expect(visible).toContain("no progress in 80h. cause unknown.");
    const first = hero.locator(".pg-question").first();
    expect(await visibleWords(first)).toContain("share the store submission status and link?");
    expect(await visibleWords(first.locator(".pg-meta b"))).toBe("acme/widgets#14");
    await expect(first).toBeInViewport({ ratio: 1 });
    await expect(hero.locator(".pg-event")).toBeInViewport({ ratio: 1 });
    await expect(hero.locator(".pg-event time")).toHaveText("9m ago");
    await captureOverview(page, info.outputPath("idle.png"));
    if (isMobile) await hero.getByRole("button", { name: "See all 4", exact: true }).tap();
    await expect(hero.locator(".pg-work").filter({ hasText: "Queue redesign" })).toContainText("dependency graph and triage fixes");
  });

  test("all eight blocked groups open from the 22-group portfolio and search keeps the hidden due count", async ({ page, isMobile }) => {
    await page.clock.setFixedTime(reviewTime);
    const { state, flow } = releaseReview();
    await show(page, state, flow);
    const hero = page.locator(".pg-hero");
    const blocked = hero.locator(".pg-work .pg-name");
    const current = ["Queue redesign", "Media storage", "Build and release guidelines"];
    await hero.getByRole("button", { name: "3 blocked" }).click();
    await expect.poll(async () => (await blocked.allTextContents()).sort()).toEqual([...current].sort());
    await hero.getByRole("button", { name: "All groups 22" }).click();
    await expect(hero.locator(".pg-summary button")).toHaveText(["8 blocked", "1 stalled", "2 need you", "10 waiting", "1 done"]);
    await hero.getByRole("button", { name: "8 blocked" }).click();
    await expect.poll(async () => (await blocked.allTextContents()).sort()).toEqual([...current, ...external].sort());
    await expect(hero.locator(".pg-question")).toHaveCount(0);
    const last = hero.locator(".pg-work").filter({ hasText: translation });
    await expect(last).toContainText("widgets#104 · External blocker");
    await last.click();
    if (!isMobile) await page.getByRole("button", { name: "Open full inspector" }).click();
    await expect(page.getByRole("dialog").getByRole("heading", { level: 2 })).toHaveText(translation);
    if (isMobile) await page.goBack();
    else await page.keyboard.press("Escape");
    if (!isMobile) await page.keyboard.press("Escape");
    await expect(last).toBeFocused();
    await expect(last).toBeInViewport();
    await expect(hero.getByRole("button", { name: "8 blocked" })).toHaveAttribute("aria-pressed", "true");
    await hero.getByRole("button", { name: "Current work 6" }).click();
    if (isMobile) await page.getByRole("button", { name: /Glance, board views/ }).tap();
    await (await searchBox(page)).fill("international checkout");
    await expect(hero.locator(".pg-summary button")).toHaveText(["1 blocked"]);
    await expect(hero.getByRole("button", { name: "All groups 1" })).toHaveAttribute("aria-pressed", "true");
    await expect(blocked).toHaveText([translation]);
    await expect(hero.locator(".pg-note")).toContainText("2 due, hidden by the filter");
    await expect(hero).not.toContainText("Nothing due");
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  });

  test("a standalone decision stays board-wide until a status narrows the request list", async ({ page }) => {
    await page.clock.setFixedTime(reviewTime);
    const { state, flow } = releaseReview();
    const standalone = { ...gateCards(3)[2]!, ticket: "side", label: "Build image", text: "Use the new test image?", options: ["Use it", "Hold"] };
    const cards = [...state.cards, standalone];
    const capacity = { ...state.capacity, waitingPersonOpenTickets: cards.length };
    await show(page, { ...state, cards, capacity, counts: { ...state.counts, cards: cards.length } }, flow);
    const hero = page.locator(".pg-hero");
    const side = hero.locator(".pg-request").filter({ hasText: standalone.text });
    await expect(hero.locator(".pg-requests h3")).toContainText("3 due board-wide");
    await expect(side.locator(".pg-parent")).toContainText("Standalone");
    await hero.getByRole("button", { name: "2 need you" }).click();
    await expect(hero.locator(".pg-requests h3")).toContainText("2 due in selection");
    await expect(side).toHaveCount(0);
    await hero.getByRole("button", { name: "Clear status filter" }).click();
    await expect(side).toBeVisible();
  });

  test("the multi-sentence request opens its own card and returns to the exact action without a reply", async ({ page }) => {
    await page.clock.install({ time: reviewTime });
    const { state, flow } = releaseReview();
    const mutations: string[] = [];
    await page.route("**/api/cards/**", route => {
      if (route.request().method() === "GET") return route.fallback();
      mutations.push(route.request().url());
      return route.fulfill({ json: { ok: true } });
    });
    await show(page, state, flow);
    const preview = page.locator('.pg-question[data-ask="c1"]');
    await expect(preview.locator("strong")).toHaveText("Pause local builds for ten minutes, then reply when the queue is clear.");
    await expect(preview.locator(".pg-meta b")).toHaveText("acme/widgets#15");
    await preview.click();
    const full = page.locator('article[data-card="c1"]');
    await expect(full).toBeFocused();
    await expect(full).toBeInViewport();
    await expect(full.locator(".nc-undo")).toHaveCount(0);
    await page.goBack();
    await expect(page.locator(".nc-undo")).toHaveCount(0);
    await page.clock.runFor(state.service.undoSecs * 1000 + 500);
    await expect(preview).toBeFocused();
    await expect(preview).toBeInViewport();
    expect(mutations).toEqual([]);
  });

  test("first look at busy work with a named change, active tasks and a blocker", async ({ page }, info) => {
    await page.clock.setFixedTime(reviewTime);
    const { state, flow } = snapshot(scenes[0]!, false, reviewTime);
    await show(page, state, flow);
    const hero = page.locator(".pg-hero");
    await expect(hero.locator("h2")).toHaveText("3 workers running");
    await expect(hero.locator(".pg-summary button")).toHaveText(["1 moving", "1 blocked", "1 needs you"]);
    expect(await visibleWords(hero.locator(".pg-event"))).toContain("merged · acme/widgets#50 · restore sign-in after onboarding");
    await expect(hero.locator(".pg-event")).toBeInViewport({ ratio: 1 });
    await expect(hero.locator(".pg-event time")).toHaveText("2m ago");
    await expect(hero.locator(".pg-work").filter({ hasText: "Cloud sync" })).toContainText("Checking offline edits");
    await expect(hero.locator(".pg-work").filter({ hasText: "Mobile launch" })).toContainText("Testing the new onboarding flow");
    await expect(hero.locator(".pg-work").filter({ hasText: "Search" })).toContainText("Test index is at capacity");
    const first = hero.locator(".pg-question").first();
    expect(await visibleWords(first)).toContain("double the test index size?");
    expect(await visibleWords(first.locator(".pg-meta b"))).toBe("acme/widgets#12");
    await expect(first).toContainText("Search");
    await expect(hero.locator(".pg-question").filter({ hasText: "Ship the new onboarding" })).toContainText("Mobile launch");
    await expect(hero.locator(".pg-work .pg-why").last()).toBeInViewport({ ratio: 1 });
    await expect(first).toBeInViewport({ ratio: 1 });
    await captureOverview(page, info.outputPath("moving.png"));
    await hero.locator(".pg-hour").click();
    await expect(page.locator(".mv-head")).toBeFocused();
    await expect(page.locator(".pg-timeline")).toBeInViewport({ ratio: 1 });
  });

  test("the moving filter keeps incomplete progress and opens the named initiative", async ({ page, isMobile }) => {
    await openBoard(page, { ...scenes[0]!, asks: [] }, true);
    const moving = page.getByRole("button", { name: "2 moving" });
    await moving.click();
    await expect(moving).toHaveAttribute("aria-pressed", "true");
    const rows = page.locator(".pg-work");
    await expect(rows).toHaveCount(2);
    const label = rows.first();
    await expect(label).toContainText("Mobile launch");
    await expect(label.locator(".pg-progress")).toContainText("1 open");
    await expect(label.locator("progress")).toHaveCount(0);
    await expect(rows.last().locator(".pg-progress")).toContainText("6/10+");
    await expect(rows.last().locator(".pg-progress")).toHaveAttribute("title", "6 done of at least 10");
    await expect(rows.last().locator("progress")).toHaveCount(0);
    await label.click();
    if (!isMobile) await page.getByRole("button", { name: "Open full inspector" }).click();
    await expect(page.getByRole("dialog").getByRole("heading", { level: 2 })).toHaveText("Mobile launch");
    if (isMobile) await page.goBack();
    else await page.keyboard.press("Escape");
    if (!isMobile) await page.keyboard.press("Escape");
    await expect(label).toBeFocused();
  });

  test("a 20/1/1 split keeps both single groups selectable", async ({ page }) => {
    await page.clock.setFixedTime(reviewTime);
    const { state, flow } = snapshot({
      name: "Regional rollout", asks: [], events: [],
      projects: Array.from({ length: 22 }, (_, i) => ({
        name: "Region " + (i + 1), work: "Verify translated address labels", done: 1, total: 2, running: Number(i === 20),
        blocked: i < 20 ? "Waiting for the address import" : undefined,
      })),
    }, false, reviewTime);
    state.tree[21]!.lastProgressAt = stalledSince;
    await show(page, state, flow);
    const hero = page.locator(".pg-hero");
    await expect(hero.locator(".pg-summary button")).toHaveText(["1 moving", "20 blocked", "1 stalled"]);
    const widths = await hero.locator(".pg-distribution > span").evaluateAll(bands => bands.map(b => b.getBoundingClientRect().width));
    const total = widths.reduce((a, b) => a + b, 0);
    expect(widths.map(w => Math.round(w / total * 22))).toEqual([1, 20, 1]);
    await hero.getByRole("button", { name: "1 stalled" }).click();
    await expect(hero.locator(".pg-work .pg-name")).toHaveText(["Region 22"]);
    await expect(hero.locator(".pg-work")).toContainText("No progress in 80h. Cause unknown.");
    await hero.getByRole("button", { name: "1 moving" }).click();
    await expect(hero.locator(".pg-work .pg-name")).toHaveText(["Region 21"]);
    await hero.getByRole("button", { name: "20 blocked" }).click();
    await expect(hero.locator(".pg-work")).toHaveCount(20);
  });

  test("a failed worker read on a live stream leaves the other workers and recent movement intact", async ({ page }) => {
    const { state, flow } = snapshot(scenes[0]!);
    const statusStale = { since: flow.syncedAt, error: "read failed" };
    const tree = state.tree.map((t, i) => i === 1 ? { ...t, workers: t.workers.map(w => ({ ...w, statusStale })) } : t);
    const emit = await show(page, { ...state, tree }, flow);
    const hero = page.locator(".pg-hero");
    await expect(hero.locator("h2")).toHaveText("Worker status unconfirmed");
    await expect(hero.locator(".pg-note")).toHaveText("Last known · 3 workers running");
    await expect(hero.locator(".pg-activity button").first()).toHaveText("2 workers running");
    const sync = hero.locator(".pg-work").filter({ hasText: "Cloud sync" });
    await expect(sync).toContainText("Status unconfirmed");
    await expect(hero.locator(".pg-event")).toContainText("Restore sign-in after onboarding");
    await emit({ ...state, rev: 2 });
    await expect(hero.locator("h2")).toHaveText("3 workers running");
    await expect(hero.locator(".pg-activity button").first()).toHaveText("3 workers running");
    await expect(sync).toContainText("Checking offline edits");
    await expect(sync).not.toContainText("Status unconfirmed");
  });

  test("a stale flow and a silent stream retain the last evidence without claiming clearance", async ({ page }) => {
    await page.clock.install({ time: reviewTime });
    const { state, flow } = snapshot({ ...scenes[0]!, asks: [] }, false, reviewTime);
    await show(page, state, { ...flow, stale: true });
    const hero = page.locator(".pg-hero");
    await expect(hero.locator("h2")).toHaveText("3 workers running");
    await expect(hero.locator(".pg-note")).toContainText("Board stale");
    await expect(hero).not.toContainText("Nothing due");
    await page.clock.pauseAt(reviewTime + 10000);
    await page.clock.fastForward(55000);
    await expect(hero.locator("h2")).toHaveText("Board offline");
    await expect(hero.locator(".pg-note")).toContainText("Last known work · 3 workers running");
    await expect(hero.locator(".pg-counts")).toContainText("Partial");
    await expect(hero.locator(".pg-event")).toContainText("Restore sign-in after onboarding");
    await expect(hero.locator(".pg-work").filter({ hasText: "Search" })).toContainText("Test index is at capacity");
    await expect(hero).not.toContainText("Nothing due");
  });

  test("occupied slots keep their named waits without implying work is running", async ({ page }) => {
    const { state, flow } = snapshot({ ...scenes[1]!, asks: [scenes[1]!.asks[0]!] });
    const since = new Date(Date.now() - 8 * 3600_000).toISOString();
    const tree = state.tree.map((ticket, i) => ({
      ...ticket, activeSlots: 1, upAt: since, lastProgressAt: since,
      pr: i === 0 ? { state: "open", number: 81, readiness: { checks: "pending" } } : null,
    }));
    await show(page, { ...state, tree }, flow);
    const hero = page.locator(".pg-hero");
    await expect(hero.locator("h2")).toHaveText("No workers running");
    await expect(hero.getByRole("heading", { name: "What’s moving" })).toHaveCount(0);
    await expect(hero.locator(".pg-summary button")).toHaveText(["1 stalled", "1 needs you", "1 waiting"]);
    await expect(hero.locator(".pg-work").filter({ hasText: "Dispatch" })).toContainText("Waiting for CI");
    await expect(hero.locator(".pg-work").filter({ hasText: "Type safety" })).toContainText("No progress in 8h. Cause unknown.");
    await expect(hero.locator(".pg-question")).toContainText("Publish the signed builds?");
    await expect(hero.locator(".pg-event")).toContainText("Started · Review dashboard tests");
    await page.context().setOffline(true);
    await expect(hero.locator("h2")).toHaveText("Board offline");
    await expect(hero.locator(".pg-note")).toContainText("Last known work · No workers running");
    await expect(hero.locator(".pg-hour")).toContainText("Partial");
    await expect(hero.locator(".pg-work").filter({ hasText: "Dispatch" })).toContainText("Waiting for CI");
  });

  test("shows queue evidence only for the matching commit and marks it as last known", async ({ page }) => {
    const { state, flow } = snapshot({ ...scenes[1]!, asks: [] });
    const observed = (head: string) => ({ ...state, tree: [{
      ...state.tree[0]!,
      readyWait: { pr: "acme/widgets#81", head: "abcdef1234567", since: null },
      pr: { number: 81, repository: "acme/widgets", state: "queued", head },
    }, ...state.tree.slice(1)] });
    const emit = await show(page, observed("7654321"), flow);
    const work = page.locator(".pg-work").filter({ hasText: "Dispatch" });
    await expect(work).toContainText("Waiting for PR readiness");
    await expect(work).not.toContainText(/queue/i);
    await emit(observed("abcdef1"));
    await expect(work).toContainText("Waiting for PR readiness · Last known · Queued for merge");
    await expect(work).not.toContainText("In the merge queue");
  });

  test("keeps both snoozed waits in the work row and out of the decision list", async ({ page }) => {
    const { state, flow } = snapshot({ ...scenes[1]!, asks: [] });
    const cards = gateCards(2).map((card, i) => ({
      ...card, ticket: state.tree[0]!.thread, label: i ? "Import" : "Export",
      readyWhen: i ? "Staging is ready" : "Release window",
      snoozedUntil: new Date(Date.now() + (i ? 15 : 45) * 60000).toISOString(),
    }));
    await show(page, { ...state, cards }, flow);
    const hero = page.locator(".pg-hero");
    await expect(hero.locator(".pg-work").filter({ hasText: "Dispatch" })).toContainText(/Import · Staging is ready · Wakes.*Export · Release window · Wakes/);
    await expect(hero.locator(".pg-question")).toHaveCount(0);
  });

  test("flags a failed standalone ticket outside Current work", async ({ page }) => {
    const { state, flow } = snapshot({ ...scenes[1]!, asks: [] });
    const failed = { thread: "standalone", label: "Import", title: "Restore orders", status: "failed", done: false };
    await show(page, { ...state, tree: [...state.tree, failed] }, flow);
    const hero = page.locator(".pg-hero");
    await expect(hero).not.toContainText("No blocks");
    await expect(hero).toContainText("1 blocked outside Current work");
    await hero.getByRole("button", { name: /All groups/ }).click();
    await expect(hero.locator(".pg-work").filter({ hasText: "Standalone" })).toContainText("Restore orders");
  });

  test("keeps a sibling wait visible beside a decision without counting the initiative twice", async ({ page }) => {
    const { state, flow } = snapshot({ ...scenes[1]!, asks: [scenes[1]!.asks[0]!] });
    const ticket = { ...state.tree[1]!, thread: "checks", issue: "acme/widgets#14", label: "widgets#14",
      pr: { state: "open", number: 14, readiness: { checks: "pending" } } };
    flow.initiatives[1]!.ticketThreads.push(ticket.thread);
    await show(page, { ...state, tree: [...state.tree, ticket] }, flow);
    const hero = page.locator(".pg-hero");
    await expect(hero.locator(".pg-summary button")).toHaveText(["1 needs you", "2 waiting"]);
    await expect(hero.locator(".pg-question")).toContainText("Publish the signed builds?");
    await expect(hero.locator(".pg-work").filter({ hasText: "Signed builds" })).toContainText("widgets#14 · Waiting for CI");
  });

  test("phone Back avoids a replacement request with the same ID", async ({ page, isMobile }) => {
    test.skip(!isMobile, "Phone remounts the overview on Back");
    const { state, emit } = await openBoard(page, { ...scenes[1]!, asks: [scenes[1]!.asks[0]!] });
    const hero = page.locator(".pg-hero");
    const request = hero.locator(".pg-question");
    await request.tap();
    await expect(page.locator('article[data-card="c0"]')).toBeFocused();
    const replacement = { ...state.cards[0]!, handle: "replacement", text: "Rebuild the search index?" };
    await emit({ ...state, cards: [replacement] });
    await page.goBack();
    await expect(request).toContainText(replacement.text);
    await expect(hero).toBeFocused();
  });

  test("Back returns to a request beyond the first three in the chosen scope", async ({ page }) => {
    await openBoard(page, scenes[1]!);
    const hero = page.locator(".pg-hero");
    const all = hero.getByRole("button", { name: /All groups/ });
    await all.click();
    await hero.getByRole("button", { name: "See all 4 requests" }).click();
    const fourth = hero.locator(".pg-question").nth(3);
    const id = await fourth.getAttribute("data-ask");
    await fourth.click();
    await expect(page.locator(`article[data-card="${id}"]`)).toBeFocused();
    await page.goBack();
    await expect(all).toHaveAttribute("aria-pressed", "true");
    await expect(fourth).toBeFocused();
    await expect(fourth).toBeInViewport();
    const needs = hero.getByRole("button", { name: "3 need you" });
    await needs.click();
    await fourth.click();
    await expect(page.locator(`article[data-card="${id}"]`)).toBeFocused();
    await page.goBack();
    await expect(all).toHaveAttribute("aria-pressed", "true");
    await expect(needs).toHaveAttribute("aria-pressed", "true");
    await expect(fourth).toBeFocused();
  });
});

test("the same mixed portfolio follows live worker recovery, closure and search at both widths", async ({ page, isMobile }) => {
  const { board, flow, recovered, closed } = mixedGlance();
  await page.clock.install();
  await serveBoard(page, board, new FakeLayouts("glance"));
  const emit = await liveStream(page, board);
  await page.route(/\/api\/flow$/, route => route.fulfill({ json: flow }));
  await page.goto("./");
  if (isMobile) await page.getByRole("tab", { name: "Glance", exact: true }).tap();
  const hero = page.getByRole("region", { name: "Initiative progress" });
  const check = async (current: number, blocked: number, workers: number, tickets: number) => {
    await expect(hero.locator(".pg-scopes [role=\"group\"] button")).toHaveText(["Current work " + current, "All groups 8"]);
    await expect(hero.locator(".pg-activity button")).toHaveText([workers + " workers running", tickets + " open tickets"]);
    if (blocked) await expect(hero.locator(".pg-summary")).toContainText(blocked + " blocked");
    else await expect(hero).not.toContainText("No blocks");
    const included = await hero.locator(".pg-scopes [aria-pressed=true]").textContent();
    const counts = await hero.locator(".pg-summary button").allTextContents();
    expect(counts.reduce((n, text) => n + parseInt(text), 0)).toBe(included?.startsWith("Current") ? current : 8);
    await expect(hero).toContainText("Board stale");
    await expect(page.locator(isMobile ? "#phone-tab-initiatives .side-count" : '[data-pane="initiatives"] .pane-count')).toHaveText("8");
  };
  await check(5, 2, 5, 6);
  await expect(page.locator("tfoot tr[data-init]")).toContainText("Standalone");
  await expect(page.locator("tbody tr[data-init]")).toHaveCount(7);
  await emit(recovered);
  await page.clock.fastForward(7000);
  await check(5, 1, 6, 6);
  await expect(hero.getByRole("button", { name: /Delivery/ })).toContainText(/Running · /);
  await expect(page.locator("tbody tr[data-init]").nth(3)).toContainText("Delivery");
  await emit(closed);
  await page.clock.fastForward(7000);
  await check(4, 0, 5, 5);
  await hero.getByRole("button", { name: "All groups 8" }).click();
  await check(4, 2, 5, 5);
  await hero.getByRole("button", { name: "2 blocked" }).click();
  await expect(page.locator("tbody tr[data-init] .ini-name")).toHaveText(["Delivery", "Unstarted"]);
  await hero.getByRole("button", { name: "5 workers running" }).click();
  await expect(page.getByRole("list", { name: "Running workers" }).getByRole("button")).toHaveCount(5);
  if (isMobile) {
    const tab = page.getByRole("tab", { name: "Initiatives, 8" });
    await tab.tap();
    await expect(tab).toHaveAttribute("aria-selected", "true");
    await expect(page.locator("tbody tr[data-init]")).toHaveCount(7);
    await expect(page.locator("tbody tr[data-init]").last()).toContainText("Released");
    await page.getByRole("tab", { name: "Glance", exact: true }).tap();
  }
  if (isMobile) await page.getByRole("button", { name: /Glance, board views/ }).tap();
  const box = await searchBox(page);
  await box.fill("Balances");
  await expect(hero.locator(".pg-heading")).toContainText("Board-wide workers · Filtered work");
  await expect(hero.locator(".pg-scopes [role=\"group\"] button")).toHaveText(["Current work 1", "All groups 1"]);
  await expect(hero.locator(".pg-summary button")).toHaveText(["1 moving"]);
  await expect(hero.locator(".pg-activity button")).toHaveText(["3 workers running", "2 open tickets"]);
  await expect(page.locator("tbody tr[data-init] .ini-name")).toHaveText(["Accounts"]);
  await box.fill("Unstarted dependency");
  await expect(hero.getByRole("button", { name: "All groups 1" })).toHaveAttribute("aria-pressed", "true");
  await expect(hero.locator(".pg-scopes [role=\"group\"] button")).toHaveText(["Current work 0", "All groups 1"]);
  await expect(hero.locator(".pg-summary button")).toHaveText(["1 blocked"]);
  await expect(hero.locator(".pg-activity button")).toHaveText(["0 workers running", "0 open tickets"]);
  await expect(page.getByText(/Nothing on the board matches/)).toHaveCount(0);
  await box.fill("Released");
  await expect(hero.locator(".pg-work")).toContainText("Completed");
  await expect(hero).toContainText("Board stale");
  if (!isMobile) {
    await fromMenu(page, "Edit layout");
    await page.getByRole("group", { name: "Panes on the board" }).getByRole("button", { name: "Initiatives" }).click();
    await page.getByRole("button", { name: "Done", exact: true }).click();
    await expect(hero).toHaveCount(0);
    await expect(page.getByText(/Nothing on the board matches/)).toBeVisible();
  }
});

test("a held group leaves Current work but stays in All groups when its last ticket closes", async ({ page, isMobile }) => {
  const { flow, recovered, closed } = mixedGlance();
  await serveBoard(page, recovered, new FakeLayouts("glance"));
  const emit = await liveStream(page, recovered);
  await page.route(/\/api\/flow$/, route => route.fulfill({ json: flow }));
  await page.goto("./");
  if (isMobile) await page.getByRole("tab", { name: "Glance", exact: true }).tap();
  const hero = page.locator(".pg-hero");
  const blocked = hero.locator('.pg-summary button[data-state="blocked"]');
  await expect(blocked).toHaveText("1 blocked");
  if (isMobile) await blocked.press("Enter");
  else await blocked.click();
  const heading = page.locator(".ini-scope h2");
  await expect(blocked).toBeFocused();
  await expect(heading).toHaveText("Blocked groups · 1");
  await expect(page.locator('tr[data-init="run-Delivery"]')).toBeVisible();
  await emit(closed);
  await expect(hero.locator('.pg-scopes [role="group"] button')).toHaveText(["Current work 4", "All groups 8"]);
  await expect(blocked).toHaveText("0 blocked");
  await expect(heading).toHaveText("Blocked groups · 0");
  await expect(blocked).toBeFocused();
  await expect(page.locator(".ini-glance .ini-gone")).toContainText("Delivery");
  await hero.getByRole("button", { name: "All groups 8" }).click();
  await expect(page.locator('tr[data-init="run-Delivery"]')).toBeVisible();
  await expect(blocked).toHaveText("2 blocked");
});

for (const view of ["Current work", "Blocked"]) {
  test(`a held work row in ${view} keeps focus across ticket closure and reopening`, async ({ page, isMobile }) => {
    const { flow, recovered, closed } = mixedGlance();
    await serveBoard(page, recovered, new FakeLayouts("glance"));
    const emit = await liveStream(page, recovered);
    await page.route(/\/api\/flow$/, route => route.fulfill({ json: flow }));
    await page.goto("./");
    if (isMobile) await page.getByRole("tab", { name: "Glance", exact: true }).tap();
    const hero = page.locator(".pg-hero");
    if (view === "Blocked") {
      await hero.getByRole("button", { name: "1 blocked" }).press("Enter");
      await expect(hero.getByRole("button", { name: "1 blocked" })).toBeFocused();
    }
    const delivery = hero.getByRole("button", { name: /Delivery/ });
    await delivery.focus();
    await emit(closed);
    await expect(hero.locator(".pg-groups")).toContainText("No longer listed");
    await expect(delivery).toBeFocused();
    await expect(delivery).toBeDisabled();
    await page.keyboard.press("Enter");
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await emit({ ...recovered, rev: 4 });
    await expect(delivery).toBeEnabled();
    await expect(delivery).toBeFocused();
    await page.keyboard.press("Enter");
    if (!isMobile) await page.getByRole("button", { name: "Open full inspector" }).click();
    await expect(page.getByRole("dialog").getByRole("heading", { level: 2 })).toHaveText("Delivery");
  });
}

for (const focused of ["Accounts", "Delivery"]) {
  test(`the overview shows the remaining blocker when ${focused} has focus`, async ({ page, isMobile }) => {
    const { flow, recovered, closed } = mixedGlance();
    const ticket = { ...recovered.tree[4]!, thread: "th-widgets-61", issue: "acme/widgets#61", label: "widgets#61", title: "New work", workers: [] };
    flow.initiatives.find(i => i.name === "Unstarted")!.ticketThreads = [ticket.thread];
    const start = { ...recovered, tree: [...recovered.tree, ticket] };
    await serveBoard(page, start, new FakeLayouts("glance"));
    const emit = await liveStream(page, start);
    await page.route(/\/api\/flow$/, route => route.fulfill({ json: flow }));
    await page.goto("./");
    if (isMobile) await page.getByRole("tab", { name: "Glance", exact: true }).tap();
    const hero = page.locator(".pg-hero");
    const groups = hero.locator(".pg-groups");
    await expect(hero.locator('.pg-summary button[data-state="blocked"]')).toHaveText("2 blocked");
    const button = groups.locator(".pg-work").filter({ hasText: focused });
    await button.focus();
    await emit({ ...closed, tree: [...closed.tree, ticket] });
    await expect(hero.locator('.pg-summary button[data-state="blocked"]')).toHaveText("1 blocked");
    await expect(button).toBeFocused();
    if (focused === "Delivery") await expect(button).toBeDisabled();
    const remaining = groups.getByRole("button", { name: /Unstarted/ });
    await expect(remaining).toContainText("Blocked");
    await remaining.focus();
    await emit({ ...start, rev: 4 });
    await expect(hero.locator('.pg-summary button[data-state="blocked"]')).toHaveText("2 blocked");
    await expect(remaining).toBeFocused();
    await page.keyboard.press("Enter");
    if (!isMobile) await page.getByRole("button", { name: "Open full inspector" }).click();
    await expect(page.getByRole("dialog").getByRole("heading", { level: 2 })).toHaveText("Unstarted");
  });
}

test("two successive closures cannot put another initiative under a stationary pointer", async ({ page, isMobile }) => {
  test.skip(isMobile, "Mouse hover");
  const tree = mixedGlance().recovered.tree.slice(0, 5).map((t, i) => ({ ...t, workers: [], status: i < 2 ? "running" : "blocked" }));
  const flow = loadFlow(tree.map(t => ({
    id: t.thread, name: t.label, repo: t.repo, kind: "epic_run", threads: [t.thread], done: 0, total: 1, ready: 0,
  })));
  const board = loadBoard([], tree);
  await serveBoard(page, board, new FakeLayouts("glance"));
  const emit = await liveStream(page, board);
  await page.route(/\/api\/flow$/, route => route.fulfill({ json: flow }));
  await page.goto("./");
  const hero = page.locator(".pg-hero");
  const first = hero.locator(".pg-work").first();
  await first.focus();
  const third = hero.locator(".pg-work").filter({ hasText: "widgets#3" });
  const box = (await third.boundingBox())!;
  const x = box.x + box.width / 2, y = box.y + box.height / 2;
  await page.mouse.move(x, y);
  expect(await third.evaluate(el => el.matches(":hover"))).toBe(true);
  for (const n of [3, 4]) {
    await emit({ ...board, rev: n, tree: tree.filter((_, i) => i < 2 || i >= n) });
    await expect(hero.locator('.pg-summary button[data-state="blocked"]')).toHaveText(`${5 - n} blocked`);
    await expect(third).toBeDisabled();
    expect(await third.evaluate(el => el.matches(":hover"))).toBe(true);
    await expect(hero.locator(".pg-work").filter({ hasText: `widgets#${n + 1}` })).toBeEnabled();
    await expect(first).toBeFocused();
  }
  await page.mouse.click(x, y);
  await expect(page.getByRole("dialog")).toHaveCount(0);
});

test("count controls retain focus when their last item leaves", async ({ page, isMobile }) => {
  const worker = { thread: "worker", label: "Checks", status: "running", done: false };
  const work = { thread: "t", label: "tools#1", repo: "acme/tools", issue: "acme/tools#1", status: "running", done: false, workers: [worker] };
  const state = { ...boardState(), tree: [work] };
  await serveBoard(page, state, new FakeLayouts("glance"));
  const emit = await liveStream(page, state);
  await page.goto("./");
  if (isMobile) await page.getByRole("tab", { name: "Glance", exact: true }).tap();
  const hero = page.locator(".pg-hero");
  let rev = 1;
  for (const name of [/Current work/, /All groups/, /workers? running/, /open tickets?/]) {
    const control = hero.getByRole("button", { name });
    await expect(control).toContainText("1");
    await control.focus();
    await emit({ ...state, tree: [], rev: ++rev });
    await expect(control).toContainText("0");
    await expect(control).toBeFocused();
    await expect(control).toBeDisabled();
    await control.press("Enter");
    await expect(control).toBeFocused();
    await expect(page.locator(".ini-scope")).toHaveCount(0);
    await emit({ ...state, rev: ++rev });
    await expect(control).toBeEnabled();
  }
});

test("a newer focus move wins while a status jump is pending", async ({ page, isMobile }) => {
  const { board, flow } = mixedGlance();
  await serveBoard(page, board, new FakeLayouts("glance"));
  await liveStream(page, board);
  await page.route(/\/api\/flow$/, route => route.fulfill({ json: flow }));
  await page.goto("./");
  if (isMobile) await page.getByRole("tab", { name: "Glance", exact: true }).tap();
  const hero = page.locator(".pg-hero");
  const blocked = hero.getByRole("button", { name: "2 blocked" });
  await blocked.evaluate(async (button, phone) => {
    button.focus();
    button.dispatchEvent(new MouseEvent("click", { bubbles: true, detail: phone ? 0 : 1 }));
    document.querySelector<HTMLButtonElement>(".pg-scopes button")!.focus();
    await new Promise<void>(resolve => requestAnimationFrame(() => resolve()));
  }, isMobile);
  await expect(blocked).toHaveAttribute("aria-pressed", "true");
  await expect(hero.getByRole("button", { name: "Current work 5" })).toBeFocused();
});

test("an arriving request on a held blocked group is available through Show updates", async ({ page, isMobile }) => {
  const { board, flow } = mixedGlance();
  await serveBoard(page, board, new FakeLayouts("glance"));
  const emit = await liveStream(page, board);
  await page.route(/\/api\/flow$/, route => route.fulfill({ json: flow }));
  if (isMobile) await page.setViewportSize({ width: 320, height: 568 });
  await page.goto("./");
  if (isMobile) await page.getByRole("tab", { name: "Glance", exact: true }).tap();
  const blocked = page.locator('.pg-summary button[data-state="blocked"]');
  await blocked.press("Enter");
  const heading = page.getByRole("heading", { name: "Blocked groups · 2" });
  await expect(blocked).toBeFocused();
  await expect(blocked).toBeInViewport({ ratio: 1 });
  await heading.focus();
  const request = { ...gateCards(1)[0]!, ticket: "th-widgets-5", label: "widgets#5" };
  await emit({ ...board, rev: 2, cards: [request] });
  const ask = page.locator('tr[data-init="run-Delivery"] .ini-ask');
  await expect(ask).toHaveCount(0);
  await page.getByRole("button", { name: "Show updates", exact: true }).click();
  await expect(ask).toHaveText("widgets#5 decision");
  await expect(blocked).toHaveAttribute("aria-pressed", "true");
});

test("a held Blocked request keeps focus if another client resolves it", async ({ page, isMobile }) => {
  const { board, flow } = mixedGlance();
  const request = { ...gateCards(1)[0]!, ticket: "th-widgets-5", label: "widgets#5" };
  const base = { ...board, cards: [request] };
  await serveBoard(page, base, new FakeLayouts("glance"));
  const emit = await liveStream(page, base);
  await page.route(/\/api\/flow$/, route => route.fulfill({ json: flow }));
  await page.goto("./");
  if (isMobile) await page.getByRole("tab", { name: "Glance", exact: true }).tap();
  const blocked = page.locator('.pg-summary button[data-state="blocked"]');
  await blocked.press("Enter");
  await expect(blocked).toBeFocused();
  const ask = page.locator('tr[data-init="run-Delivery"] .ini-ask');
  await ask.focus();
  await expect(ask).toBeFocused();
  await emit({ ...board, rev: 2 });
  await expect(ask).toHaveText("Request changed");
  await expect(ask).toHaveAttribute("aria-disabled", "true");
  await expect(ask).toBeFocused();
  await ask.press("Enter");
  await expect(ask).toBeFocused();
  await expect(blocked).toHaveAttribute("aria-pressed", "true");
  await page.getByRole("button", { name: "Show updates", exact: true }).click();
  await expect(ask).toHaveCount(0);
  await expect(blocked).toHaveAttribute("aria-pressed", "true");
});

test("closing the last ticket keeps its focused request until refresh and drops its group count", async ({ page, isMobile }) => {
  const request = { ...gateCards(1)[0]!, ticket: "gone", label: "tools#1" };
  const gone = { thread: "gone", label: "tools#1", repo: "acme/tools", issue: "acme/tools#1", status: "blocked", done: false };
  const keep = { ...gone, thread: "keep", label: "widgets#2", repo: "acme/widgets", issue: "acme/widgets#2", status: "idle" };
  const state = { ...boardState(), cards: [request], tree: [gone, keep] };
  await serveBoard(page, state, new FakeLayouts("glance"));
  const emit = await liveStream(page, state);
  await page.goto("./");
  if (isMobile) await page.getByRole("tab", { name: "Glance", exact: true }).tap();
  const blocked = page.locator('.pg-summary button[data-state="blocked"]');
  await blocked.press("Enter");
  await expect(blocked).toBeFocused();
  const ask = page.locator('.ini-glance .ini-ask');
  await ask.focus();
  await expect(ask).toBeFocused();
  await emit({ ...state, cards: [], tree: [keep], rev: 2 });
  await expect(ask).toHaveText("Request changed");
  await expect(ask).toHaveAttribute("aria-disabled", "true");
  await expect(ask).toBeFocused();
  await expect(blocked).toHaveText("0 blocked");
  await expect(page.locator(".pg-requests h3")).toContainText("0 due");
  await expect(page.locator(".pg-scopes [role=\"group\"] button")).toHaveText(["Current work 1", "All groups 1"]);
  await page.getByRole("button", { name: "Show updates", exact: true }).click();
  await expect(ask).toHaveCount(0);
  await expect(blocked).toHaveCount(0);
});

test("individual stale reads recover, then closing the last moving group preserves the focused status", async ({ page, isMobile }) => {
  const running = { thread: "run", label: "tools#1", repo: "acme/tools", issue: "acme/tools#1", status: "running", done: false };
  const idle = { ...running, thread: "idle", label: "widgets#2", repo: "acme/widgets", issue: "acme/widgets#2", status: "idle" };
  const worker = { thread: "worker", label: "Checks", status: "running", done: false };
  const statusStale = { since: new Date().toISOString(), error: "read failed" };
  const state = { ...boardState(), tree: [{ ...running, statusStale, workers: [{ ...worker, statusStale }] }, idle] };
  await serveBoard(page, state, new FakeLayouts("glance"));
  const emit = await liveStream(page, state);
  await page.goto("./");
  if (isMobile) await page.getByRole("tab", { name: "Glance", exact: true }).tap();
  const hero = page.locator(".pg-hero");
  await expect(hero).toContainText(/Status unconfirmed/i);
  await expect(hero.locator(".pg-summary button")).toHaveText(["2 waiting"]);
  await expect(hero.locator(".pg-activity")).toContainText("0 workers running");
  await emit({ ...state, tree: [{ ...running, workers: [worker] }, idle], rev: 2 });
  const moving = hero.locator('.pg-summary button[data-state="moving"]');
  await expect(moving).toHaveText("1 moving");
  await expect(hero).not.toContainText(/Status unconfirmed/i);
  await expect(hero.locator(".pg-activity")).toContainText("1 worker running");
  await moving.press("Enter");
  await expect(moving).toHaveAttribute("aria-pressed", "true");
  await expect(moving).toBeFocused();
  await emit({ ...state, tree: [idle], rev: 3 });
  const refresh = hero.getByRole("button", { name: "Show updates" });
  await expect(refresh).toBeVisible();
  await expect(moving).toHaveText("0 moving");
  await expect(moving).toHaveAttribute("aria-disabled", "true");
  await expect(hero.locator(".pg-scopes [role=\"group\"] button")).toHaveText(["Current work 1", "All groups 1"]);
  await expect(moving).toBeFocused();
  await expect(moving).toHaveAttribute("aria-pressed", "true");
  await expect(hero).toContainText("No longer listed");
  await refresh.click();
  await expect(moving).toHaveCount(0);
  await expect(hero.locator(".pg-summary button")).toHaveText(["1 waiting"]);
  await expect(hero).toBeFocused();
});

test.describe("phone dashboard", () => {
  test.skip(({ isMobile }) => !isMobile, "Phone layout");

  async function openBlockedInitiative(page: Page, scenario: "dependency" | "external" | "track" = "dependency") {
    await page.clock.install();
    const external = scenario === "external";
    const track = scenario === "track";
    const board = { ...boardState(), flow: true, tree: [] };
    const flow = loadFlow();
    const base = flow.initiatives[0]!;
    const id = "acme/widgets#2";
    const waiting = {
      ...base, name: "Mobile launch", repo: "acme/widgets", runId: null, ticketThreads: ["active"],
      ...(track ? { id: "track:mobile-launch", kind: "track", epicId: null } : { id: "epic:acme/widgets#1", kind: "epic", epicId: "acme/widgets#1" }),
      progress: { ...base.progress, done: track ? 0 : 1, total: track ? null : 2, ready: 0, graphReady: [], graphDone: track ? [] : ["acme/widgets#3"], waiting: 1, graphWaiting: [id] },
    };
    const node = {
      id, label: "widgets#2", title: "Ship mobile", number: 2, repo: waiting.repo, url: "https://github.com/acme/widgets/issues/2",
      state: "open", tracked: true, labels: external ? ["blocked: external"] : [], priority: null, milestone: null, track: track ? "mobile-launch" : "", trackBy: "", parent: waiting.epicId,
      subIssues: [], moreSubIssues: false, blockedBy: external ? [] : ["acme/widgets#9"], moreBlockers: false, unlocks: [], flowList: track ? "blocked" : null,
      ready: false, external, ticket: null, warnings: [], initiativeId: waiting.id,
    };
    const settled = Array.from({ length: 5 }, (_, i) => ({
      ...waiting, id: "run-" + i, name: i ? "Release " + i : "Offered root", kind: "lane_run", runId: "run-" + i, epicId: null, ticketThreads: [],
      progress: { ...waiting.progress, total: 1, done: 1, waiting: 0, graphWaiting: [], graphDone: ["acme/widgets#" + (20 + i)] },
      completed: i ? true : undefined, health: { state: i ? "done" : "needs_you", reason: "" },
    }));
    await serveBoard(page, board);
    const emit = await liveStream(page, board);
    await page.route(/\/api\/flow$/, route => route.fulfill({ json: {
      ...flow, queue: [], initiatives: [waiting, ...settled], graph: { ...flow.graph, nodes: [node] },
    } }));
    await page.goto("./");
    await page.getByRole("tab", { name: "Glance", exact: true }).tap();
    await expect(page.locator(".pg-summary")).toContainText("1 blocked");
    const hero = page.locator(".pg-hero");
    const mobile = hero.getByRole("button", { name: /Mobile launch/ });
    const startSibling = async () => {
      await emit({ ...board, rev: 2, tree: [{ thread: "active", label: "widgets#8", issue: "acme/widgets#8", repo: waiting.repo, status: "running", done: false }] });
      await page.clock.fastForward(7000);
      await expect(page.locator("tr[data-init]").filter({ hasText: waiting.name })).toContainText("1/3");
    };
    return { hero, mobile, startSibling };
  }

  for (const status of ["blocked", "blocked: external"]) {
    test(`the ${status} filter finds an unqueued child with and without an active sibling`, async ({ page }) => {
      const { mobile, startSibling } = await openBlockedInitiative(page, status === "blocked" ? "dependency" : "external");
      await page.getByRole("button", { name: /Glance, board views/ }).tap();
      await searchBox(page);
      await page.getByRole("button", { name: "Status filter", exact: true }).tap();
      await page.getByRole("checkbox", { name: status, exact: true }).check();
      await expect(page.locator("tr[data-init]")).toHaveCount(1);
      await expect(mobile).toContainText("Blocked");
      await expect(page.getByText(/Nothing on the board matches/)).toHaveCount(0);
      await startSibling();
      await expect(page.locator(".pg-summary")).toContainText("1 blocked");
    });
  }

  test("a track without tickets counts open issues in the overview and the list", async ({ page }) => {
    const { mobile } = await openBlockedInitiative(page, "track");
    const label = "1 issue open with no ticket yet, done and total unknown";
    await expect(mobile.locator(".pg-progress")).toHaveAttribute("title", label);
    const progress = page.locator("tr[data-init]").filter({ hasText: "Mobile launch" }).locator(".ini-g-done");
    await expect(progress).toHaveAttribute("title", label);
    await expect(progress.locator(".sr")).toHaveText(label);
    await expect(page.locator("tr[data-init]").filter({ hasText: "Mobile launch" })).toHaveCount(1);
    await expect(page.getByRole("button", { name: /All groups 6/ })).toBeVisible();
  });

  const repo = "acme/widgets";
  const first = { thread: "t1", label: "widgets#2", title: "Searchable sibling", issue: repo + "#2", repo, status: "running", done: false };
  const sibling = { ...first, thread: "t2", label: "widgets#3", title: "Second ticket", issue: repo + "#3" };
  const ask = { ...gateCards(1, 1)[0]!, ticket: sibling.thread, label: sibling.label };

  async function openLiveInitiative(page: Page, tree: typeof first[], cards: unknown[] = [], waiting = false) {
    await page.clock.install();
    const board = { ...boardState(cards), flow: true, tree };
    const flow = loadFlow();
    const base = flow.initiatives[0]!;
    const initiative = {
      ...base, name: "Mobile launch", id: "epic:acme/widgets#1", kind: "epic", repo, epicId: repo + "#1", runId: null,
      ticketThreads: tree.map(t => t.thread), health: { state: waiting ? "blocked_on_operator" : "advancing", reason: "" },
      progress: {
        ...base.progress, total: tree.length + Number(waiting), done: 0, ready: 0, graphReady: [], graphDone: [],
        failed: tree.filter(t => t.status === "failed").length, running: tree.filter(t => t.status === "running").length,
        blocked: Number(waiting), waiting: Number(waiting), graphWaiting: waiting ? [repo + "#4"] : [],
      },
    };
    await serveBoard(page, board);
    const emit = await liveStream(page, board);
    await page.route(/\/api\/flow$/, route => route.fulfill({ json: { ...flow, queue: [], initiatives: [initiative] } }));
    await page.goto("./");
    await page.getByRole("tab", { name: "Glance", exact: true }).tap();
    const mobile = page.locator(".pg-work").filter({ hasText: "Mobile launch" });
    const update = async (next: Partial<typeof board>) => {
      await emit({ ...board, rev: 2, ...next });
      await page.clock.fastForward(7000);
    };
    const checkStatus = async (status: string) => {
      await expect(mobile).toContainText(status);
      await expect(page.locator(".pg-hero")).toContainText(status === "Blocked" ? "1 blocked" : "No blocks");
      await expect(page.locator(".ini-g-health")).toContainText(status);
      await mobile.tap();
      await expect(page.getByRole("dialog").locator(".insp-zhead")).toContainText(status);
    };
    return { mobile, update, checkStatus };
  }

  for (const change of ["failure", "recovery"]) {
    test(`Glance and the inspector agree on a live ticket ${change} before the flow refresh`, async ({ page }) => {
      const failed = change === "failure";
      const failure = { ...sibling, status: "failed" };
      const { mobile, update, checkStatus } = await openLiveInitiative(page, [first, failed ? sibling : failure]);
      await expect(mobile).toContainText(failed ? "Advancing" : "Blocked");
      await update({ tree: [first, failed ? failure : sibling] });
      await checkStatus(failed ? "Blocked" : "Advancing");
    });
  }

  test("closing the last blocked ticket clears stale health before the flow refresh", async ({ page }) => {
    const { mobile, update, checkStatus } = await openLiveInitiative(page, [{ ...sibling, status: "idle" }], [ask], true);
    await expect(mobile).toContainText("Blocked");
    await update({ tree: [{ ...sibling, status: "done", done: true }], cards: [] });
    await checkStatus("Waiting");
  });

  test("a filtered initiative reflects a recovered escalation in both views", async ({ page }) => {
    const escalation = { thread: sibling.thread, reason: "failed", recovered: false, idleSince: ask.at, nudges: 1 };
    const card = { ...ask, kind: "escalate", escalation };
    const { mobile, update, checkStatus } = await openLiveInitiative(page, [first, sibling], [card]);
    await expect(mobile).toContainText("Blocked");
    await page.getByRole("button", { name: /Glance, board views/ }).tap();
    await (await searchBox(page)).fill(first.title);
    await expect(mobile).toContainText("Blocked");
    await update({ cards: [{ ...card, escalation: { ...escalation, recovered: true } }] });
    await checkStatus("Advancing");
  });

  test("search hides an unmatched decision link but preserves the initiative status", async ({ page }) => {
    const { mobile, checkStatus } = await openLiveInitiative(page, [first, sibling], [{ ...ask, kind: "gate" }]);
    await expect(mobile).toContainText("Needs you");
    await page.getByRole("button", { name: /Glance, board views/ }).tap();
    await (await searchBox(page)).fill(first.title);
    await expect(page.locator("tr[data-init] .ini-ask")).toHaveCount(0);
    await checkStatus("Needs you");
  });

  for (const stage of ["before", "after"]) {
    test(`inspector agrees with the blocked initiative ${stage} a sibling starts`, async ({ page }) => {
      const { mobile, startSibling } = await openBlockedInitiative(page);
      if (stage === "after") await startSibling();
      await expect(mobile).toContainText("Blocked");
      await mobile.tap();
      const dialog = page.getByRole("dialog");
      await expect(dialog).toContainText("Waiting on dependencies");
      await expect(dialog.locator(".insp-zhead")).toContainText("Blocked");
      await dialog.getByRole("button", { name: /Inspect .*Ship mobile/ }).tap();
      const back = dialog.getByRole("navigation", { name: "Breadcrumb" }).getByRole("button", { name: "Mobile launch" });
      await expect(back).toBeVisible();
      await back.tap();
      await expect(dialog.locator(".insp-zhead")).toContainText("Blocked");
    });
  }

  test("shows graph blockers, unfinished roots and all completed initiatives without tickets", async ({ page }) => {
    const { hero, mobile, startSibling } = await openBlockedInitiative(page);
    await expect(hero.getByText("Offered root").locator("..")).not.toContainText("Needs you");
    await mobile.tap();
    await expect(page.getByRole("dialog")).toContainText("Waiting on dependencies");
    await page.goBack();
    await expect(mobile).toBeFocused();
    await page.getByRole("button", { name: "Initiative details" }).tap();
    await expect(page.locator("tr[data-init]")).toHaveCount(6);
    await expect(page.locator("tr[data-init]").filter({ hasText: "Release 4" })).toContainText("Completed");
    await page.getByRole("button", { name: /Glance, board views/ }).tap();
    const search = await searchBox(page);
    await search.fill("Release 4");
    await expect(hero).toContainText("Release 4");
    await expect(page.getByText(/Nothing on the board matches/)).toHaveCount(0);
    await expect(page.locator("tr[data-init]")).toHaveCount(1);
    await expect(page.locator(".pg-hero")).toContainText("No blocks");
    await search.fill("Ship mobile");
    await expect(mobile).toBeVisible();
    await startSibling();
    await expect(mobile).toBeVisible();
    await search.fill("");
    await expect(page.locator(".pg-summary")).toContainText("1 blocked");
    await expect(page.locator("tr[data-init]")).toHaveCount(6);
  });

  test("names the merge action for a bare instruction with or without a title", async ({ page }) => {
    const cards = gateCards(2).map((c, i) => ({
      ...c, label: i ? "widgets#12: Improve caching" : "widgets#10", repo: "acme/widgets",
      prUrl: "https://github.com/acme/widgets/pull/" + (81 + i), text: `Reply "merge" to merge PR #${81 + i} at d4db97c.`, options: ["merge", "hold"],
    }));
    const board = boardState(cards);
    await serveBoard(page, board);
    await liveStream(page, board);
    await page.goto("./");
    await page.getByRole("tab", { name: "Glance", exact: true }).tap();
    await expect(page.locator(".pg-question strong")).toHaveText(cards.map(card => card.text));
    await expect(page.locator(".pg-question .pg-meta b")).toHaveText([/acme\/widgets#81/, /acme\/widgets#82/]);
    await expect(page.locator(".nc-hold")).not.toContainText("Merge PR");
  });

  test("holds new interval evidence and keeps focus on an expired link", async ({ page }) => {
    await page.clock.install();
    const { state, emit } = await openBoard(page, { ...scenes[0]!, events: [[59.9, "start", 0, "Aging start"]] });
    const chart = page.locator(".pg-timeline");
    await chart.press("End");
    const h = state.history;
    const old = h.events[0]!;
    const observedAt = new Date().toISOString();
    const event = { ...old, id: "held", observedAt, tickets: [{ ...old.tickets[0]!, label: "New start" }] };
    await emit({ ...state, rev: 2, history: { ...h, asOf: observedAt, events: [event, old], starts: { total: 2, shown: 2 } } });
    const pending = page.getByRole("button", { name: "Show 1 new in Last hour" });
    await expect(pending).toBeVisible();
    await expect(chart.getByRole("status")).toContainText("0 merged · 0 started");
    await chart.press("Enter");
    await expect(page.getByText("No listed changes in this interval.")).toBeVisible();
    await chart.press("Escape");
    const link = page.locator(".pg-recent a").first();
    await link.focus();
    await page.clock.fastForward(10_000);
    await expect(page.locator("[data-move][data-gone]")).toContainText("no longer in the last hour");
    await expect(link).toBeFocused();
    await pending.press("Enter");
    await expect(page.locator(".mv-row").first()).toContainText("New start");
  });

  test("keeps an expired link focused inside the selected interval", async ({ page }) => {
    await page.clock.install();
    await openBoard(page, { ...scenes[0]!, events: [[3, "start", 0, "Recent"], [59.9, "start", 0, "Oldest"]] });
    const chart = page.locator(".pg-timeline");
    await chart.press("Home");
    await chart.press("Enter");
    const oldest = page.getByRole("link", { name: /Oldest/ });
    await oldest.focus();
    await page.clock.fastForward(10_000);
    await expect(oldest).toBeFocused();
    await expect(page.locator("[data-move][data-gone]")).toContainText("no longer in the last hour");
    await expect(page.locator(".pg-interval")).toContainText("0 merged · 0 started");
  });

  test("labels a held selection with its original clock times as the hour advances", async ({ page }) => {
    await page.clock.install({ time: Date.now() - 10_000 });
    const { state } = await openBoard(page, { ...scenes[0]!, events: [[1, "start", 0, "Earlier start"]] });
    const chart = page.locator(".pg-timeline");
    await chart.press("End");
    await chart.press("Enter");
    await expect(page.locator(".pg-interval h3")).toHaveText("Last 2 minutes");
    const { start, end } = await page.evaluate(from => {
      const time = (min: number) => new Date(Date.parse(from) + min * 60_000).toTimeString().slice(0, 5);
      return { start: time(58), end: time(60) };
    }, state.history.from);
    await page.clock.fastForward(180_000);
    await expect(page.locator(".pg-interval h3")).toHaveText(`${start} to ${end}`);
    await expect(chart.locator(".pg-scale")).toContainText(end);
    await chart.press("End");
    await expect(chart.getByRole("status")).toContainText(`${start} to ${end}`);
    await expect(page.getByRole("link", { name: /Earlier start/ })).toBeVisible();
  });

  test("keeps focus in the held row when its only thread link disappears", async ({ page }) => {
    const { state, emit } = await openBoard(page, { ...scenes[0]!, events: [[5, "start", 0, "Thread-only start"]] });
    const event = state.history.events[0]!;
    const ticket = { ...event.tickets[0]!, issue: null };
    const href = "https://example.org/thread/past-0";
    const asOf = new Date(Date.now() + 1000).toISOString();
    await emit({ ...state, rev: 2, tree: [...state.tree, { ...ticket, link: href, status: "running" }],
      history: { ...state.history, asOf, events: [{ ...event, tickets: [ticket] }] } });
    const row = page.locator(".pg-recent");
    const link = row.getByRole("link");
    await expect(link).toHaveAttribute("href", href);
    await link.focus();
    await emit({ ...state, rev: 3, history: { ...state.history, asOf: new Date(Date.now() + 2000).toISOString(), events: [], starts: { total: 0, shown: 0 } } });
    await expect(row).toContainText("no longer listed");
    await expect(link).toHaveCount(0);
    await expect(row).toBeFocused();
  });

  test("keeps keyboard focus at both ends of the timeline", async ({ page }) => {
    await openBoard(page, scenes[0]!);
    const chart = page.locator(".pg-timeline");
    for (const [edge, step, name] of [["Home", "ArrowRight", "Previous interval"], ["End", "ArrowLeft", "Next interval"]] as const) {
      await chart.press(edge);
      await chart.press(step);
      await chart.press("Enter");
      const button = page.getByRole("button", { name });
      await button.press("Enter");
      await expect(button).toBeDisabled();
      await expect(button).toBeFocused();
      await page.keyboard.press("Enter");
      await expect(button).toBeFocused();
    }
  });

  test("changes timeline intervals without pointer coordinates or arrow keys", async ({ page }) => {
    await openBoard(page, { ...scenes[0]!, events: [[3, "start", 0, "Older start"]] });
    const last = page.getByRole("region", { name: "Last hour" });
    const announcement = last.locator('[aria-live="polite"]');
    await expect(announcement).toHaveText("Latest");
    const initial = await announcement.elementHandle();
    await last.locator(".pg-timeline").evaluate((button: HTMLButtonElement) => button.click());
    expect(await initial.textContent()).toContain("Last 2 minutes");
    await expect(announcement).toContainText("0 merged · 0 started");
    await last.getByRole("button", { name: "Previous interval" }).tap();
    expect(await initial.textContent()).toContain("0 merged · 1 started");
    await expect(last.getByRole("heading")).toHaveText("4 to 2 min ago");
    await expect(last.getByText("Older start")).toBeVisible();
    await last.getByRole("button", { name: "Next interval" }).tap();
    await expect(last.getByRole("heading")).toHaveText("Last 2 minutes");
    await expect(last.getByRole("button", { name: "Next interval" })).toBeDisabled();
  });

  test("scrubs intervals, opens evidence and returns to the latest changes", async ({ page }, info) => {
    const violations = await watchCsp(page);
    await setPrefs(page, "light", "dispatch");
    await openBoard(page, scenes[0]!);
    const chart = page.getByRole("button", { name: /Inspect two-minute intervals/ });
    const last = page.getByRole("region", { name: "Last hour" });
    const changes = last.locator("[data-move]");
    await expect(changes).toHaveCount(3);
    await expect(changes.first().getByRole("link")).toHaveAttribute("href", "https://github.com/acme/widgets/pull/50");
    await expect(changes.nth(1).getByRole("link")).toHaveAttribute("href", "https://github.com/acme/widgets/issues/51");
    await page.screenshot({ path: info.outputPath("light.png"), scale: "css" });
    await chart.press("Home");
    await expect(chart.getByRole("status")).toContainText("60 to 58 min ago");
    await chart.press("End");
    await chart.press("ArrowLeft");
    await expect(chart.getByRole("status")).toContainText("4 to 2 min ago");
    await page.screenshot({ path: info.outputPath("scrub.png"), scale: "css" });
    await chart.press("Enter");
    await expect(last.getByRole("heading")).toHaveText("4 to 2 min ago");
    await expect(last.getByText("Test offline edits")).toBeVisible();
    await chart.press("Escape");
    await expect(last.getByRole("heading")).toHaveText("Latest");
    await chart.tap({ position: { x: 3, y: 18 } });
    await expect(last.getByRole("heading")).toHaveText("60 to 58 min ago");
    await last.getByRole("button", { name: "See all" }).tap();
    await expect(changes).toHaveCount(scenes[0]!.events!.length);
    await last.getByRole("button", { name: "Show less" }).tap();
    await expect(changes).toHaveCount(3);
    expect(await violations()).toEqual([]);
  });

  test("keeps the active task beside its decision and counts that initiative once", async ({ page }) => {
    await openBoard(page, scenes[0]!);
    const hero = page.locator(".pg-hero");
    await expect(hero.locator(".pg-summary button")).toHaveText(["1 moving", "1 blocked", "1 needs you"]);
    await expect(hero.locator(".pg-work").filter({ hasText: "Mobile launch" })).toContainText("Testing the new onboarding flow");
    await expect(hero.locator(".pg-question").filter({ hasText: "Mobile launch" })).toContainText("Ship the new onboarding flow?");
    await hero.getByRole("button", { name: "1 needs you" }).tap();
    await expect(hero.locator(".pg-work")).toHaveCount(1);
    await expect(hero.locator(".pg-work")).toContainText("Mobile launch");
    await expect(hero.locator(".pg-question")).toHaveCount(1);
    await hero.getByRole("button", { name: "1 moving" }).tap();
    await expect(hero.locator(".pg-work")).toHaveCount(1);
    await expect(hero.locator(".pg-work")).toContainText("Cloud sync");
    await expect(hero.locator(".pg-question")).toHaveCount(0);
    await expect(hero.locator(".pg-heading")).toBeInViewport();
    await expect(hero.locator(".pg-work")).toBeInViewport();
  });

  test("opens the selected initiative, restores focus and keeps filters reachable", async ({ page }) => {
    await openBoard(page, scenes[0]!);
    const mobile = page.getByRole("button", { name: /^Mobile launch / });
    await mobile.tap();
    await expect(page.getByRole("dialog").getByRole("heading", { level: 2 })).toHaveText("Mobile launch");
    await page.goBack();
    await expect(mobile).toBeFocused();
    await page.getByRole("button", { name: "Initiative details" }).tap();
    await expect(page.getByRole("heading", { name: "All initiatives" })).toBeInViewport();
    const menu = page.getByRole("button", { name: /Glance, board views/ });
    await menu.tap();
    await expect(page.getByRole("tablist", { name: "Board views" })).toBeVisible();
    await (await searchBox(page)).fill("not-found-in-board");
    await expect(page.getByText("No matching initiatives")).toBeVisible();
    await expect(page.locator(".mv-head")).toContainText("changes match the filter");
    await expect(page.locator(".pg-timeline")).toHaveCount(0);
    await menu.tap();
    await expect(page.getByRole("button", { name: /Search and filters/ })).toBeVisible();
  });

  test("keeps the full board one tap away and labels gaps in the available history", async ({ page }, info) => {
    const history = loadHistory(undefined, { status: "partial", gaps: [{ kind: "watcher", since: null }] });
    const board = loadBoard(asksFor(6), undefined, history);
    await serveBoard(page, board);
    await liveStream(page, board);
    await page.route(/\/api\/flow$/, (route) => route.fulfill({ json: loadFlow() }));
    await page.goto("./");
    await page.getByRole("tab", { name: "Glance", exact: true }).tap();
    await expect(page.locator(".pg-request")).toHaveCount(3);
    await expect(page.locator(".pg-hour")).toContainText("Partial");
    await expect(page.locator(".mv-head")).toContainText("partial");
    await expect(page.locator(".mv")).toContainText("Merges have not been fully checked yet");
    await expect(page.locator("[data-jump-card]")).toHaveCount(0);
    await page.screenshot({ path: info.outputPath("loaded.png"), scale: "css" });
    await page.getByRole("button", { name: "Initiative details" }).tap();
    await expect(page.getByRole("heading", { name: "All initiatives" })).toBeFocused();
    expect(await page.locator("tr[data-init]").count()).toBeGreaterThan(3);
    await page.keyboard.press("/");
    await expect(page.getByRole("searchbox", { name: "Search the board" })).toBeFocused();
  });

  test("keeps incomplete totals honest, preserves held evidence and marks stale status", async ({ page }, info) => {
    await page.setViewportSize({ width: 320, height: 640 });
    const { state, emit } = await openBoard(page, scenes[0]!, true);
    await expect(page.locator(".pg-work").first().locator(".pg-progress")).toHaveAttribute("title", /1 ticket open, done and total unknown/);
    await expect(page.locator(".pg-hero")).toContainText("6/10+");
    await expect(page.locator(".pg-work progress")).toHaveCount(1);
    const item = page.locator(".pg-recent a").first();
    await item.focus();
    const h = state.history;
    const event = { ...h.events[1]!, id: "new", observedAt: new Date().toISOString(), tickets: [{ ...h.events[1]!.tickets[0]!, thread: "fresh", label: "New start" }] };
    const history = { ...h, asOf: event.observedAt, events: [event, ...h.events], starts: { total: h.starts.total + 1, shown: h.starts.shown + 1 } };
    await emit({ ...state, rev: 2, history });
    const pending = page.getByRole("button", { name: "Show 1 new in Last hour" });
    await expect(pending).toBeVisible();
    await expect(item).toBeFocused();
    await pending.press("Enter");
    await expect(page.locator(".mv-row").first()).toContainText("New start");
    await page.context().setOffline(true);
    await expect(page.locator(".pg-summary")).toContainText("1 blocked");
    await expect(page.locator(".pg-hero")).toContainText("Last known");
    await expect(page.locator(".mv")).toContainText("offline");
    await page.evaluate(() => {
      document.querySelectorAll<HTMLElement>(".pg-hero *, .nc-hold *, .mv *").forEach((el) => {
        if (el instanceof HTMLElement) el.style.fontSize = "20px";
      });
    });
    await page.locator(".phone-page").evaluate((el) => { el.scrollTop = 0; });
    await page.screenshot({ path: info.outputPath("large-offline.png"), scale: "css" });
    expect(await page.locator(".phone-page").evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
  });
});

async function openBlockedBoard(page: Page, withRequest = false) {
  await page.setViewportSize({ width: 1660, height: 1220 });
  const scene = scenes.find(s => s.name === "Blocked")!;
  const first = scene.projects[0]!;
  const asks = withRequest ? [{ project: 1, age: 15, text: "Release the receipts?", action: "Release" }] : scene.asks;
  await openBoard(page, { ...scene, asks, projects: [
    ...scene.projects, { ...first, name: "Refunds", blocked: "Tax approval" },
    { ...first, name: "History", blocked: "Payout service" },
  ] });
  return page.getByRole("region", { name: "Initiative progress" });
}

test("Glance keeps its headline and status buttons in sight and restores the overview", async ({ page, isMobile }) => {
  test.skip(isMobile);
  const hero = await openBlockedBoard(page);
  const blocked = hero.getByRole("button", { name: "3 blocked" });
  const waiting = hero.getByRole("button", { name: "2 waiting" });
  const names = hero.locator(".pg-work .pg-name");
  await expect(names).toHaveCount(3);
  const original = await names.allTextContents();
  const start = (await hero.locator("h1").boundingBox())!.y;
  await blocked.click();
  await expect(blocked).toHaveAttribute("aria-pressed", "true");
  await expect(hero.locator("h1")).toBeInViewport({ ratio: 1 });
  await expect(blocked).toBeFocused();
  await waiting.click();
  await expect(waiting).toBeFocused();
  await expect(names).toHaveText(["Account sync", "Receipts"]);
  await expect(hero.getByRole("button", { name: "Clear status filter" })).toBeInViewport();
  expect((await hero.locator("h1").boundingBox())!.y).toBe(start);
  await page.keyboard.press("Escape");
  await expect(waiting).toBeFocused();
  await expect(names).toHaveText(original);
  await blocked.press("Enter");
  await expect(blocked).toBeFocused();
  await hero.getByRole("button", { name: "Board details" }).click();
  const issues = page.getByRole("tab", { name: "Issues in progress", exact: true });
  await issues.click();
  const back = page.getByRole("button", { name: "Back to overview" });
  await expect(back).toBeInViewport({ ratio: 1 });
  await back.click();
  await expect(issues).toHaveAttribute("aria-selected", "true");
  await expect(blocked).toHaveAttribute("aria-pressed", "false");
  await expect(hero.locator("h1")).toBeInViewport({ ratio: 1 });
  await expect(names).toHaveText(original);
});

test("a request leaves all three blockers in view and the count stays put when selected", async ({ page, isMobile }) => {
  test.skip(isMobile);
  await pinFonts(page);
  const hero = await openBlockedBoard(page, true);
  const blocked = hero.getByRole("button", { name: "3 blocked" });
  for (const [width, height] of [[1660, 1220], [1024, 768], [740, 800]] as const) {
    await page.setViewportSize({ width, height });
    await expect(hero.locator('.pg-lane[data-state="blocked"] .pg-name')).toHaveText(["History", "Payments", "Refunds"]);
    await expect(hero.locator(".pg-question")).toBeInViewport({ ratio: 1 });
    const before = (await blocked.boundingBox())!;
    await blocked.click();
    await expect(blocked).toHaveAttribute("aria-pressed", "true");
    expect(await blocked.boundingBox()).toMatchObject({ x: before.x, y: before.y });
    await blocked.click();
  }
});

test("returning to the overview keeps automatic scope when the last project completes", async ({ page, isMobile }) => {
  test.skip(isMobile);
  await page.clock.install();
  const scene = scenes.find(s => s.name === "Blocked")!;
  const { state, flow } = snapshot(scene);
  const done = snapshot({ ...scene, projects: scene.projects.map(p => ({ ...p, done: p.total, blocked: undefined })) });
  const emit = await show(page, state, flow);
  const hero = page.locator(".pg-hero");
  await hero.getByRole("button", { name: "Board details" }).click();
  await page.getByRole("button", { name: "Back to overview" }).click();
  await page.mouse.move(2, 2);
  await page.clock.fastForward(7000);
  Object.assign(flow, done.flow);
  await emit({ ...done.state, rev: 2 });
  await page.clock.fastForward(7000);
  await expect(hero.getByRole("button", { name: "Current work 0" })).toBeDisabled();
  await expect(hero.getByRole("button", { name: "All groups 3" })).toHaveAttribute("aria-pressed", "true");
  await expect(hero.locator("h1")).toHaveText("All 3 groups are complete");
});

test("blocked and stalled projects add the ticket without repeating the reason", async ({ page, isMobile }) => {
  test.skip(isMobile);
  const scene = scenes.find(s => s.name === "Blocked")!;
  const { state, flow } = snapshot({ ...scene, asks: [{ project: 0, age: 15, text: "Approve the sandbox", action: "Approve" }] });
  state.cards[0]!.cause = "Test bank  unavailable";
  state.tree[1]!.lastProgressAt = new Date(Date.now() - 8 * 3600000).toISOString();
  await show(page, state, flow);
  const hero = page.locator(".pg-hero");
  for (const [reason, ticket] of [["Test bank unavailable", "widgets#10"], ["No progress in 8h", "widgets#11"]] as const) {
    const project = hero.locator(".pg-work").filter({ hasText: reason });
    await project.click();
    const details = hero.locator(".pg-facts");
    await expect(details).toContainText(ticket);
    await expect(details).not.toContainText(reason);
  }
});

test("dependency details include the project's pending check", async ({ page, isMobile }) => {
  test.skip(isMobile);
  const { state, flow } = snapshot(scenes.find(s => s.name === "Blocked")!);
  const waiting = { ...state.tree[0]!, readyWait: { pr: "acme/widgets#81", head: "abcdef1234567", since: null } };
  await show(page, { ...state, tree: [waiting, ...state.tree.slice(1)] }, flow);
  const hero = page.locator(".pg-hero");
  await hero.locator(".pg-work").filter({ hasText: "Payments" }).click();
  const details = hero.locator(".pg-facts");
  await expect(details).toContainText("Blocked by");
  await expect(details).toContainText("Waiting for PR readiness");
});

test.describe("Glance on a touch desktop", () => {
  test.use({ hasTouch: true });

  test("a line and its count select the same projects in place", async ({ page, isMobile }) => {
    test.skip(isMobile);
    const hero = await openBlockedBoard(page);
    const blocked = hero.getByRole("button", { name: "3 blocked" });
    const start = (await blocked.boundingBox())!.y;
    const path = hero.locator('g[data-state="blocked"] .pg-route').first();
    const point = await path.evaluate((el: SVGPathElement) => {
      const { x, y } = el.getPointAtLength(el.getTotalLength() * .86).matrixTransform(el.getScreenCTM()!);
      return { x, y };
    });
    await page.touchscreen.tap(point.x, point.y);
    await expect(blocked).toBeFocused();
    await expect(blocked).toHaveAttribute("aria-pressed", "true");
    const projects = hero.locator(".pg-work .pg-name");
    await expect(projects).toHaveText(["History", "Payments", "Refunds"]);
    await hero.getByRole("button", { name: "2 waiting" }).tap();
    await expect(projects).toHaveText(["Account sync", "Receipts"]);
    await hero.getByRole("button", { name: "Clear status filter" }).tap();
    await expect(projects).toHaveText(["History", "Payments", "Refunds"]);
    expect((await blocked.boundingBox())!.y).toBe(start);
    await projects.first().tap();
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await expect(hero.getByRole("region", { name: "History details" })).toContainText("Payout service");
    await hero.getByRole("button", { name: "Collapse", exact: true }).tap();
    await expect(hero.locator(".pg-facts")).toHaveCount(0);
  });
});

test("an idle project's details add the ticket without repeating the visible title and task", async ({ page, isMobile }) => {
  test.skip(isMobile);
  const scene = scenes.find(s => s.name === "Blocked")!;
  const idle = { ...scene.projects[1]!, name: "Epic: Reconciliation", work: "Recheck the bank feed" };
  await openBoard(page, { ...scene, projects: [scene.projects[0]!, idle, scene.projects[2]!] });
  const hero = page.locator(".pg-hero");
  await hero.getByRole("button", { name: "2 waiting" }).click();
  const project = hero.locator(".pg-work").filter({ hasText: "Reconciliation" });
  await expect(project).toContainText("Recheck the bank feed");
  await project.click();
  const details = hero.locator(".pg-facts");
  await expect(details).toContainText("widgets#11");
  await expect(details).not.toContainText("Recheck the bank feed");
  await expect(details).not.toContainText("Reconciliation");
});

test("an open project cannot inspect work that left the current list", async ({ page, isMobile }) => {
  test.skip(isMobile);
  const { flow, recovered, closed } = mixedGlance();
  await serveBoard(page, recovered, new FakeLayouts("glance"));
  const emit = await liveStream(page, recovered);
  await page.route(/\/api\/flow$/, route => route.fulfill({ json: flow }));
  await page.goto("./");
  const hero = page.locator(".pg-hero");
  const project = hero.getByRole("button", { name: /Delivery/ });
  await project.click();
  const inspect = hero.getByRole("button", { name: "Open full inspector" });
  await inspect.focus();
  await emit(closed);
  await expect(project).toBeDisabled();
  await expect(inspect).toBeFocused();
  await expect(inspect).toBeDisabled();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(project).toBeFocused();
});

test("Glance explains a project inline and opens the inspector only on request", async ({ page, isMobile }) => {
  test.skip(isMobile);
  const hero = await openBlockedBoard(page);
  await hero.getByRole("button", { name: "3 blocked" }).click();
  const project = hero.locator(".pg-work").filter({ hasText: "Refunds" });
  const y = (await project.boundingBox())!.y;
  await project.click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(project).toHaveAttribute("aria-expanded", "true");
  const region = page.getByRole("region", { name: "Refunds details" });
  await expect(region).toContainText("Tax approval");
  const border = await region.evaluate(el => getComputedStyle(el).borderLeftColor);
  expect((await project.boundingBox())!.y).toBe(y);
  await expect(hero.locator("h1")).toBeInViewport();
  await region.getByRole("button", { name: "Open full inspector" }).click();
  await expect(page.getByRole("dialog").getByRole("heading", { level: 2 })).toHaveText("Refunds");
  await page.keyboard.press("Escape");
  await expect(region.getByRole("button", { name: "Open full inspector" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(region).toHaveCount(0);
  await expect(project).toBeFocused();
  await expect(hero.getByRole("button", { name: "3 blocked" })).toHaveAttribute("aria-pressed", "true");
  await hero.getByRole("button", { name: "Initiative details" }).click();
  const row = page.locator("tr[data-init]").filter({ hasText: "Refunds" });
  await row.locator(".ini-g-name").click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(region).toContainText("Tax approval");
  await expect(region).not.toContainText("Refunds");
  await expect(region).toHaveCSS("border-left-color", border);
  await expect(row).toBeInViewport();
  await page.getByRole("button", { name: "Back to overview" }).click();
  await expect(region).toHaveCount(0);
  await expect(hero.locator("h1")).toBeInViewport();
});

for (const id of ["initiatives", "needs"]) {
  test(`Glance lets the wheel return to the overview over ${id}`, async ({ page, isMobile }) => {
    test.skip(isMobile);
    const hero = await openBlockedBoard(page);
    await hero.getByRole("button", { name: /Board details/ }).click();
    const body = page.locator(`[data-pane="${id}"] .pane-body`);
    await expect(body).toBeInViewport();
    await expect(hero.locator("h1")).not.toBeInViewport();
    await body.hover();
    await page.mouse.wheel(0, -1500);
    await expect(hero.locator("h1")).toBeInViewport({ ratio: 1 });
  });
}
