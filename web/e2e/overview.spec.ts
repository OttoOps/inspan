import { expect, test, type Page } from "@playwright/test";
import { pinFonts, boardState, FakeLayouts, liveStream, openFilters, pane, phoneSection, serveBoard, watchCsp } from "./board";
import { ASKS_BY_COUNT, evidenceBoard } from "./evidence";

let violations: (() => Promise<string[]>) | null = null;

test.beforeEach(async ({ page }) => {
  await pinFonts(page);
});

test.afterEach(async ({}, testInfo) => {
  if (!violations || testInfo.status === "skipped") return;
  const seen = await violations();
  violations = null;
  expect(seen).toEqual([]);
});

const NOW = Date.now();
const ago = (m: number) => new Date(NOW - m * 60000).toISOString();
const VERDICTS = ["ready", "checksFailing", "draft", "open"] as const;

function ticket(i: number) {
  const repo = i < 5 ? "widgets" : "gizmo";
  const n = 12 + i;
  return {
    thread: `th-${n}`,
    label: `${repo}#${n}`,
    issue: `acme/${repo}#${n}`,
    repo: `acme/${repo}`,
    title: `${repo} ticket ${n} with a title long enough to wrap in a narrow slot`,
    status: i % 2 ? "running" : "idle",
    done: false,
    workers: [],
    pr: { url: `https://github.com/acme/${repo}/pull/${80 + i}`, number: 80 + i, state: "open", verdict: VERDICTS[i % 4] },
    upAt: ago(12),
    lastProgressAt: ago(i === 7 ? 2600 : 12),
    activeSlots: 1,
  };
}

function ask(i: number) {
  const n = 12 + i;
  const repo = i < 5 ? "widgets" : "gizmo";
  return {
    repo: `acme/${repo}`,
    project: null,
    id: `c${i}`,
    kind: i % 3 === 2 ? "blocker" : "gate",
    label: `${repo}#${n}`,
    ticket: `th-${n}`,
    link: null,
    text: `Merge https://github.com/acme/${repo}/pull/${80 + i} at d4db97c?\nChecks are green.`,
    handle: `m${i}`,
    options: ["merge", "hold"],
    at: ago(5 + i),
    atLocal: "03:25",
    token: `tok-${i}`,
  };
}

function board(asks: number, degraded = false) {
  const tree = Array.from({ length: 8 }, (_, i) => ticket(i));
  const cards = Array.from({ length: asks }, (_, i) => ask(i));
  const base = boardState(cards);
  return {
    ...base,
    tree,
    counts: { cards: asks, tickets: tree.length, running: 4, settled: 0, newIssues: 0 },
    service: degraded ? { ...base.service, t3: { connected: false, lastError: "connection refused" } } : base.service,
  };
}

async function openLive<S extends object>(page: Page, width: number, height: number, state: S, layouts = new FakeLayouts()) {
  await page.setViewportSize({ width, height });
  violations = await watchCsp(page);
  const emit = await liveStream(page, state);
  await serveBoard(page, state, layouts);
  await page.goto("./");
  await expect(pane(page, "needs")).toBeVisible();
  let rev = 1;
  return (next: S) => emit({ ...next, rev: (rev += 1) });
}

type Clip = { pane: string; what: string; top: number; bottom: number; viewTop: number; viewBottom: number };

async function clipped(page: Page, panes: readonly string[]): Promise<Clip[]> {
  return page.evaluate((ids) => {
    const out: Clip[] = [];
    const within = (id: string, what: string, el: Element, view: DOMRect) => {
      const r = el.getBoundingClientRect();
      if (r.top < view.top - 0.5 || r.bottom > view.bottom + 0.5) out.push({ pane: id, what, top: r.top, bottom: r.bottom, viewTop: view.top, viewBottom: view.bottom });
    };
    for (const id of ids) {
      const body = document.querySelector<HTMLElement>(`[data-pane="${id}"] .pane-body`);
      if (!body) {
        out.push({ pane: id, what: "pane", top: 0, bottom: 0, viewTop: 0, viewBottom: 0 });
        continue;
      }
      const view = body.getBoundingClientRect();
      const visible = (el: HTMLElement) => el.offsetParent !== null;
      const rows = [...body.querySelectorAll<HTMLElement>("[data-fit-row]")].filter(visible);
      const first = rows.find((r) => r.dataset.fitRow !== "head") ?? rows[0] ?? body.querySelector(".all-clear, .nc-none");
      const tiles = [...body.querySelectorAll<HTMLElement>(".nc-list > .nc-item")].filter(visible);
      const top = Math.min(...tiles.map((t) => t.getBoundingClientRect().top));
      const lead = tiles.filter((t) => Math.abs(t.getBoundingClientRect().top - top) < 1);
      if (!first) out.push({ pane: id, what: "no first row", top: 0, bottom: 0, viewTop: view.top, viewBottom: view.bottom });
      else if (id === "needs" && lead.length) for (const t of lead) within(id, `tile ${t.dataset.key}`, t, view);
      else within(id, "first row", first, view);
      if (id !== "needs") continue;
      const shown = tiles.length <= 2 ? tiles : lead;
      for (const t of shown) {
        const target = t.querySelector(".nc-target");
        if (target) within(id, `target of ${t.dataset.key}`, target, view);
      }
    }
    return out;
  }, panes);
}

async function blur(page: Page) {
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await page.mouse.move(0, 0);
}

const DESKTOP: readonly [number, number][] = [
  [1280, 800],
  [1440, 900],
  [1920, 1080],
];
const DOCK = ["needs", "initiatives", "issues", "prs"] as const;

test.describe("the default Overview at desktop sizes", () => {
  test.skip(({ isMobile }) => isMobile, "Glance runs at desktop width");

  for (const [width, height] of [[1024, 768], [1366, 768], ...DESKTOP] as const) {
    test(`opens Glance when nothing is saved and keeps Needs you and the first initiatives in view at ${width} by ${height} for 0 and 1 asks`, async ({ page }) => {
      const layouts = new FakeLayouts(null);
      const emit = await openLive(page, width, height, board(0), layouts);
      await blur(page);
      await expect(page.locator(".bench")).toHaveAttribute("data-preset", "glance");
      await expect(pane(page, "needs").locator(".nc-glance")).toBeVisible();
      for (const name of ["Issues in progress", "PRs in progress"]) await expect(page.getByRole("tab", { name, exact: true })).toBeVisible();
      await expect.poll(() => clipped(page, ["initiatives"])).toEqual([]);
      await emit(board(1));
      await expect(pane(page, "needs").locator("article.nc")).toHaveCount(1);
      await expect(pane(page, "needs").locator("article.nc .nc-target")).toBeInViewport({ ratio: 1 });
      await expect.poll(() => clipped(page, ["initiatives"])).toEqual([]);
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
      expect(layouts.puts).toEqual([]);
    });
  }
});

test.describe("the Stacked Dispatch Overview at desktop sizes", () => {
  test.skip(({ isMobile }) => isMobile, "Stacked Dispatch runs at desktop width");

  for (const [width, height] of DESKTOP) {
    test(`shows every pane's first row and every ask's target at ${width} by ${height} for 0, 1, 2 and 7 asks`, async ({ page }) => {
      const emit = await openLive(page, width, height, board(0));
      await blur(page);
      await expect(pane(page, "needs").locator(".all-clear")).toBeVisible();
      await expect.poll(() => clipped(page, DOCK)).toEqual([]);
      for (const count of [1, 2, 7]) {
        await emit(board(count));
        await expect(pane(page, "needs").locator("article.nc")).toHaveCount(Math.min(count, 4));
        await expect.poll(() => clipped(page, DOCK)).toEqual([]);
      }
    });

    test(`keeps the first rows in view at ${width} by ${height} with T3 down`, async ({ page }) => {
      await openLive(page, width, height, board(2, true));
      await blur(page);
      await expect(pane(page, "initiatives").getByText("T3 is not connected", { exact: false })).toBeVisible();
      await expect.poll(() => clipped(page, DOCK)).toEqual([]);
    });

    test(`keeps the first rows in view at ${width} by ${height} under a search`, async ({ page }) => {
      await openLive(page, width, height, board(7));
      await page.getByRole("searchbox", { name: "Search the board" }).fill("gizmo");
      await expect(pane(page, "needs").locator("article.nc")).toHaveCount(2);
      await blur(page);
      await expect.poll(() => clipped(page, DOCK)).toEqual([]);
      await page.getByRole("searchbox", { name: "Search the board" }).fill("zzzqqq");
      await expect(pane(page, "issues").getByText("No open tickets match the filter.")).toBeVisible();
      await page.getByRole("button", { name: /^Clear filters/ }).click({ trial: true, timeout: 2000 });
      await blur(page);
      await expect.poll(() => clipped(page, DOCK)).toEqual([]);
    });
  }
});

type Painted = { text: string; state: "whole" | "hidden" | "partial"; top: number; bottom: number; shown: number };

async function paintedRows(page: Page, only?: "focused"): Promise<Painted[]> {
  return pane(page, "initiatives").evaluate((root, focused) => {
    const view = root.querySelector<HTMLElement>(".pane-body")?.getBoundingClientRect();
    const all = [...root.querySelectorAll<HTMLElement>("[data-fit-row]")].filter((r) => r.offsetParent !== null && r.dataset.fitRow !== "head");
    const active = document.activeElement?.closest<HTMLElement>("[data-fit-row]");
    const rows = focused ? all.filter((r) => r === active) : all;
    if (!view) return [];
    return rows.map((r) => {
      const { top, bottom, left, right } = r.getBoundingClientRect();
      const x = (Math.max(left, view.left) + Math.min(right, view.right)) / 2;
      let shown = 0;
      let hidden = 0;
      for (let y = Math.floor(top) + 0.5; y < bottom; y += 1) {
        if (y < top) continue;
        const hit = y < view.top || y >= view.bottom ? null : document.elementFromPoint(x, y);
        if (hit && r.contains(hit)) shown += 1;
        else if (!hit || root.contains(hit)) hidden += 1;
      }
      const state = shown === 0 ? "hidden" : hidden <= 1 ? "whole" : "partial";
      return { text: (r.textContent ?? "").trim().slice(0, 40), state, top, bottom, shown };
    });
  }, only);
}

async function initiativesRoom(page: Page) {
  const read = () =>
    pane(page, "initiatives").evaluate((root) => {
      const body = root.querySelector<HTMLElement>(".pane-body")?.getBoundingClientRect();
      const row = root.querySelector<HTMLElement>("[data-fit-row]:not([data-fit-row='head'])")?.getBoundingClientRect();
      return { height: body ? Math.round(body.height) : 0, need: body && row ? Math.ceil(row.bottom - body.top) + 12 : 0 };
    });
  let last = await read();
  for (let same = 0, tries = 0; same < 3 && tries < 30; tries += 1) {
    await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
    const now = await read();
    same = now.height === last.height && now.need === last.need ? same + 1 : 0;
    last = now;
  }
  return last;
}

async function initiativesCut(page: Page) {
  const rows = await paintedRows(page);
  return { cut: rows.some((r) => r.state === "whole") && rows.some((r) => r.state === "hidden"), partial: rows.filter((r) => r.state === "partial") };
}

function overflowingProjects(count: 0 | 2 | 6) {
  const board = evidenceBoard(ASKS_BY_COUNT[count]);
  const stalled = board.tree.find((t) => t.label === "atlas#348")!;
  for (let i = 1; i <= 4; i++) {
    const repo = `acme/library-${i}`;
    board.tree.push({ ...stalled, thread: `library-${i}`, repo, issue: `${repo}#1`, label: `library-${i}#1` });
  }
  board.openTickets = board.counts.tickets = board.capacity.slotsUsed = board.tree.length;
  board.capacity.slotsFree = board.capacity.slotsCap - board.openTickets;
  board.capacity.activeWorkUsed += 4 * stalled.activeSlots;
  board.capacity.activeWorkFree = board.capacity.activeWorkCap - board.capacity.activeWorkUsed;
  return board;
}

test.describe("the Initiatives pane in Stacked Dispatch", () => {
  test.skip(({ isMobile }) => isMobile, "Stacked Dispatch runs at desktop width");

  for (const [width, height] of DESKTOP) {
    for (const count of [0, 2, 6] as const) {
      test(`shows no part of a row past its last whole row at ${width} by ${height} with ${count} asks`, async ({ page }) => {
        const emit = await openLive(page, width, height, evidenceBoard(ASKS_BY_COUNT[count]));
        await blur(page);
        const rows = pane(page, "initiatives").locator(".ini-inv-row");
        await expect(rows).toHaveCount(3);
        await expect.poll(() => initiativesCut(page)).toEqual({ cut: width === 1280 && count > 0, partial: [] });
        await emit(overflowingProjects(count));
        await expect(rows).toHaveCount(7);
        await expect.poll(() => initiativesCut(page)).toEqual({ cut: true, partial: [] });
      });
    }
  }

  test("shows the count below the fold and takes the keyboard to the missing investigation", async ({ page }) => {
    await openLive(page, 1280, 800, evidenceBoard(ASKS_BY_COUNT[2]));
    await blur(page);
    const group = pane(page, "initiatives");
    const more = group.getByRole("button", { name: "Show 1 more investigation", exact: true });
    await expect(more).toBeVisible();
    const rows = group.locator("[data-inv]");
    await expect(rows).toHaveCount(3);
    await expect(rows.last()).not.toBeInViewport();
    await more.focus();
    await page.keyboard.press("Enter");
    await expect(rows.last()).toBeFocused();
    await expect(rows.last()).toBeInViewport({ ratio: 1 });
    await expect(more).toHaveCount(0);
    await page.keyboard.press("Escape");
    await expect(more).toBeVisible();
    await expect(group.getByRole("heading", { name: /Needs investigation/ })).toBeFocused();
    await blur(page);
    await page.setViewportSize({ width: 1440, height: 900 });
    await expect(more).toHaveCount(0);
    await expect(rows.last()).toBeInViewport({ ratio: 1 });
  });

  test("keeps the first row whole when a short window leaves less than its first row", async ({ page }) => {
    await openLive(page, 1280, 480, evidenceBoard(ASKS_BY_COUNT[0]));
    await blur(page);
    await expect(pane(page, "initiatives").locator(".ini-inv-row")).toHaveCount(3);
    let band = false;
    for (let height = 480; height <= 660 && !band; height += 3) {
      await page.setViewportSize({ width: 1280, height });
      const room = await initiativesRoom(page);
      band = room.height < room.need && room.height >= room.need - 12;
    }
    expect(band, "a window leaves Initiatives less than its first row and its bottom padding, but room for the row").toBe(true);
    await expect.poll(async () => (await paintedRows(page))[0]?.state).toBe("whole");
  });

  test("keeps the first row whole when the window shrinks while Initiatives has focus", async ({ page }) => {
    await openLive(page, 1280, 800, evidenceBoard(ASKS_BY_COUNT[0]));
    await blur(page);
    await expect(pane(page, "initiatives").locator(".ini-inv-row")).toHaveCount(3);
    await page.getByRole("link", { name: "Skip to Initiatives" }).focus();
    await page.keyboard.press("Enter");
    await expect.poll(() => paintedRows(page, "focused").then((r) => r.length)).toBe(1);
    const body = pane(page, "initiatives").locator(".pane-body");
    const tall = await body.evaluate((el) => el.getBoundingClientRect().height);
    await page.setViewportSize({ width: 1280, height: 625 });
    await expect.poll(() => body.evaluate((el) => el.getBoundingClientRect().height)).toBeLessThan(tall);
    await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
    expect((await paintedRows(page))[0]?.state).toBe("whole");
  });

  test("shows the whole row that arrow keys move to", async ({ page }) => {
    await openLive(page, 1280, 800, evidenceBoard(ASKS_BY_COUNT[2]));
    await blur(page);
    await expect.poll(() => initiativesCut(page)).toEqual({ cut: true, partial: [] });
    await page.getByRole("link", { name: "Skip to Initiatives" }).focus();
    await page.keyboard.press("Enter");
    const body = pane(page, "initiatives").locator(".pane-body");
    await body.hover();
    await page.mouse.wheel(0, 24);
    await expect.poll(() => body.evaluate((el) => el.scrollTop)).toBe(24);
    await page.keyboard.press("ArrowDown");
    await expect.poll(async () => (await paintedRows(page, "focused")).map((r) => r.state)).toEqual(["whole"]);
  });

  test("scrolls the list from a wheel over its bottom edge", async ({ page }) => {
    await openLive(page, 1280, 800, evidenceBoard(ASKS_BY_COUNT[2]));
    await blur(page);
    await expect.poll(() => initiativesCut(page)).toEqual({ cut: true, partial: [] });
    const body = pane(page, "initiatives").locator(".pane-body");
    const box = await body.boundingBox();
    await page.mouse.move(box!.x + box!.width / 2, box!.y + box!.height - 4);
    await page.mouse.wheel(0, 50);
    await expect.poll(() => body.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
  });
});

test("keeps the first rows in view at 1280 by 800 with a 201-character title", async ({ page, isMobile }) => {
  test.skip(isMobile, "Stacked Dispatch runs at desktop width");
  const state = board(2);
  const title = `${"A title that runs on and on ".repeat(8)}to the end`.slice(0, 201);
  state.tree = state.tree.map((t, i) => (i === 0 ? { ...t, title } : t));
  await openLive(page, 1280, 800, state);
  await expect(pane(page, "prs").getByText(title.slice(0, 20)).first()).toBeVisible();
  await blur(page);
  await expect.poll(() => clipped(page, ["initiatives", "issues", "prs"])).toEqual([]);
  await expect.poll(() => answersOut(page)).toEqual([]);
});

async function answersOut(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const body = document.querySelector('[data-pane="needs"] .pane-body')!.getBoundingClientRect();
    return [...document.querySelectorAll<HTMLElement>('[data-pane="needs"] article.nc :is(.nc-target, .nc-act)')]
      .filter((el) => {
        const r = el.getBoundingClientRect();
        return r.top < body.top - 0.5 || r.bottom > body.bottom + 0.5;
      })
      .map((el) => el.closest<HTMLElement>(".nc-item")?.dataset.key + " " + el.className);
  });
}

test("keeps the first rows in view at 1280 by 800 with an answered follow-up", async ({ page, isMobile }) => {
  test.skip(isMobile, "Stacked Dispatch runs at desktop width");
  const state = board(2);
  const answer = { text: "The canary is still booting.", by: "widgets#12", at: ago(2), atLocal: "03:28" };
  const ask = { id: "a1", text: "Why hold?", at: ago(4), atLocal: "03:26" };
  const withAsk = (a: object) => ({ ...state, cards: state.cards.map((c, i) => (i === 0 ? Object.assign({}, c, { asked: [a] }) : c)) });
  const emit = await openLive(page, 1280, 800, withAsk(ask));
  await expect(pane(page, "needs").getByRole("button", { name: /^1 question asked/ })).toHaveAttribute("aria-expanded", "false");
  await emit(withAsk({ ...ask, answer }));
  await expect(pane(page, "needs").getByText(answer.text)).toBeVisible();
  await blur(page);
  await expect.poll(() => clipped(page, ["initiatives", "issues", "prs"])).toEqual([]);
  for (const answer of ["merge", "hold"]) {
    const buttons = pane(page, "needs").getByRole("button", { name: new RegExp(`^${answer}, reply to`) });
    await expect(buttons).toHaveCount(2);
    for (const b of await buttons.all()) await expect(b).toBeVisible();
  }
  expect(await answersOut(page)).toEqual([]);
});

async function blockedControls(page: Page): Promise<string[]> {
  return page.evaluate(() =>
    [...document.querySelectorAll<HTMLElement>(".fb-ctls .fb-btn, .fb-ctls .fb-q")]
      .filter((el) => el.offsetParent && !el.closest(".fb-pop"))
      .filter((el) => {
        const r = el.getBoundingClientRect();
        const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
        return r.right > window.innerWidth || !hit || !el.contains(hit);
      })
      .map((el) => el.getAttribute("aria-label") ?? el.className),
  );
}

test("keeps every filter control clickable with a long saved context and a search that misses", async ({ page, isMobile }) => {
  test.skip(isMobile, "the phone toolbar wraps by design");
  const long = "acme/a-repository-name-long-enough-to-crowd-the-toolbar";
  const name = "W".repeat(60);
  const state = board(2);
  state.tree = state.tree.map((t, i) => (i === 0 ? { ...t, repo: long, issue: `${long}#12` } : t));
  const contexts = [{ id: "c-long", name, spec: { projects: [long] }, createdAt: "", updatedAt: "" }];
  await openLive(page, 1280, 800, { ...state, contexts } as typeof state);
  await page.getByRole("button", { name: /^Context:/ }).click();
  await page.getByRole("group", { name: "Contexts" }).getByRole("button", { name }).click();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: "Project filter, 1 selected" })).toBeVisible();
  await page.getByRole("searchbox", { name: "Search the board" }).fill("zzzqqq");
  await expect(page.locator(".fb-miss")).toBeVisible();
  for (const width of [1181, 1280]) {
    await page.setViewportSize({ width, height: 800 });
    await expect.poll(() => blockedControls(page), { message: `at ${width} px` }).toEqual([]);
  }
});

test("keeps the filter controls and the context menu inside the viewport with every facet saved in a context", async ({ page, isMobile }) => {
  const long = "acme/a-repository-name-long-enough-to-crowd-the-toolbar";
  const name = "W".repeat(60);
  const state = board(2);
  state.tree = state.tree.map((t, i) => (i === 0 ? { ...t, repo: long, issue: `${long}#12` } : t));
  const contexts = [{ id: "c-all", name, spec: { projects: [long], statuses: ["external"], kinds: ["escalate"] }, createdAt: "", updatedAt: "" }];
  const width = isMobile ? 390 : 1181;
  await openLive(page, width, isMobile ? 844 : 800, { ...state, contexts } as typeof state);
  await openFilters(page);
  const ctx = page.getByRole("button", { name: /^Context:/ });
  await ctx.click();
  await page.getByRole("group", { name: "Contexts" }).getByRole("button", { name }).click();
  if (!isMobile) await page.keyboard.press("Escape");
  await expect(page.getByRole("group", { name: "Contexts" })).toBeHidden();
  await expect(page.getByRole("button", { name: "Card kind filter, 1 selected" })).toBeVisible();
  await page.getByRole("searchbox", { name: "Search the board" }).fill("zzzqqq");
  await expect(page.locator(".fb-miss")).toBeVisible();
  const outside = () =>
    page.evaluate(
      (vw) =>
        [...document.querySelectorAll<HTMLElement>(".fb-ctls .fb-btn, .fb-ctls .fb-q, .fb-ctls .fb-pop:not([hidden])")]
          .filter((el) => el.offsetParent)
          .filter((el) => {
            const r = el.getBoundingClientRect();
            return r.left < -0.5 || r.right > vw + 0.5;
          })
          .map((el) => el.getAttribute("aria-label") ?? el.className),
      width,
    );
  expect(await outside()).toEqual([]);
  await ctx.click();
  await expect(page.getByRole("group", { name: "Contexts" })).toBeVisible();
  expect(await outside()).toEqual([]);
});

test("keeps the toolbar on one line with a long project picked at 1280 by 800", async ({ page, isMobile }) => {
  test.skip(isMobile, "the phone toolbar wraps by design");
  const long = "acme/a-repository-name-long-enough-to-crowd-the-toolbar";
  const state = board(2);
  state.tree = state.tree.map((t, i) => (i === 0 ? { ...t, repo: long, issue: `${long}#12` } : t));
  await openLive(page, 1280, 800, state);
  const bar = page.locator(".tele");
  const before = (await bar.boundingBox())!.height;
  await page.getByRole("button", { name: "Project filter" }).click();
  await page.getByRole("group", { name: "Project filter" }).getByText(long).click();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: "Project filter, 1 selected" })).toBeVisible();
  expect((await bar.boundingBox())!.height).toBe(before);
  const search = page.getByRole("searchbox", { name: "Search the board" });
  await search.fill("zzzqqq");
  await expect(page.locator(".fb-miss")).toBeVisible();
  const middle = async (l: ReturnType<typeof page.locator>) => {
    const r = (await l.boundingBox())!;
    return r.y + r.height / 2;
  };
  expect(Math.abs((await middle(search)) - (await middle(page.getByRole("button", { name: "Project filter, 1 selected" }))))).toBeLessThan(2);
  await search.fill("");
  await blur(page);
  await expect.poll(() => clipped(page, DOCK)).toEqual([]);
});

const ROUTING = {
  mode: "pool",
  pool: "claude",
  strategy: "weighted",
  shareBasis: "picks",
  picks: 12,
  window: "24h",
  error: null,
  runningError: null,
  members: [
    { instanceId: "claude-b", status: "reserve", share: 0.6, reason: "held at its reserve", running: 2 },
    { instanceId: "claude-a", status: "limited", share: 0.4, reason: "limited until 21:00", running: 0, limitedUntilLocal: "21:00 UTC", limitReason: "5h window" },
  ],
};
const FULL = { slotsUsed: 2, slotsCap: 2, slotsFree: 0, activeWorkUsed: 4, activeWorkCap: 4, activeWorkFree: 0, activeRunningWorkers: 13, waitingPersonOpenTickets: 2, waitingPersonLaunchOffers: 3 };

const UNKNOWN = { ...ROUTING, members: [], error: "T3 did not answer" };
const LONG = "acme/a-repository-name-long-enough-to-crowd-the-toolbar";

type Still = { width: number; height: number; picks?: readonly (readonly [string, string, string])[]; hidden?: true; open?: string };
const PROJECT = ["Project", LONG, "a long project"] as const;
const GATE = ["Card kind", "gate", "the gate card kind"] as const;
const STILL: readonly Still[] = [
  ...DESKTOP.slice(0, 2).flatMap(([width, height]) => [{ width, height }, { width, height, picks: [PROJECT] }]),
  { width: 1280, height: 800, picks: [PROJECT, GATE] },
  { width: 1220, height: 800, picks: [PROJECT] },
  { width: 1220, height: 800, picks: [PROJECT], open: "Status" },
  { width: 1240, height: 800, picks: [PROJECT, ["Status", "needs you", "the needs you status"], GATE], hidden: true },
];

async function pick(page: Page, facet: string, value: string) {
  await page.getByRole("button", { name: new RegExp(`^${facet} filter`) }).click();
  await page.getByRole("group", { name: `${facet} filter` }).getByText(value, { exact: true }).click();
  await page.keyboard.press("Escape");
  const picked = page.getByRole("button", { name: `${facet} filter, 1 selected` });
  await expect(picked).toBeVisible();
  await picked.blur();
}

function crowding(page: Page) {
  return page.evaluate(() => {
    const short = [...document.querySelectorAll<HTMLElement>(".tele .fb-facets .fb-lbl")]
      .filter((l) => l.clientWidth + 1 < Math.min(l.scrollWidth, 4 * parseFloat(getComputedStyle(l).fontSize)))
      .map((l) => `${l.textContent}: ${l.clientWidth}px`);
    const boxes = [...document.querySelectorAll(".tele :is(.fb-ctls, .fb-pick, .fb-facets) > *")]
      .filter((el) => el.getClientRects().length && !el.matches(".fb-cue, .fb-pick, .fb-facets"))
      .map((el) => el.getBoundingClientRect());
    const overlap = boxes.some((p, i) => boxes.slice(i + 1).some((q) => p.right > q.left + 0.5 && q.right > p.left + 0.5 && p.bottom > q.top + 0.5 && q.bottom > p.top + 0.5));
    const end = document.querySelector(".tele .t-end")!.getBoundingClientRect();
    const spill = boxes.some((b) => b.left < end.left - 0.5 || b.right > end.right + 0.5);
    return { tight: document.querySelector(".tele")!.hasAttribute("data-tight"), short, overlap, spill };
  });
}

for (const { width, height, picks, hidden, open } of STILL) {
  const workspace = !!picks;
  const how = [
    picks ? `in Workspace with T3 down and ${picks.map((p) => p[2]).join(" and ")} picked` : "",
    hidden ? "and a new decision hidden" : "",
    open ? `with the ${open} menu open` : "",
  ].filter(Boolean).join(" ");
  test(`keeps the dock still under a resting pointer when live status grows at ${width} by ${height} ${how}`.trim(), async ({ page, isMobile }) => {
    test.skip(isMobile, "Stacked Dispatch runs at desktop width");
    let state = board(2, workspace);
    if (workspace) {
      state.tree = state.tree.map((t, i) => (i === 0 ? { ...t, repo: LONG, issue: `${LONG}#12` } : t));
      state.cards = state.cards.map((c) => Object.assign({}, c, { repo: LONG }));
      await page.addInitScript(() => localStorage.setItem("t3board.layout", "workspace"));
    }
    const emit = await openLive(page, width, height, state);
    for (const [facet, value] of picks ?? []) await pick(page, facet, value);
    if (hidden) {
      state = { ...state, cards: [...state.cards, { ...ask(2), repo: LONG }] };
      await emit(state);
      await expect(page.getByRole("button", { name: /hidden by the filter/ })).toBeVisible();
    }
    if (open) {
      await page.getByRole("button", { name: new RegExp(`^${open} filter`) }).click();
      await expect(page.getByRole("group", { name: `${open} filter` })).toBeVisible();
    }
    const dock = pane(page, "needs");
    const answer = dock.getByRole("button", { name: /^merge, reply to/ }).last();
    await expect(answer).toBeVisible();
    const name = await answer.getAttribute("aria-label");
    const at = (await answer.boundingBox())!;
    const x = at.x + at.width / 2;
    const y = at.y + at.height / 2;
    await page.mouse.move(x, y);
    const top = (await dock.boundingBox())!.y;
    const under = () => page.evaluate(([px, py]: readonly [number, number]) => document.elementFromPoint(px, py)?.closest("button")?.getAttribute("aria-label") ?? null, [x, y] as const);
    if (!open) expect(await under()).toBe(name);
    for (const grown of [{ routing: ROUTING }, { routing: UNKNOWN }, { capacity: FULL }, { routing: ROUTING, capacity: FULL }]) {
      await emit({ ...state, ...grown } as typeof state);
      await expect(page.locator(".tele").getByRole("button", { name: /^Capacity/ })).toBeVisible();
      if (grown.routing) await expect(page.getByRole("button", { name: /^Launch routing/ })).toBeVisible();
      if (grown.capacity) await expect(page.locator(".tele .t-wait")).toBeAttached();
      expect((await dock.boundingBox())!.y, JSON.stringify(Object.keys(grown))).toBe(top);
      expect(await crowding(page)).toMatchObject({ short: [], overlap: false, spill: false });
      if (open) {
        const menu = (await page.getByRole("group", { name: `${open} filter` }).boundingBox())!;
        expect(menu.x + menu.width).toBeLessThanOrEqual(width);
      } else expect(await under()).toBe(name);
      await emit(state);
      await expect(page.getByRole("button", { name: /^Launch routing/ })).toHaveCount(0);
    }
  });
}

test("keeps picked filters at 4em or more, wrapping the filter bar if it must, at 1181 by 800", async ({ page, isMobile }) => {
  test.skip(isMobile, "the toolbar folds only above 1180 px");
  let state = board(2, true);
  state.tree = state.tree.map((t, i) => (i === 0 ? { ...t, repo: LONG, issue: `${LONG}#12` } : t));
  state.cards = state.cards.map((c) => Object.assign({}, c, { repo: LONG }));
  await page.addInitScript(() => localStorage.setItem("t3board.layout", "workspace"));
  const emit = await openLive(page, 1181, 800, state);
  for (const [facet, value] of [PROJECT, ["Status", "needs you"], GATE] as const) await pick(page, facet, value);
  state = { ...state, cards: [...state.cards, { ...ask(2), repo: LONG }] };
  await emit(Object.assign({}, state, { routing: ROUTING, capacity: FULL }));
  await expect(page.getByRole("button", { name: /^Launch routing/ })).toBeVisible();
  await expect(page.getByRole("button", { name: /hidden by the filter/ })).toBeVisible();
  await expect.poll(() => crowding(page)).toMatchObject({ short: [], overlap: false, spill: false });
  await expect(page.locator(".tele .t-group")).toHaveAttribute("data-fold", /words/);
  const shown = await page.locator(".tele .t-running").evaluate((el) => {
    const text = [...el.childNodes].filter((n) => n.nodeType === Node.TEXT_NODE).map((n) => n.textContent).join("");
    return { text, width: el.getBoundingClientRect().width, verb: el.querySelector(".t-verb")!.getBoundingClientRect().width };
  });
  expect(shown.text).toContain("workers");
  expect(shown.width).toBeGreaterThan(50);
  expect(shown.verb).toBeLessThanOrEqual(1);
});

test.describe("the Overview on a phone", () => {
  test.skip(({ isMobile }) => !isMobile, "the phone tab bar runs at 390 px");

  const TABS: Record<(typeof DOCK)[number], string> = { needs: "Needs you", initiatives: "Initiatives", issues: "Issues in progress", prs: "PRs in progress" };

  for (const count of [0, 1, 2, 7]) {
    test(`shows each pane's first row and the first ask's target at 390 by 844 with ${count} asks`, async ({ page }) => {
      await openLive(page, 390, 844, board(count, count === 7));
      for (const id of DOCK) {
        await phoneSection(page, new RegExp(`^${TABS[id]}`));
        await expect(page.locator("[role=tabpanel][data-pane]")).toHaveAttribute("data-pane", id);
        const view = await page.evaluate(() => ({ top: 0, bottom: document.querySelector(".phone-bar")!.getBoundingClientRect().top }));
        const rows = await page.evaluate((pid) => {
          const body = document.querySelector<HTMLElement>(`[data-pane="${pid}"]`);
          const visible = [...(body?.querySelectorAll<HTMLElement>("[data-fit-row]") ?? [])].filter((el) => el.offsetParent !== null);
          const first = visible.find((r) => r.dataset.fitRow !== "head") ?? visible[0] ?? body?.querySelector(".all-clear, .nc-none");
          const target = pid === "needs" ? body?.querySelector(".nc-list > .nc-item .nc-target") : null;
          return [first, target].filter((el): el is HTMLElement => !!el).map((el) => el.getBoundingClientRect().toJSON() as DOMRect);
        }, id);
        expect(rows.length).toBeGreaterThan(0);
        for (const r of rows) {
          expect(r.top).toBeGreaterThanOrEqual(view.top - 0.5);
          expect(r.bottom).toBeLessThanOrEqual(view.bottom + 0.5);
        }
      }
    });
  }
});

for (const [width, height] of [...DESKTOP, [390, 844] as const]) {
  for (const theme of ["dark", "light"]) {
    test(`first-screen decisions at ${width} by ${height} in ${theme}`, async ({ page, isMobile }, info) => {
      test.skip(isMobile !== (width === 390));
      await page.addInitScript((mode) => localStorage.setItem("t3board.theme", mode), theme);
      const state = board(7, isMobile);
      await openLive(page, width, height, state);
      await blur(page);
      await expect(pane(page, "needs").locator("article.nc")).toHaveCount(isMobile ? 1 : 4);
      await page.evaluate(() => document.fonts.ready);
      const targets = Array.from({ length: 7 }, (_, i) => ask(i)).map((card) => ({
        id: card.id,
        action: card.kind === "blocker" ? "Blocker" : "Merge",
        target: `PR ${card.repo}#${card.text.match(/pull\/(\d+)/)![1]}`,
      }));
      const hidden = () => pane(page, "needs").evaluate((root, expected) => {
        function readable(el: HTMLElement) {
          const range = document.createRange();
          const text = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
          const words = [];
          for (let node = text.nextNode(); node; node = text.nextNode()) {
            if (!node.textContent?.trim()) continue;
            range.selectNodeContents(node);
            const rects = [...range.getClientRects()];
            if (rects.length && rects.every((r) => [r.left + 1, r.right - 1].every((x) =>
              [r.top + 1, r.bottom - 1].every((y) => el.contains(document.elementFromPoint(x, y))),
            ))) words.push(node.textContent);
          }
          return words.join(" ").replace(/\s+/g, " ");
        }
        const entries = [...root.querySelectorAll<HTMLElement>("article.nc, button[data-jump-card]")].map((el) => {
          const verdict = el.querySelector<HTMLElement>(".nc-jump-kind .dc-verdict");
          return {
            id: el.dataset.card ?? el.dataset.jumpCard,
            text: el.matches("article") ? [...el.querySelectorAll<HTMLElement>(".dc-top, .nc-target")].map(readable).join(" ") : readable(el),
            verdict: verdict ? readable(verdict).trim() : "",
            name: el.querySelector(":scope > .sr")?.textContent ?? "",
          };
        });
        const says = (e: (typeof entries)[number], t: (typeof expected)[number]) =>
          e.text.includes(t.action) || (!!e.verdict && e.text.includes(e.verdict) && e.name.startsWith(`Go to ${t.action} ${t.target}`));
        return expected.filter((t) => !entries.some((e) => e.id === t.id && e.text.includes(t.target) && says(e, t)));
      }, targets);
      await expect.soft.poll(hidden, { timeout: 2500 }).toEqual([]);
      await page.screenshot({ scale: "css", path: info.outputPath("dispatch.png") });
    });
  }
}
