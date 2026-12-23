import { expect, test, type Page } from "@playwright/test";
import { FakeLayouts, liveStream, phoneSection, pinFonts, serveBoard } from "./board";
import { asksFor, INITIATIVES, loadBoard, loadFlow, loadTree } from "./load";

interface Move {
  how: string;
  what: string;
  key: string | null;
  project: string | null;
}

type Preset = "glance" | "stacked-dispatch";

const KEYED = "[data-key], [data-init], [data-group], [data-work], [data-jump-count]";

function flowWithMap() {
  const flow = loadFlow();
  const nodes = INITIATIVES.flatMap((i) =>
    i.threads.map((thread) => {
      const [, repo = "", number = ""] = /^th-(.+)-(\d+)$/.exec(thread) ?? [];
      return {
        id: `acme/${repo}#${number}`, repo: `acme/${repo}`, number: Number(number), label: `${repo}#${number}`, title: `${i.name} ${number}`,
        state: "open", tracked: true, labels: [], track: "", subIssues: [], blockedBy: [], unlocks: [],
        flowList: null, ready: false, external: false, ticket: { thread }, warnings: [], initiativeId: i.id,
      };
    }),
  );
  return { ...flow, graph: { ...flow.graph, nodes } };
}

async function open(page: Page, board: object, preset: Preset, size?: { width: number; height: number }) {
  await pinFonts(page);
  if (size) await page.setViewportSize(size);
  await page.addInitScript(
    (keyed) => {
      const moves: Move[] = [];
      Object.assign(window, { __moves: moves });
      const note = (how: string, el: Element) => {
        const d = (el.closest(keyed) as HTMLElement | null)?.dataset;
        const p = el.closest<HTMLElement>("[data-init], [data-group]")?.dataset;
        moves.push({ how, what: el.getAttribute("class") ?? el.tagName, key: d?.key ?? d?.init ?? d?.group ?? d?.work ?? d?.jumpCount ?? null, project: p?.init ?? p?.group ?? null });
      };
      const animate = Element.prototype.animate;
      Element.prototype.animate = function (...args) {
        note("animate", this);
        return animate.apply(this, args);
      };
      for (const how of ["animationstart", "transitionrun"]) document.addEventListener(how, (e) => note(how, e.target as Element), true);
    },
    KEYED,
  );
  await serveBoard(page, board, new FakeLayouts(preset));
  await page.route(/\/api\/flow$/, (route) => route.fulfill({ status: 200, json: flowWithMap() }));
  const emit = await liveStream(page, board);
  await page.goto(new URL("./#dispatch", test.info().project.use.baseURL).href);
  await expect(page.locator("main")).toBeVisible();
  return emit;
}

const view = (page: Page, name: string) => page.getByRole("tab", { name: new RegExp(`^${name}`) }).first().click();

const settled = (page: Page) =>
  expect
    .poll(async () => {
      const before = await movesOf(page);
      await page.waitForTimeout(700);
      return (await movesOf(page)).length - before.length;
    }, { timeout: 15_000 })
    .toBe(0);

const movesOf = (page: Page) => page.evaluate(() => (window as unknown as { __moves: Move[] }).__moves);
const forget = (page: Page) => page.evaluate(() => void ((window as unknown as { __moves: Move[] }).__moves.length = 0));

const statusOf = (page: Page, rows: string, id: "init" | "group") =>
  page.locator(rows).evaluateAll(
    (els, key) =>
      Object.fromEntries(
        els.map((el) => {
          const words = [...el.querySelectorAll(".mark")].map((m) => m.textContent?.replace(/\s*\d+[hmd]\b.*$/, "").trim() ?? "");
          return [(el.closest<HTMLElement>(`[data-${key}]`)?.dataset[key] ?? "") as string, words[0] ?? ""];
        }),
      ),
    id,
  );

function quietBoard() {
  const tree = loadTree();
  for (const t of tree) {
    if (t.label === "atlas#400") t.workers[0]!.status = "running";
    if (t.label === "jobs#500") t.lastProgressAt = t.upAt = tree[0]!.lastProgressAt;
  }
  return loadBoard([], tree);
}

test("puts progress and capacity beside their tickets and keeps the oldest idle ticket in reach", async ({ page, isMobile }) => {
  test.skip(isMobile, "wide stack");
  await open(page, quietBoard(), "stacked-dispatch", { width: 1440, height: 900 });
  const recap = page.locator(".ini-recap");
  await expect(recap).toContainText("6 advancing");
  await expect(recap).toContainText("2 idle");
  const links = recap.getByRole("button");
  await expect(links.first()).toContainText(/Docs refresh.*jobs#501 · 6h/);
  const groups = page.locator(".ix-group");
  await expect(groups).toHaveCount(8);
  const search = groups.filter({ hasText: "Search reindex" });
  await expect(search.locator(".ix-progress b")).toHaveText("1/6 done");
  await expect(search.locator(".ix-hd")).toHaveAttribute("aria-expanded", "true");
  await expect(search.locator(".ix-row").first()).toContainText("#410 CI failing");
  await expect(groups.filter({ hasText: "Sync engine v2" }).locator(".ix-hd")).toHaveAttribute("aria-expanded", "true");
  const billing = groups.filter({ hasText: "Billing" }).locator(".ix-hd");
  await expect(billing).toHaveAttribute("aria-expanded", "false");
  expect(await billing.locator(".ix-cnt").evaluateAll((els) => els.map((e) => [(e as HTMLElement).dataset.count, e.querySelector(".mark-w, .ix-cnt-idle")?.textContent]))).toEqual([["run", "2 running"], ["idle", "1 idle"]]);
  await expect(page.locator(".pr-row").first()).toContainText(/#410.*CI failing/);
  for (const g of await groups.all()) await expect(g.locator(".ix-hd")).toBeInViewport({ ratio: 1 });
  await links.first().click();
  const drawer = page.getByRole("dialog");
  await expect(drawer).toContainText("Docs refresh");
  await page.keyboard.press("Escape");
  await expect(links.first()).toBeFocused();
  await recap.getByRole("button", { name: "Show all 8 initiatives" }).click();
  await expect(page.locator(".ini-tab tr[data-init]")).toHaveCount(8);
  await expect(page.locator(".ini-tab .ini-go").first()).toBeFocused();
  await page.getByRole("button", { name: "Restore Initiatives" }).click();
  await expect(recap).toBeVisible();
});

test("keeps an idle project in place through arrivals and restores the list when the issue columns disappear", async ({ page, isMobile }) => {
  test.skip(isMobile, "wide stack");
  const emit = await open(page, quietBoard(), "stacked-dispatch", { width: 1440, height: 900 });
  const recap = page.locator(".ini-recap");
  const issues = page.locator("[data-pane=issues]");
  const full = page.locator(".ini-tab tr[data-init]");
  await expect(recap).toBeVisible();
  await issues.getByRole("button", { name: "State", exact: true }).click();
  await expect(full).toHaveCount(8);
  await issues.getByRole("button", { name: "Initiative", exact: true }).click();
  await expect(recap).toBeVisible();
  await page.setViewportSize({ width: 1190, height: 900 });
  await expect(full).toHaveCount(8);
  await page.setViewportSize({ width: 1440, height: 900 });
  await expect(recap).toBeVisible();
  const docs = recap.getByRole("button", { name: /Docs refresh/ });
  await docs.hover();
  const before = await docs.boundingBox();
  await emit({ ...loadBoard(asksFor(6)), rev: 2 });
  await expect(page.locator(".nc[data-card]").first()).toBeAttached();
  await expect(docs).toContainText("Stalled");
  expect(await docs.boundingBox()).toEqual(before);
  await docs.click();
  await expect(page.getByRole("dialog")).toContainText("Docs refresh");
  await page.keyboard.press("Escape");
  await page.mouse.move(0, 0);
  await page.evaluate(() => (document.activeElement as HTMLElement)?.blur());
  await expect(recap).toHaveCount(0);
  await expect(page.locator("[data-pane=initiatives] [data-inv]")).toHaveCount(2);
});

test("a decision link reveals the answers even when arrivals were held below the pointer", async ({ page, isMobile }) => {
  test.skip(isMobile, "desktop stack");
  const emit = await open(page, quietBoard(), "stacked-dispatch", { width: 1440, height: 900 });
  const needs = page.locator("[data-pane=needs]");
  const notice = needs.locator(".all-clear");
  await expect(notice).toBeInViewport({ ratio: 1 });
  const center = (el: Element) => el.getBoundingClientRect().top + el.getBoundingClientRect().height / 2;
  await expect.poll(async () => Math.abs(await notice.evaluate(center) - await needs.locator(".pane-title").evaluate(center))).toBeLessThan(2);
  const link = page.locator(".pr-row").first();
  await link.hover();
  await emit({ ...loadBoard(asksFor(6)), rev: 2 });
  const ask = page.locator(".pr-ask").first();
  await expect(ask).toBeVisible();
  await expect(needs.locator(".nc").first()).toBeAttached();
  expect((await needs.boundingBox())!.height).toBeLessThan(120);
  const id = await ask.getAttribute("data-ask");
  await ask.click();
  const target = needs.locator(`[data-card="${id}"]`);
  await expect(target).toBeFocused();
  const answers = target.locator("button[data-answer]");
  await expect(answers).toHaveCount(2);
  for (const option of await answers.all()) await expect(option).toBeInViewport({ ratio: 1 });
});

test("keeps both investigations and full progress beside their actions", async ({ page, isMobile }) => {
  test.skip(isMobile, "desktop stack");
  await open(page, loadBoard(asksFor(6)), "stacked-dispatch", { width: 1440, height: 900 });
  const rows = page.locator("[data-pane=initiatives] [data-inv]");
  await expect(rows).toHaveCount(2);
  const projects = page.locator("[data-pane=initiatives] [data-init]");
  await expect(projects).toHaveCount(INITIATIVES.length);
  const ids = await projects.evaluateAll(els => els.map(el => el.getAttribute("data-init")));
  expect(ids.sort()).toEqual(INITIATIVES.map(p => p.id).sort());
  for (const project of await projects.all()) await expect(project).toBeInViewport({ ratio: 1 });
  const links = projects.locator("[data-ask]");
  await expect(links).toHaveCount(6);
  for (const link of await links.all()) {
    await expect(link).toBeInViewport({ ratio: 1 });
    expect(await link.evaluate(el => {
      const r = el.getBoundingClientRect();
      return el.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2));
    })).toBe(true);
  }
  for (const row of await rows.all()) {
    const meter = row.locator(".ini-inv-progress .ini-txt");
    await expect(meter).toBeInViewport({ ratio: 1 });
    expect(await meter.evaluate((el) => el.clientWidth >= el.scrollWidth)).toBe(true);
    for (const button of await row.getByRole("button").all()) await expect(button).toBeInViewport({ ratio: 1 });
  }
});

test("opens the correct decision from a project with two waiting tickets", async ({ page, isMobile }) => {
  test.skip(isMobile, "desktop stack");
  await open(page, loadBoard(asksFor(6)), "stacked-dispatch", { width: 1440, height: 900 });
  const sync = page.locator('[data-pane=initiatives] [data-init="run-sync"]');
  const decisions = sync.getByRole("button", { name: /View the decision/ });
  await expect(decisions).toHaveCount(2);
  await expect(sync.locator(".ini-decide")).toBeVisible();
  const label = await sync.locator(".ini-decide").boundingBox();
  const first = await decisions.first().boundingBox();
  expect(first!.x - (label!.x + label!.width)).toBeGreaterThan(6);
  expect(first!.x - (label!.x + label!.width)).toBeLessThan(24);
  await sync.getByRole("button", { name: /decision for ledger#102/ }).click();
  await expect(page.locator('.nc[data-card="c5"]')).toBeFocused();
  await expect(page.locator('.nc[data-card="c5"]')).toContainText("Batch size");
});

test("draws the actual completed fraction, including zero, and no bar for unknown totals", async ({ page, isMobile }) => {
  await open(page, loadBoard(asksFor(6)), "stacked-dispatch", isMobile ? undefined : { width: 1440, height: 2400 });
  if (isMobile) await phoneSection(page, /^Initiatives/);
  const meters = page.locator("[data-pane=initiatives] .ini-prog");
  await expect(meters.first()).toBeVisible();
  await expect(meters.filter({ hasText: "0/5 done" }).first()).toBeVisible();
  await expect(meters.filter({ hasText: "1/6 done" }).first()).toBeVisible();
  await expect(meters.filter({ hasText: "2 open" }).first()).toBeVisible();
  for (const meter of await meters.all()) {
    const label = (await meter.locator("b").textContent())!;
    const parts = /^(\d+)\/(\d+)\+? done$/.exec(label);
    const bar = meter.locator(".ini-bar");
    if (parts && Number(parts[2])) {
      const portion = await bar.evaluate(el => el.firstElementChild!.getBoundingClientRect().width / el.getBoundingClientRect().width);
      expect(portion, label).toBeCloseTo(Number(parts[1]) / Number(parts[2]), 2);
    } else await expect(bar).toHaveCount(0);
  }
});

test("the drawer draws the same fraction as the project and lists the actual work", async ({ page, isMobile }) => {
  test.skip(isMobile, "all projects at once");
  await open(page, loadBoard(asksFor(6)), "stacked-dispatch", { width: 1440, height: 2400 });
  const row = page.locator("[data-pane=initiatives] [data-init]").filter({ hasText: "1/6 done" });
  await expect(row).toHaveCount(1);
  await row.locator(".ini-project, .ini-go").click();
  const meter = page.getByRole("dialog").getByRole("region", { name: "Run progress" });
  await expect(meter).toContainText("1/6 done");
  await expect(meter.getByText(/1 running/)).toBeVisible();
  const portion = await meter.locator(".ini-bar").evaluate(el => el.firstElementChild!.getBoundingClientRect().width / el.getBoundingClientRect().width);
  expect(portion).toBeCloseTo(1 / 6, 2);
});

test("gives each project one status in every view", async ({ page, isMobile }) => {
  test.skip(isMobile, "reads the desktop views side by side");
  const board = loadBoard(asksFor(6));
  await open(page, board, "stacked-dispatch", { width: 1440, height: 2400 });
  const table = page.locator('[data-pane="initiatives"] tr[data-init]');
  await expect(table.first()).toBeVisible();
  const dispatch = await statusOf(page, '[data-pane="initiatives"] [data-init]', "init");
  expect(Object.keys(dispatch).length).toBeGreaterThan(5);
  expect(Object.values(dispatch)).not.toContain("");

  const issues = await statusOf(page, ".ix-group[data-group] .ix-hd:has(.mark)", "group");
  expect.soft(Object.keys(issues).length).toBeGreaterThan(3);
  for (const [id, word] of Object.entries(issues)) if (dispatch[id]) expect.soft(word, `Issues, ${id}`).toBe(dispatch[id]);

  await view(page, "Queue");
  await page.getByRole("group", { name: "Graph zoom level" }).getByRole("button", { name: /^Grouped/ }).click();
  await expect(page.locator(".gzn[data-group]").first()).toBeVisible();
  for (const fold of await page.locator('.gz-quiet-tog[aria-expanded="false"]').all()) await fold.click();
  const queue = await statusOf(page, ".gzn[data-group]", "group");
  expect(Object.keys(queue).filter((id) => dispatch[id]).length).toBeGreaterThan(1);
  for (const [id, word] of Object.entries(queue)) if (dispatch[id]) expect.soft(word, `Queue, ${id}`).toBe(dispatch[id]);

  const own = await page.context().browser()!.newContext();
  const glancePage = await own.newPage();
  await open(glancePage, board, "glance", { width: 1440, height: 1400 });
  await expect(glancePage.locator(".ini-glance tr[data-init]").first()).toBeVisible();
  const glance = await statusOf(glancePage, "tr[data-init]", "init");
  expect(Object.keys(glance).length).toBeGreaterThan(5);
  for (const [id, word] of Object.entries(glance)) expect.soft(word, `Glance, ${id}`).toBe(dispatch[id]);
  await own.close();
});

for (const name of ["Dispatch", "Triage", "Queue", "Activity"]) {
  test(`keeps ${name} still when a refresh changes nothing`, async ({ page }) => {
    const board = loadBoard(asksFor(6));
    const emit = await open(page, board, "stacked-dispatch");
    await view(page, name);
    await page.mouse.move(1, 1);
    await settled(page);
    for (const rev of [2, 3]) {
      await forget(page);
      await emit({ ...board, rev });
      await page.waitForTimeout(700);
      expect(await movesOf(page), `refresh ${rev}`).toEqual([]);
    }
  });
}

test("moves only the project that changed, and the totals it is part of", async ({ page, isMobile }) => {
  test.skip(isMobile, "watches every Dispatch pane at once");
  const tree = loadTree();
  const emit = await open(page, loadBoard(asksFor(1), tree), "stacked-dispatch", { width: 1440, height: 2400 });
  const rows = page.locator('[data-pane="initiatives"] tr[data-init]');
  const changed = page.locator('[data-pane="initiatives"] tr[data-init="run-graph"] .mark').first();
  await expect(changed).toBeVisible();
  await expect(changed).not.toHaveText(/Blocked/);
  await page.mouse.move(1, 1);
  await settled(page);
  const order = () => rows.evaluateAll((els) => els.map((el) => (el as HTMLElement).dataset.init ?? ""));
  const before = await order();
  await forget(page);

  await emit({ ...loadBoard(asksFor(1), tree.map((t) => (t.thread === "th-atlas-602" ? { ...t, status: "stuck" } : t))), rev: 2 });
  await expect(changed).toHaveText(/Blocked/);
  await page.waitForTimeout(900);

  const after = await order();
  expect(after[0]).toBe("run-graph");
  expect(after.filter((id) => id !== "run-graph")).toEqual(before.filter((id) => id !== "run-graph"));
  const moves = await movesOf(page);
  expect(moves.filter((m) => m.project === "run-graph").length).toBeGreaterThan(0);
  expect(moves.filter((m) => m.project !== "run-graph" && !/tick/.test(m.what))).toEqual([]);
});

test("links the same ticket across Dispatch without moving a control, scrolling or replaying a refresh", async ({ page, isMobile }) => {
  test.skip(isMobile, "cross-pane view");
  await page.emulateMedia({ reducedMotion: "no-preference" });
  const board = loadBoard(asksFor(6));
  const emit = await open(page, board, "stacked-dispatch", { width: 1440, height: 900 });
  const request = page.locator('.nc[data-card="c2"]');
  const retry = request.getByRole("button", { name: /^retry/i }).first();
  const marked = page.locator("[data-tracked]");
  const pr = page.locator('.pr-row[data-thread="th-atlas-400"]');
  await expect(retry).toBeVisible();
  await settled(page);
  const frame = await retry.boundingBox();
  await forget(page);
  await retry.hover();
  await expect(marked).toHaveCount(4);
  await expect(page.locator(".ini-inv-row[data-tracked]")).toContainText("Search reindex");
  await expect(page.locator(".ix-row[data-tracked]")).toContainText("atlas#400");
  await expect(page.locator(".pr-row[data-tracked]")).toContainText("#410");
  expect(await retry.boundingBox()).toEqual(frame);
  await expect(retry).not.toBeFocused();
  await expect.poll(async () => (await movesOf(page)).filter((m) => m.how === "animationstart").length).toBeGreaterThan(0);
  await settled(page);
  await forget(page);
  await emit({ ...board, rev: 2 });
  await page.waitForTimeout(400);
  await expect(marked).toHaveCount(4);
  expect(await movesOf(page)).toEqual([]);
  await page.mouse.move(0, 0);
  await expect(marked).toHaveCount(0);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await forget(page);
  const title = pr.locator(".pr-t");
  await title.focus();
  await expect(title).toBeFocused();
  await expect(request).toHaveAttribute("data-tracked", "above");
  await expect(marked).toHaveCount(4);
  await page.waitForTimeout(250);
  expect(await movesOf(page)).toEqual([]);
  await view(page, "Triage");
  await expect(marked).toHaveCount(0);
});

test("leads with cross-project failures and ready decisions and holds their targets during a review", async ({ page, isMobile }) => {
  const board = loadBoard(asksFor(6));
  const emit = await open(page, board, "stacked-dispatch", isMobile ? { width: 390, height: 844 } : { width: 1440, height: 900 });
  if (isMobile) await phoneSection(page, /^PRs/);
  const urgent = page.locator(".pr-row[data-priority]");
  const ids = urgent.locator(".pr-b");
  await expect(ids).toHaveText(["PR #410", "PR #811", "PR #152", "PR #621"]);
  await expect(page.locator(".pr-rest")).toHaveText("13 more PRs by project");
  await expect(page.locator(".pr-list .pr-row")).toHaveCount(17);
  const links = urgent.locator(".pr-ask");
  await expect(links).toHaveText(["Merge?", "Merge?", "Merge early?"]);
  await settled(page);
  const coords: number[] = [];
  for (const link of await links.all()) {
    await expect(link).toBeInViewport({ ratio: 1 });
    const { x, width, height } = (await link.boundingBox())!;
    expect(height).toBeGreaterThanOrEqual(isMobile ? 44 : 24);
    coords.push(x + width);
  }
  expect(Math.max(...coords) - Math.min(...coords)).toBeLessThan(1);
  const check = urgent.filter({ hasText: "PR #621" });
  const link = check.locator(".pr-ask");
  await link.focus();
  const before = (await link.boundingBox())!;
  const tree = loadTree();
  const worker = tree.find((t) => t.thread === "th-atlas-601")!.workers[0]!;
  const failing = tree.find((t) => t.thread === "th-atlas-400")!.workers[0]!.pr!;
  worker.pr = { ...failing, url: worker.pr!.url, number: 621 };
  await emit({ ...board, tree, rev: 2 });
  await expect(check).toContainText(/CI failing/i);
  await expect(link).toBeFocused();
  await expect(ids).toHaveText(["PR #410", "PR #811", "PR #152", "PR #621"]);
  await expect(link).toHaveText("Merge anyway?");
  const after = (await link.boundingBox())!;
  expect(after.x).toBeLessThanOrEqual(before.x);
  expect(after.x + after.width).toBeCloseTo(before.x + before.width, 0);
  expect({ y: after.y, height: after.height }).toEqual({ y: before.y, height: before.height });
  await link.click();
  await expect(page.locator('.nc[data-card="c6"]')).toBeFocused();
  if (isMobile) await phoneSection(page, /^PRs/);
  else await page.mouse.move(0, 0);
  await expect(urgent.nth(1)).toContainText("PR #621");
});

test("a merge request points only at its own PR when two belong to the same ticket", async ({ page, isMobile }) => {
  test.skip(isMobile, "cross-pane view");
  const tree = loadTree();
  const ticket = tree.find((t) => t.thread === "th-ledger-103")!;
  const worker = ticket.workers[0]!;
  ticket.workers.push({ ...worker, thread: "another", pr: { ...worker.pr!, number: 154, url: "https://github.com/acme/ledger/pull/154" } });
  await open(page, loadBoard(asksFor(1), tree), "stacked-dispatch", { width: 1440, height: 1550 });
  const rows = page.locator('.pr-row[data-thread="th-ledger-103"]');
  await expect(rows).toHaveCount(2);
  const decision = page.locator('.nc[data-card="c1"]');
  await expect(decision.locator(".nc-key")).toHaveText("Issue ledger#103");
  await decision.focus();
  await expect(page.locator(".pr-row[data-tracked]")).toHaveCount(1);
  await expect(page.locator(".pr-row[data-tracked]")).toContainText("#152");
  await rows.filter({ hasText: "#154" }).locator(".pr-t").focus();
  await expect(decision).not.toHaveAttribute("data-tracked");
  await expect(page.locator(".ix-row[data-tracked]")).toContainText("ledger#103");
});

test("a tight decision pane keeps both choices when folding one would save no height", async ({ page, isMobile }) => {
  test.skip(!!isMobile, "stacked desktop");
  await open(page, loadBoard(asksFor(6)), "stacked-dispatch", { width: 1000, height: 760 });
  const blocker = page.locator('.nc[data-card="c2"]');
  const gate = page.locator('.nc[data-card="c1"]');
  await expect(blocker.locator(".nc-answer:visible")).toHaveCount(2);
  await expect(gate.locator(".nc-answer:visible")).toHaveCount(2);
  await expect(blocker.locator(".nc-plus")).toBeHidden();
  await expect(gate.locator(".nc-plus")).toBeHidden();
  for (const tile of [blocker, gate]) {
    await expect.poll(() => tile.locator(".nc-answer").evaluateAll((buttons) => {
      const edge = buttons[0]!.closest(".pane-body")!.getBoundingClientRect().bottom;
      const [a, b] = buttons.map((el) => el.getBoundingClientRect());
      return a!.top === b!.top && Math.max(a!.bottom, b!.bottom) <= edge + 1;
    })).toBe(true);
  }
});

test("a phone swaps only the intervening decisions, leaving every answer ready on its own card", async ({ page, isMobile }) => {
  test.skip(!isMobile, "one decision at a time");
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await open(page, loadBoard(asksFor(6)), "stacked-dispatch", { width: 390, height: 844 });
  const jumps = page.locator(".nc-jump");
  const card = page.locator("article.nc");
  await expect(jumps).toHaveCount(5);
  const order = () => jumps.evaluateAll((rows) => rows.map((row) => row.getAttribute("data-jump-card")));
  const before = await order();
  const was = await card.getAttribute("data-card");
  await forget(page);
  await jumps.last().tap();
  await expect(card).toBeFocused();
  await expect(card).toHaveAttribute("data-card", before.at(-1)!);
  expect(await order()).toEqual([was, ...before.slice(0, -1)]);
  const moves = await movesOf(page);
  expect(moves.filter((m) => m.what === "nc-jump" && m.how === "animate")).toHaveLength(5);
  expect(moves.some((m) => m.what.includes("nc-answer") || m.what.includes("nc-act"))).toBe(false);
  const frame = await card.locator(".nc-answer").first().boundingBox();
  await settled(page);
  expect(await card.locator(".nc-answer").first().boundingBox()).toEqual(frame);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await forget(page);
  await jumps.first().tap();
  await expect(card).toBeFocused();
  await expect(card).toHaveAttribute("data-card", was!);
  expect(await order()).toEqual(before);
  await page.waitForTimeout(300);
  expect(await movesOf(page)).toEqual([]);
});

test("keeps the source and Ask first distinct from the answers", async ({ page, isMobile }) => {
  await page.clock.install();
  const c = asksFor(6).find((x) => "id" in x && x.id === "c4")!;
  const issue = "https://github.com/acme/themes/issues/121";
  const state = loadBoard([{
    ...c, kind: "gate", text: 'Decide each open review finding: reply "fix it" or "ship as is", here: ' + issue,
    options: ["fix it", "ship as is"], link: "https://t3.example.test/threads/p/t",
  }]);
  await open(page, state, "stacked-dispatch", isMobile ? { width: 320, height: 640 } : { width: 1440, height: 900 });
  const writes: { url: string; data: unknown }[] = [];
  await page.route(/\/api\/cards\/[^/]+\/(answer|discuss|dismiss)$/, route => {
    const req = route.request();
    writes.push({ url: req.url(), data: req.postDataJSON() });
    return route.fulfill({ status: 200, json: { ok: true, asked: true } });
  });
  const tile = page.locator('.nc[data-card="c4"]');
  const source = tile.getByRole("link", { name: "Open issue acme/themes#121" });
  await expect(source).toHaveAttribute("href", issue);
  await expect(source).toHaveAttribute("rel", "noopener noreferrer");
  const tools = tile.locator(".nc-quick .icon-btn");
  await expect(tools).toHaveCount(4);
  const rects = await tools.evaluateAll(items => items.map(el => el.getBoundingClientRect().toJSON()));
  expect(new Set(rects.map(r => r.top)).size).toBe(1);
  if (isMobile) {
    for (const { width, height } of rects) expect(Math.min(width, height)).toBeGreaterThanOrEqual(44);
    expect((await source.boundingBox())?.height).toBeGreaterThanOrEqual(44);
  }
  const ask = tile.getByRole("button", { name: /^Ask first/ });
  if (isMobile) await ask.tap();
  else await ask.click();
  const box = tile.getByRole("textbox", { name: /^Ask about/ });
  await expect(box).toBeFocused();
  await box.fill("Show me the findings");
  await box.press("Enter");
  await expect(tile.locator(".nc-undo")).toBeVisible();
  expect(writes).toEqual([]);
  await page.clock.runFor(5500);
  await expect.poll(() => writes.length).toBe(1);
  expect(writes[0]?.url).toMatch(/\/api\/cards\/c4\/discuss$/);
  expect(writes[0]?.data).toMatchObject({ text: "Show me the findings", token: "tok-c4" });
});

test("compares both review outcomes in place without changing the answer or undo window", async ({ page, isMobile }) => {
  await page.clock.install();
  const c = asksFor(6).find((x) => "id" in x && x.id === "c4")!;
  const issue = "https://github.com/acme/themes/issues/121";
  const text = 'Decide each open review finding: reply "fix it" or "ship as is", here: ' + issue;
  const question = "Correct both messages before opening the PR?";
  const details = ["use the startup check on both messages and test them before publishing", "publish with misleading advice after a downgrade"];
  const state = loadBoard([{
    ...c, kind: "gate", text, options: ["fix it", "ship as is"], link: "https://t3.example.test/threads/p/t",
    glanceText: `**ACTION NEEDED:** ${text}\n**Decide:** ${question}\n- "fix it": ${details[0]}\n- "ship as is": ${details[1]}\n\n### At a glance\n3 rounds`,
  }]);
  const writes: unknown[] = [];
  await open(page, state, "stacked-dispatch", isMobile ? { width: 320, height: 640 } : { width: 1440, height: 900 });
  await page.route(/\/api\/cards\/c4\/answer$/, (route) => {
    writes.push(route.request().postDataJSON());
    return route.fulfill({ status: 200, json: { ok: true } });
  });
  const tile = page.locator('.nc[data-card="c4"]');
  const head = tile.locator(".nc-title");
  await expect(head).toHaveText(question);
  await expect(tile.getByRole("link", { name: "Open issue acme/themes#121" })).toHaveAttribute("href", issue);
  const buttons = tile.locator("[data-answer]");
  await expect(buttons.locator(".nc-meaning")).toHaveText(details);
  await expect(tile.getByRole("button", { name: /^Ask first/ })).toBeVisible();
  for (const el of [head, buttons.first(), buttons.last()]) {
    await expect(el).toBeInViewport({ ratio: 1 });
    expect(await el.evaluate((e) => e.clientHeight >= e.scrollHeight && e.clientWidth >= e.scrollWidth)).toBe(true);
  }
  const choose = async (i: number) => isMobile ? buttons.nth(i).tap() : buttons.nth(i).click();
  await choose(1);
  await tile.locator(".nc-undo").click();
  await page.clock.runFor(5500);
  expect(writes).toEqual([]);
  await choose(0);
  await expect(tile.locator(".nc-undo")).toBeVisible();
  expect(writes).toEqual([]);
  await page.clock.runFor(5500);
  await expect.poll(() => writes).toEqual([expect.objectContaining({ text: "fix it", token: "tok-c4" })]);
});

test("keeps both effects visible beside their actual replies and sends only the exact answer", async ({ page, isMobile }) => {
  await page.clock.install();
  const c = asksFor(6).find((x) => "id" in x && x.id === "c4")!;
  const state = loadBoard([c]);
  const writes: { url: string; data: unknown }[] = [];
  await open(page, state, "stacked-dispatch", isMobile ? { width: 320, height: 640 } : { width: 1440, height: 900 });
  await page.route(/\/api\/cards\/[^/]+\/answer$/, (route) => {
    const req = route.request();
    writes.push({ url: req.url(), data: req.postDataJSON() });
    return route.fulfill({ status: 200, json: { ok: true } });
  });
  const tile = page.locator('.nc[data-card="c4"]');
  await expect(tile.locator(".nc-q")).toHaveText("Should the console header follow the system theme?");
  const yes = tile.getByRole("button", { name: /^yes, reply/ });
  const no = tile.getByRole("button", { name: /^no, reply/ });
  await expect(yes).toHaveAccessibleDescription("follows it");
  await expect(no).toHaveAccessibleDescription("keeps the saved theme");
  for (const action of [yes, no]) {
    const caption = action.locator(".nc-meaning");
    await expect(caption).toBeInViewport({ ratio: 1 });
    expect(await caption.evaluate((node) => node.scrollWidth <= node.clientWidth && node.scrollHeight <= node.clientHeight)).toBe(true);
  }
  if (isMobile) {
    for (const label of ["Read", "Reply", "Ask first"]) await expect(tile.getByText(label, { exact: true })).toBeVisible();
    await no.tap();
  } else await no.click();
  await expect(tile.locator(".nc-undo")).toBeVisible();
  expect(writes).toEqual([]);
  await page.clock.runFor(5500);
  await expect.poll(() => writes.length).toBe(1);
  expect(writes[0]?.url).toMatch(/\/api\/cards\/c4\/answer$/);
  expect(writes[0]?.data).toMatchObject({ text: "no", token: "tok-c4" });
});
