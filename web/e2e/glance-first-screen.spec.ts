import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { expect, test, type Page } from "@playwright/test";
import { boardState, gateCards, liveStream, pinFonts, searchBox, serveBoard, watchCsp } from "./board";
import { asksFor, loadBoard, loadFlow, loadHistory } from "./load";
import { setPrefs } from "./parity";

interface Scene {
  name: string;
  projects: { name: string; done: number; total: number; running: number; work: string; blocked?: string }[];
  asks: { project: number; age: number; text: string; action: string }[];
  events: [number, "start" | "merge", number, string][] | null;
}

const json = readFileSync(new URL("./glance-boards.json", import.meta.url), "utf8");
const scenes: Scene[] = JSON.parse(json);
const sizes = [[320, 568], [390, 844], [430, 932]] as const;
const running = (s: Scene) => s.projects.reduce((n, p) => n + p.running, 0);

async function openBoard(page: Page, s: Scene, incomplete = false) {
  const ago = (mins: number) => new Date(Date.now() - mins * 60000).toISOString();
  const thread = (i: number) => "th-" + (10 + i);
  const cards = gateCards(s.asks.length).map((c, i) => {
    const q = s.asks[i]!;
    return { ...c, ticket: thread(q.project), label: "widgets#" + (10 + q.project), text: q.text, at: ago(q.age), options: [q.action, "Hold"] };
  });
  const tree = s.projects.map((p, i) => ({
    thread: thread(i), label: "widgets#" + (i + 10), issue: "acme/widgets#" + (i + 10), repo: "acme/widgets",
    title: p.work, lastProgressAt: ago(10), upAt: ago(10), activeSlots: p.running,
    status: p.running ? "running" : p.blocked ? "blocked" : "idle", done: p.done === p.total,
    workers: Array.from({ length: p.running }, (_, j) => ({ thread: "w-" + i + "-" + j, label: p.work, status: "running", done: false, upAt: ago(1) })),
  }));
  const initiatives = s.projects.map((p, i) => ({
    id: "run-" + i, kind: "epic_run", runId: "run-" + i, name: p.name, repo: "acme/widgets", ticketThreads: [thread(i)],
    progress: {
      done: p.done, total: incomplete && i === 0 ? null : p.total, moreSubIssues: incomplete && i === 1, running: p.running, blocked: Number(!!p.blocked), failed: 0, needsYou: s.asks.filter(q => q.project === i).length,
      idle: 0, paused: 0, waiting: 0, ready: 0, skipped: 0, graphWaiting: [], graphReady: [], graphDone: [], graphSkipped: [],
    },
    slots: { used: p.running, activeWork: p.running, activeWorkers: p.running, includesWatcher: false },
    health: { state: p.blocked ? "blocked" : p.running ? "running" : "idle", reason: p.blocked ?? "" },
  }));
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
  const n = running(s);
  const state = {
    ...b, tree, flow: true, history, counts: { ...b.counts, running: n, tickets: tree.length }, maxActiveWork: 12,
    capacity: { ...b.capacity, slotsUsed: n, slotsCap: 12, slotsFree: 12 - n, activeWorkUsed: n, activeWorkCap: 12, activeWorkFree: 12 - n, activeRunningWorkers: n },
  };
  const flow = {
    enabled: true, launch: "auto", maxTickets: 12, maxTicketsTotal: 30, active: n, free: 12 - n, running: [], queue: [], blocked: [], skipped: [], runs: [],
    graph: { nodes: [], edges: [], warnings: [] }, initiatives, syncedAt: ago(1), stale: false,
  };
  const emit = await liveStream(page, state);
  await serveBoard(page, state);
  await page.route(/\/api\/flow$/, r => r.fulfill({ json: flow }));
  await page.goto("./");
  await page.getByRole("tab", { name: "Glance", exact: true }).tap();
  await expect(page.locator(".mv-head")).toBeVisible();
  return { state, emit };
}

async function firstScreen(page: Page) {
  return page.evaluate(() => {
    const words: string[] = [];
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    const range = document.createRange();
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      const el = node.parentElement!;
      if (!el.checkVisibility({ opacityProperty: true, visibilityProperty: true }) || el.closest("script,style,svg")) continue;
      for (const word of (node.textContent ?? "").matchAll(/\S+/g)) {
        range.setStart(node, word.index);
        range.setEnd(node, word.index + word[0].length);
        const r = range.getBoundingClientRect();
        if (!r.width || r.height < 8 || r.left < -1 || r.top < -1 || r.right > innerWidth + 1 || r.bottom > innerHeight + 1) continue;
        let clipped = false;
        for (let a: HTMLElement | null = el; a; a = a.parentElement) {
          const style = getComputedStyle(a);
          const bounds = a.getBoundingClientRect();
          if (style.display !== "contents" && (
            style.clipPath !== "none" || (style.overflowX !== "visible" && (r.left < bounds.left - 1 || r.right > bounds.right + 1)) ||
            (style.overflowY !== "visible" && (r.top < bounds.top - 1 || r.bottom > bounds.bottom + 1))
          )) clipped = true;
        }
        if (clipped) continue;
        const y = (r.top + r.bottom) / 2;
        if ([r.left + r.width * 0.25, r.left + r.width * 0.75].every(x => {
          const hit = document.elementFromPoint(x, y);
          return hit && (el.contains(hit) || (getComputedStyle(el).pointerEvents === "none" && hit.contains(el)));
        })) words.push(word[0]);
      }
    }
    return words.join(" ").replace(/\s*\/\s*/g, "/").toLowerCase();
  });
}

function answers(s: Scene, text: string) {
  const p = s.projects[0]!;
  const blocks = s.projects.filter(x => x.blocked);
  const q = s.asks[0];
  const count = (n: number, noun: string) => new RegExp("\\b" + n + " (?:" + noun + ")\\b").test(text);
  const changes = (kind: string) => s.events?.filter(e => e[1] === kind).length ?? 0;
  return {
    running: count(running(s), "(?:workers? )?running"),
    progress: text.includes(p.name.toLowerCase()) && text.includes(p.done + "/" + p.total),
    blocks: blocks.length ? blocks.every(b => text.includes(b.name.toLowerCase())) && /\bblocked\b/.test(text) : /\b(no|0) (blocks?|blockers?|blocked)\b/.test(text),
    decisions: q ? count(s.asks.length, "due|decisions?|need[s]? you") && text.includes(q.text.toLowerCase()) : /nothing (needs you|due)|no decisions|0 (due|decisions)/.test(text),
    hour: text.includes("last hour") && (s.events === null ? /unknown|unavailable/.test(text)
      : s.events.length ? count(changes("merge"), "(?:prs? )?merged") && count(changes("start"), "(?:tickets? )?started")
      : /no (recorded )?changes|no activity|0 (prs? )?merged.*0 (tickets? )?started/.test(text)),
  };
}

test("five visible answers in Glance", async ({ page, isMobile }, info) => {
  test.skip(!isMobile, "Phone dashboard");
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
      await openBoard(fresh, scene);
      await measure(fresh);
      await fresh.close();
      async function measure(view: Page) {
        await view.evaluate(() => document.fonts.ready);
        await view.waitForTimeout(950);
        const text = await firstScreen(view);
        const result = answers(scene, text);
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

test.describe("phone dashboard", () => {
  test.skip(({ isMobile }) => !isMobile, "Phone layout");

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

  test("opens the selected initiative, restores focus and keeps filters reachable", async ({ page }) => {
    await openBoard(page, scenes[0]!);
    const mobile = page.getByRole("button", { name: /^Mobile launch / });
    await mobile.tap();
    await expect(page.getByRole("dialog").getByRole("heading", { level: 2 })).toHaveText("Mobile launch");
    await page.goBack();
    await expect(mobile).toBeFocused();
    await page.getByRole("button", { name: /View all 3 initiatives/ }).tap();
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
    await expect(page.locator(".pg-legend button")).toHaveCount(3);
    await expect(page.locator(".pg-dial")).toContainText("All");
    await expect(page.locator(".mv-head")).toContainText("partial");
    await expect(page.locator(".mv")).toContainText("Merges have not been fully checked yet");
    await expect(page.locator("[data-jump-card]")).toHaveCount(1);
    await page.screenshot({ path: info.outputPath("loaded.png"), scale: "css" });
    await page.locator(".pg-dial").tap();
    await expect(page.getByRole("heading", { name: "All initiatives" })).toBeFocused();
    expect(await page.locator("tr[data-init]").count()).toBeGreaterThan(3);
    await page.keyboard.press("/");
    await expect(page.getByRole("searchbox", { name: "Search the board" })).toBeFocused();
  });

  test("keeps incomplete totals honest, preserves held evidence and marks stale status", async ({ page }, info) => {
    await page.setViewportSize({ width: 320, height: 640 });
    const { state, emit } = await openBoard(page, scenes[0]!, true);
    await expect(page.locator(".pg-legend")).toContainText("1 open · ?");
    await expect(page.locator(".pg-legend")).toContainText("6/10+");
    await expect(page.locator(".pg-rings")).toContainText("shown");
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
