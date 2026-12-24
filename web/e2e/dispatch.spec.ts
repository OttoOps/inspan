import { expect, test, type Locator, type Page, type Request } from "@playwright/test";
import { boardState, contrast, FakeLayouts, fits, fromMenu, holdStream, liveStream, pane, phoneSection, pickLayout, searchFor, sectionSheet, serveBoard, showEveryDecision, shown, slot, watchCsp } from "./board";

let violations: (() => Promise<string[]>) | null = null;

test.beforeEach(async ({ page }) => {
  violations = await watchCsp(page);
});

test.afterEach(async ({}, testInfo) => {
  if (!violations || testInfo.status === "skipped") return;
  const seen = await violations();
  violations = null;
  expect(seen).toEqual([]);
});

const ago = (m: number) => new Date(Date.now() - m * 60000).toISOString();
const pr = (repo: string, number: number, verdict: string, state = "open") => ({
  url: `https://github.com/acme/${repo}/pull/${number}`,
  number,
  state,
  verdict,
});

function ticket(repo: string, n: number, extra: Record<string, unknown> = {}) {
  return {
    thread: `th-${repo}-${n}`,
    label: `${repo}#${n}`,
    issue: `acme/${repo}#${n}`,
    repo: `acme/${repo}`,
    title: `${repo} ticket ${n} with a title long enough to wrap in a narrow slot`,
    status: "idle",
    done: false,
    workers: [],
    upAt: ago(12),
    lastProgressAt: ago(12),
    activeSlots: 1,
    ...extra,
  };
}

function dispatch() {
  const merged = Array.from({ length: 6 }, (_, i) => ({
    thread: `w-m${i}`,
    label: `widgets#12 PR ${i + 1}/9`,
    status: "idle",
    done: true,
    pr: pr("widgets", 60 + i, "merged", "merged"),
    upAt: ago(30 + i),
  }));
  const tree = [
    ticket("widgets", 12, {
      status: "running",
      workers: [
        ...merged,
        { thread: "w-12", label: "widgets#12 PR 7/9", status: "running", step: { n: 7, of: 9 }, pr: pr("widgets", 81, "ready"), humanTitle: "Port the panes", upAt: ago(4) },
      ],
    }),
    ticket("widgets", 13, { parentIssue: "acme/widgets#12", pr: pr("widgets", 82, "checksFailing") }),
    ticket("gizmo", 30, { pr: pr("gizmo", 90, "draft") }),
    ticket("ledger", 40, { lastProgressAt: ago(300), upAt: ago(300) }),
  ];
  const cards = [
    {
      repo: "acme/widgets",
      project: null,
      id: "c1",
      kind: "gate",
      label: "widgets#13",
      ticket: "th-widgets-13",
      link: null,
      text: "Merge https://github.com/acme/widgets/pull/82 at d4db97c?",
      handle: "m1",
      options: ["merge", "hold"],
      at: ago(5),
      atLocal: "03:25",
      token: "tok-1",
    },
  ];
  const base = boardState(cards);
  return { ...base, cards, capacity: { ...base.capacity, activeRunningWorkers: 1 }, tree, counts: { cards: 1, tickets: tree.length, running: 1, settled: 0, newIssues: 0 } };
}

async function open(page: Page, state: object = dispatch(), layouts = new FakeLayouts()): Promise<Request[]> {
  const posts: Request[] = [];
  await serveBoard(page, state, layouts);
  await holdStream(page, state);
  await page.route(/\/api\/cards\/[^/]+\/answer$/, async (route) => {
    posts.push(route.request());
    await route.fulfill({ status: 200, json: { ok: true } });
  });
  await page.goto("./");
  return posts;
}

const longReply = "make the task files an input instead, rerun every suite against them, post each suite's coverage and timing diff on the pull request, then ask for the merge again";

function phoneBoard(extra: object[] = [], kind = "blocker") {
  const state = dispatch();
  const blocker = {
    ...state.cards[0]!,
    id: "c2",
    kind,
    label: "gizmo#30",
    ticket: "th-gizmo-30",
    text: `Reply "approve" or "${longReply}".`,
    handle: "m2",
    options: ["approve", longReply],
    token: "tok-2",
  };
  const cards = [blocker, ...state.cards, ...extra];
  return { ...state, cards, counts: { ...state.counts, cards: cards.length } };
}

function busyBoard() {
  const base = dispatch().cards[0]!;
  return phoneBoard(
    Array.from({ length: 150 }, (_, i) => ({ ...base, id: `x${i}`, label: `widgets#${200 + i}`, ticket: `th-x${i}`, handle: `mx${i}`, token: `tok-x${i}` })),
  );
}

async function sectionsFit(page: Page) {
  await tabsFit(page);
  await noSideScroll(page);
}

function countedBoard() {
  const base = phoneBoard();
  const extra = Array.from({ length: 3 }, (_, i) => ({ ...base.cards[1]!, id: `k${i}`, label: `widgets#${60 + i}`, ticket: `th-k${i}`, handle: `mk${i}`, token: `tok-k${i}` }));
  const done = Array.from({ length: 8 }, (_, i) => ticket("ledger", 70 + i, { done: true, status: "closed" }));
  const fresh = Array.from({ length: 12 }, (_, i) => ({
    id: `n${i}`,
    url: `https://github.com/acme/widgets/issues/${100 + i}`,
    repo: "acme/widgets",
    number: 100 + i,
    label: `widgets#${100 + i}`,
    title: `widgets issue ${100 + i}`,
    note: null,
    thread: "th-a",
    threadLink: null,
    threadTitle: "Fix flaky sync",
    at: ago(5),
    atLocal: "10:00 MST",
    dismissed: false,
    dismissedAt: null,
    dismissedAtLocal: null,
    restoredAt: null,
    coveredBy: [],
    disposition: "triage",
    reason: "open",
    why: "Open on GitHub, and nothing on the board covers it.",
    route: null,
  }));
  return { ...base, cards: [...base.cards, ...extra], tree: [...base.tree, ...done], newIssues: fresh, counts: { ...base.counts, newIssues: fresh.length } };
}

async function viewsWhole(page: Page) {
  for (const t of await page.getByRole("tablist", { name: "Board views" }).getByRole("tab").all()) {
    const n = t.locator(".vtab-n");
    if (!(await n.count())) continue;
    const label = await box(t.locator(".vtab-t"));
    const count = await box(n);
    const clear = count.y + count.height <= label.y + 0.5 || count.x >= label.x + label.width - 0.5;
    expect(clear, `${await t.textContent()} label clear of its count`).toBe(true);
  }
}

async function expectSection(page: Page, name: string | RegExp) {
  const sheet = await sectionSheet(page);
  await expect(sheet.getByRole("tab", { name })).toHaveAttribute("aria-selected", "true");
  await sheet.getByRole("button", { name: "Done" }).click();
  await expect(sheet).toBeHidden();
}

async function noSideScroll(page: Page) {
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
}

async function box(l: Locator) {
  const b = await l.boundingBox();
  if (!b) throw new Error("not laid out");
  return b;
}

const phoneBar = (page: Page) => page.locator("nav.phone-bar");

async function wholeTargets(page: Page, targets: Locator, label: string, words: string) {
  const { width, height } = page.viewportSize()!;
  for (const t of await targets.all()) {
    const b = await box(t);
    const name = `${label} ${await t.textContent()}`;
    expect(b.x, `${name} left`).toBeGreaterThanOrEqual(0);
    expect(b.x + b.width, `${name} right`).toBeLessThanOrEqual(width + 0.5);
    expect(b.y + b.height, `${name} bottom`).toBeLessThanOrEqual(height + 0.5);
    expect(b.height, `${name} height`).toBeGreaterThanOrEqual(44);
    expect(b.width, `${name} width`).toBeGreaterThanOrEqual(44);
    for (const w of await t.locator(words).all()) expect(await w.evaluate((el) => el.scrollWidth <= el.clientWidth + 1), `${name} label whole`).toBe(true);
  }
}

async function viewsFit(page: Page) {
  const views = page.getByRole("tablist", { name: "Board views" }).getByRole("tab");
  await expect(views).toHaveCount(4);
  await wholeTargets(page, views, "view", ".vtab-t");
  const tools = phoneBar(page).getByRole("button", { name: /^(Search and filters|Launch|Menu)/ });
  await expect(tools).toHaveCount(3);
  await wholeTargets(page, tools, "tool", ".icon-btn-text");
  const tops = await Promise.all([...(await views.all()), ...(await tools.all())].map(async (t) => Math.round((await box(t)).y)));
  expect(new Set(tops).size, "rows of the bar").toBe(1);
}

async function tabsFit(page: Page) {
  await viewsFit(page);
  const sheet = await sectionSheet(page);
  await expect.poll(() => sheet.evaluate((el) => el.getAnimations().length)).toBe(0);
  const list = sheet.getByRole("tablist", { name: "Board sections" });
  await expect(list.getByRole("tab")).toHaveCount(5);
  await wholeTargets(page, list.getByRole("tab"), "section", ".phone-tab-label, .num");
  expect(await list.evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
  await sheet.getByRole("button", { name: "Done" }).click();
  await expect(sheet).toBeHidden();
}

async function lowBar(page: Page) {
  const bar = await box(phoneBar(page));
  expect(bar.y + bar.height).toBeCloseTo(page.viewportSize()!.height, 0);
  expect(bar.height).toBeLessThanOrEqual(80);
}

async function answersInView(page: Page, tile: Locator) {
  const height = page.viewportSize()!.height;
  const answers = tile.locator(".nc-answer");
  await expect(answers.first()).toBeVisible();
  const t = await box(tile);
  for (const a of await answers.all()) {
    const b = await box(a);
    expect(b.y, "answer top").toBeGreaterThanOrEqual(0);
    expect(b.y + b.height, "answer bottom").toBeLessThanOrEqual(height + 0.5);
    expect(b.x + b.width, "answer inside its tile").toBeLessThanOrEqual(t.x + t.width + 0.5);
    expect(b.height, "answer target").toBeGreaterThanOrEqual(40);
  }
}

const firstTile = (page: Page) => pane(page, "needs").locator("article.nc").first();

const hasFill = (item: Locator, token = "--theme-done-fill") => item.evaluate((el, name) => {
  const style = getComputedStyle(el);
  const canvas = document.createElement("canvas").getContext("2d")!;
  canvas.fillStyle = style.getPropertyValue(name).trim();
  const expected = canvas.fillStyle;
  canvas.fillStyle = style.backgroundColor;
  return canvas.fillStyle === expected;
}, token);

test("only a ready Merge gets the done fill, including after live checks change", async ({ page, isMobile }) => {
  const state = dispatch();
  const gate = state.cards[0]!;
  gate.text += '\n\n- "merge": lands PR #82 on main\n- "hold": leaves it open';
  const update = (rev: number, checks: string | null, head = "d4db97c0011") => ({
    ...state, rev, counts: { ...state.counts, tickets: 1, running: 0 },
    tree: [ticket("widgets", 13, {
      humanTitle: "Retire the old sync endpoint",
      pr: { ...pr("widgets", 82, "ready"), head, readiness: { checks, mergeStateStatus: "CLEAN" } },
    })],
  });
  const ready = update(1, "passing");
  await page.emulateMedia({ reducedMotion: "reduce" });
  await serveBoard(page, ready);
  await page.route(/\/api\/msg\/m1$/, (route) => route.fulfill({ json: { body: gate.text, from: "worker-0" } }));
  const emit = await liveStream(page, ready);
  await page.goto("./");
  const tile = firstTile(page);
  const merge = tile.getByRole("button", { name: /^merge, reply/ });
  const hold = tile.getByRole("button", { name: /^hold, reply/ });
  await expect(tile.getByText("Ready to merge")).toBeVisible();
  for (const layout of ["dispatch", "workspace"]) {
    for (const theme of ["dark", "light"]) {
      await page.evaluate(({ layout, theme }) => Object.assign(document.documentElement.dataset, { layout, theme }), { layout, theme });
      expect(await hasFill(merge), `${layout} ${theme} Merge`).toBe(true);
      expect(await hasFill(hold)).toBe(false);
      expect(await contrast(merge.locator(".nc-opt-text"))).toBeGreaterThanOrEqual(4.5);
      expect(await contrast(merge.locator(".nc-meaning"))).toBeGreaterThanOrEqual(4.5);
      if (!isMobile) {
        await merge.hover();
        expect(await contrast(merge)).toBeGreaterThanOrEqual(4.5);
        await page.mouse.move(0, 0);
      }
    }
  }
  for (const [next, verdict] of [
    [update(2, "pending"), "Checks still running"],
    [update(3, "failing"), "Checks failing"],
    [update(4, null), "No checks reported"],
    [update(5, "passing", "baadfee0011"), "Changed since it asked"],
    [update(6, "passing"), "Ready to merge"],
  ] as const) {
    await emit(next);
    await expect(tile.locator(".dc-verdict")).toHaveText(verdict);
    expect(await hasFill(merge)).toBe(verdict === "Ready to merge");
    expect(await hasFill(hold)).toBe(false);
  }
  if (isMobile) await tile.getByRole("button", { name: "Read full message" }).first().tap();
  else await tile.locator(".dc-verdict").click();
  const detail = page.locator(isMobile ? '.fm-opt:has(.fm-ans[data-answer="merge"])' : '.insp-ans[data-fate="main"]');
  await expect(detail).toBeVisible();
  expect(await hasFill(detail)).toBe(true);
  await page.evaluate(() => window.dispatchEvent(new Event("offline")));
  await expect(merge).toBeDisabled();
  expect(await hasFill(merge)).toBe(false);
  expect(await hasFill(detail)).toBe(false);
  const snapshot = /^Was ready at \d\d:\d\d$/;
  await expect(tile.locator(".dc-verdict")).toHaveText(snapshot);
  await expect(tile.locator(".dc-checks")).toContainText("Checks passed");
  await expect(page.locator(isMobile ? ".fm-dlg .dc-verdict" : ".insp-dc .dc-verdict")).toHaveText(snapshot);
  await page.evaluate(() => window.dispatchEvent(new Event("online")));
  await expect(merge).toBeEnabled();
  await emit(update(7, "pending"));
  await expect(tile.locator(".dc-verdict")).toHaveText("Checks still running");
  expect(await hasFill(merge)).toBe(false);
  await emit(update(8, "passing"));
  await expect(tile.locator(".dc-verdict")).toHaveText("Ready to merge");
  expect(await hasFill(merge)).toBe(true);
  await page.keyboard.press("Escape");
  await expect(detail).toBeHidden();
  await merge.press("Enter");
  const undo = tile.getByRole("button", { name: /^Undo reply/ });
  await expect(undo).toBeVisible();
  await expect(merge).toHaveCount(0);
  await undo.press("Enter");
  await expect(merge).toBeEnabled();
  expect(await hasFill(merge)).toBe(true);
});

test("the offline phone count keeps its neutral badge on both light layouts", async ({ page, isMobile }) => {
  test.skip(!isMobile, "phone navigation");
  await page.addInitScript(() => localStorage.setItem("t3board.theme", "light"));
  await open(page, phoneBoard());
  const tab = page.locator("#vtab-dispatch");
  const count = tab.locator(".vtab-n");
  await tab.press("ArrowRight");
  await page.evaluate(() => window.dispatchEvent(new Event("offline")));
  await expect(page.locator(".app")).toHaveAttribute("data-offline", "");
  for (const layout of ["dispatch", "workspace"]) {
    await page.evaluate(layout => document.documentElement.dataset.layout = layout, layout);
    await expect(count).toHaveText("2");
    expect(await hasFill(count, "--code-bg")).toBe(true);
    expect(await contrast(count)).toBeGreaterThanOrEqual(4.5);
  }
});

test("the selected view keeps a visible fill and readable count as keyboard focus moves", async ({ page, isMobile }) => {
  const asleep = { ...dispatch().cards[0]!, id: "c3", token: "tok-3", handle: "m3", snoozedUntil: ago(-60) };
  await page.emulateMedia({ reducedMotion: "reduce" });
  if (isMobile) await page.setViewportSize({ width: 320, height: 640 });
  await open(page, phoneBoard([asleep]));
  const dispatchTab = page.locator("#vtab-dispatch");
  const due = dispatchTab.locator(".vtab-n");
  await expect(due).toHaveText("2");
  if (isMobile) await expect(dispatchTab).toHaveAccessibleDescription("2 waiting on you in Dispatch");
  const triage = page.locator("#vtab-issues");
  const bg = (tab: Locator) => tab.evaluate(el => getComputedStyle(el).backgroundColor);
  for (const layout of ["dispatch", "workspace"]) {
    for (const theme of ["dark", "light"]) {
      await page.evaluate(({ layout, theme }) => Object.assign(document.documentElement.dataset, { layout, theme }), { layout, theme });
      await dispatchTab.press("ArrowRight");
      await expect(triage).toBeFocused();
      await expect(triage).toHaveAttribute("aria-selected", "true");
      expect(await bg(triage)).not.toBe(await bg(dispatchTab));
      expect(await contrast(triage.locator(".vtab-t"))).toBeGreaterThanOrEqual(4.5);
      await expect(due).toBeInViewport({ ratio: 1 });
      expect(await contrast(due)).toBeGreaterThanOrEqual(4.5);
      await triage.press("ArrowLeft");
      await expect(dispatchTab).toBeFocused();
      expect(await bg(dispatchTab)).not.toBe(await bg(triage));
      expect(await contrast(due)).toBeGreaterThanOrEqual(4.5);
      await viewsWhole(page);
    }
  }
  const tile = firstTile(page);
  await tile.getByRole("button", { name: /^approve, reply/ }).click();
  await expect(due).toHaveText("1");
  await tile.getByRole("button", { name: /^Undo reply/ }).click();
  await expect(due).toHaveText("2");
});

test.describe("desktop", () => {
  test.skip(({ isMobile }) => isMobile, "resizes a desktop viewport");

  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 1000 });
  });

  test("the issue inspector slides from the right like its Needs you card", async ({ page }) => {
    await open(page);
    const row = pane(page, "issues").locator('.ix-row[data-key="th-widgets-13"] .ix-t');
    const card = pane(page, "needs").locator('article[data-card="c1"] .nc-title');
    for (const trigger of [card, row]) {
      await page.evaluate(() => {
        const observer = new MutationObserver(() => {
          const drawer = document.querySelector(".insp");
          if (!drawer) return;
          observer.disconnect();
          for (const a of drawer.getAnimations()) {
            a.pause();
            a.currentTime = 60;
          }
        });
        observer.observe(document.body, { childList: true, subtree: true });
      });
      await trigger.click();
      const drawer = page.getByRole("dialog");
      const state = await drawer.evaluate((el) => {
        const { left, right } = el.getBoundingClientRect();
        const clip = getComputedStyle(el).clipPath;
        const motion = el.getAnimations();
        const sliding = motion.some((a) => a instanceof CSSTransition && a.transitionProperty === "translate");
        for (const a of motion) a.finish();
        return { sliding, crossing: left < innerWidth && right > innerWidth, clip, landed: el.getBoundingClientRect().right === innerWidth };
      });
      expect(state, trigger.toString()).toEqual({ sliding: true, crossing: true, clip: "none", landed: true });
      await page.keyboard.press("Escape");
      await expect(page.locator(".insp")).toHaveCount(0);
    }
  });

  test("rolls initiatives up and inspects one", async ({ page }) => {
    await open(page);
    const init = pane(page, "initiatives");
    const widgets = init.locator('tr[data-init="epic:acme/widgets#12"]');
    await expect(widgets).toContainText("Needs you");
    await expect(widgets).toContainText("widgets#12#13");
    await expect(init.locator('tr[data-init="repo:acme/ledger"]')).toContainText("Stalled 5h");
    await expect(init.locator(".pane-bar").getByRole("img", { name: "1 needs you" })).toBeVisible();
    await widgets.getByRole("button", { name: /^Inspect / }).click();
    await expect(widgets).toHaveAttribute("data-inspected", "true");
  });

  test("lists silent work under Needs investigation and inspects it from the keyboard", async ({ page }) => {
    await open(page);
    const init = pane(page, "initiatives");
    const group = init.getByRole("region", { name: /^Needs investigation/ });
    await expect(group.locator(".ini-inv-row")).toHaveCount(1);
    const item = group.locator('[data-inv="silent:repo:acme/ledger"]');
    await expect(item.locator(".ini-inv-why")).toHaveText("Silent 5h");
    await expect(item).toContainText("ledger#40");
    await expect(init.locator('tr[data-init="repo:acme/ledger"]')).toContainText("Stalled 5h");
    for (const theme of ["dark", "light"]) {
      await page.evaluate((t) => (document.documentElement.dataset.theme = t), theme);
      expect(await contrast(item.locator(".ini-inv-why")), `${theme} reason`).toBeGreaterThanOrEqual(4.5);
    }
    const go = item.getByRole("button", { name: "Inspect ledger#40 in acme/ledger" });
    await go.focus();
    await page.keyboard.press("Enter");
    await expect(page.getByRole("dialog")).toBeVisible();
    await expect(item).toHaveAttribute("data-inspected", "true");
    await page.keyboard.press("Escape");
    await expect(page.getByRole("dialog")).toBeHidden();
    await expect(go).toBeFocused();
    for (const width of [1100, 620, 380]) {
      await slot(page, "initiatives", width);
      await fits(page, "initiatives");
      await expect(group.locator(".ini-inv-n")).toHaveText("1");
      await expect(init.locator(".pane-bar")).not.toContainText("to investigate");
    }
    await page.getByRole("button", { name: "Collapse Initiatives" }).click();
    await expect(init).toHaveAttribute("data-folded", "height");
    await expect(init.locator(".pane-summary").getByRole("img", { name: "1 stalled" })).toBeVisible();
    await page.getByRole("button", { name: "Expand Initiatives" }).click();
    const why = await item.locator(".ini-inv-why").boundingBox();
    const name = await item.locator(".ini-inv-name").boundingBox();
    expect(why && name && Math.abs(why.y - name.y) < 6 && why.x > name.x).toBe(true);
  });

  test("filters pull requests by Active, Merged and All", async ({ page }) => {
    await open(page);
    const prs = pane(page, "prs");
    await expect(prs.locator(".pane-bar").getByRole("img", { name: "1 needs you" })).toBeVisible();
    await expect(prs.locator('[data-key="pr:https://github.com/acme/widgets/pull/82"]').locator(".ask-link")).toHaveText("Merge?");
    await expect(prs.getByText("Recently merged")).toHaveCount(0);
    await prs.getByRole("button", { name: "Merged, 6 pull requests" }).click();
    await expect(prs.locator(".pr-list .pr-row")).toHaveCount(6);
    await prs.getByRole("button", { name: "All, 9 pull requests" }).click();
    await expect(prs.locator(".pr-list .pr-row")).toHaveCount(9);
  });

  test("reflows Initiatives in wide and narrow dock slots, dark and light", async ({ page }) => {
    await open(page);
    const init = pane(page, "initiatives");
    const row = init.locator('tr[data-init="epic:acme/widgets#12"]');
    await expect(row).toBeVisible();
    const nameWidth = () => row.locator(".ini-c-name").evaluate((el) => el.getBoundingClientRect().width);
    await slot(page, "initiatives", 1100);
    expect(await shown(row.locator(".ini-c-prog"))).toBe(true);
    expect(await nameWidth()).toBeGreaterThan(120);
    for (const width of [960, 800, 680]) {
      await slot(page, "initiatives", width);
      await expect.poll(() => shown(row.locator(".ini-c-open"))).toBe(false);
      expect(await shown(row.locator(".ini-c-slots"))).toBe(false);
      expect(await nameWidth()).toBeGreaterThan(90);
      await fits(page, "initiatives");
    }
    await slot(page, "initiatives", 620);
    await expect.poll(() => row.evaluate((el) => getComputedStyle(el).display)).toBe("grid");
    expect(await nameWidth()).toBeGreaterThan(200);
    await slot(page, "initiatives", 380);
    await expect.poll(() => row.evaluate((el) => getComputedStyle(el).display)).toBe("grid");
    expect(await shown(row.locator(".ini-c-open"))).toBe(false);
    expect(await shown(row.locator(".ini-c-slots"))).toBe(false);
    const name = await row.locator(".ini-c-name").boundingBox();
    const health = await row.locator(".ini-c-health").boundingBox();
    const prog = await row.locator(".ini-c-prog").boundingBox();
    expect(name && health && Math.abs(name.y - health.y) < 6 && health.x > name.x).toBe(true);
    expect(name && prog && prog.y >= name.y + name.height - 1).toBe(true);
    await fits(page, "initiatives");

    const dark = await init.evaluate((el) => getComputedStyle(el).backgroundColor);
    await fromMenu(page, /^Theme: Dark/);
    await expect.poll(() => init.evaluate((el) => getComputedStyle(el).backgroundColor)).not.toBe(dark);
    await expect(row.locator(".ini-c-health")).toBeVisible();
  });

  test("reflows PRs in progress in wide and narrow dock slots", async ({ page }) => {
    await open(page);
    const prs = pane(page, "prs");
    const row = prs.locator('[data-key="pr:https://github.com/acme/widgets/pull/81"]');
    await expect(row).toBeVisible();
    await slot(page, "prs", 760);
    await expect.poll(() => row.locator(".pr-t").evaluate((el) => getComputedStyle(el).whiteSpace)).toBe("nowrap");
    const b = await row.locator(".pr-b").boundingBox();
    const v = await row.locator(".pr-v").boundingBox();
    expect(b && v && Math.abs(b.y - v.y) < 6).toBe(true);
    await slot(page, "prs", 360);
    await expect.poll(() => row.locator(".pr-t").evaluate((el) => getComputedStyle(el).whiteSpace)).toBe("normal");
    await expect
      .poll(async () => {
        const seg = await prs.locator(".pr-seg").boundingBox();
        const body = await prs.locator(".pane-body").boundingBox();
        return !!(seg && body && seg.width > body.width - 40);
      })
      .toBe(true);
    const t = await row.locator(".pr-t").boundingBox();
    const badge = await row.locator(".pr-b").boundingBox();
    expect(t && badge && Math.abs(t.y - badge.y) < 6 && badge.x >= t.x + t.width).toBe(true);
    await fits(page, "prs");
    await slot(page, "prs", 240);
    await expect.poll(() => shown(row.locator(".jr"))).toBe(false);
    await fits(page, "prs");
  });

  test("fits both panes at their dock minimum width", async ({ page }) => {
    await open(page);
    await slot(page, "prs", 160);
    await slot(page, "initiatives", 240);
    const gate = pane(page, "prs").locator('[data-key="pr:https://github.com/acme/widgets/pull/82"] .ask-link');
    await expect.poll(() => pane(page, "prs").locator(".pr-seg").evaluate((el) => getComputedStyle(el).flexDirection)).toBe("column");
    expect(await gate.evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
    for (const b of await pane(page, "prs").locator(".pr-seg-btn").all()) expect(await b.evaluate((el) => el.getBoundingClientRect().height)).toBeGreaterThanOrEqual(24);
    await fits(page, "prs");
    await fits(page, "initiatives");
    await expect(pane(page, "initiatives").locator('tr[data-init="epic:acme/widgets#12"] .ini-c-name')).toBeVisible();
  });

  test("keeps merge-gate text at AA contrast in every theme and layout", async ({ page }) => {
    await open(page);
    const pill = pane(page, "prs").locator('[data-key="pr:https://github.com/acme/widgets/pull/82"] .mark-w');
    const count = pane(page, "prs").locator(".pane-count");
    const signal = pane(page, "prs").locator(".pane-signal-word");
    const answer = pane(page, "needs").getByRole("button", { name: /^merge, reply to/ });
    for (const skin of ["dispatch", "workspace"]) {
      for (const theme of ["dark", "light"]) {
        await page.evaluate(([l, t]) => {
          document.documentElement.dataset.layout = l;
          document.documentElement.dataset.theme = t;
        }, [skin, theme]);
        expect(await contrast(pill), `${skin} ${theme} pill`).toBeGreaterThanOrEqual(4.5);
        expect(await contrast(count), `${skin} ${theme} count`).toBeGreaterThanOrEqual(4.5);
        expect(await contrast(signal), `${skin} ${theme} signal`).toBeGreaterThanOrEqual(4.5);
        await page.mouse.move(0, 0);
        expect(await contrast(answer), `${skin} ${theme} answer`).toBeGreaterThanOrEqual(4.5);
        await answer.hover();
        await expect.poll(() => contrast(answer), `${skin} ${theme} hovered answer`).toBeGreaterThanOrEqual(4.5);
      }
    }
  });

  test("keeps the PR list reachable in a short dock", async ({ page }) => {
    await open(page);
    const prs = pane(page, "prs");
    await prs.evaluate((el) => {
      (el as HTMLElement).style.height = "120px";
    });
    const body = prs.locator(".pane-body");
    await expect(prs.locator(".pr-pane")).toHaveAttribute("data-short", "");
    await expect.poll(() => body.evaluate((el) => el.scrollHeight > el.clientHeight)).toBe(true);
    expect(await prs.locator(".pr-list").evaluate((el) => el.scrollHeight <= el.clientHeight + 1)).toBe(true);
    const hd = prs.locator(".pr-list > .pr-group").last().locator(".pr-hd");
    let at = -1;
    await expect
      .poll(async () => {
        const y = (await prs.locator(".pr-list").boundingBox())?.y ?? -1;
        const still = y === at;
        at = y;
        return still;
      })
      .toBe(true);
    const list = await prs.locator(".pr-list").boundingBox();
    await page.mouse.move(list!.x + 20, list!.y + 10);
    for (let i = 0; i < 6; i++) await page.mouse.wheel(0, 200);
    await expect.poll(() => body.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
    await expect(hd).toBeInViewport();
    const was = await hd.getAttribute("aria-expanded");
    await hd.click();
    await expect(hd).toHaveAttribute("aria-expanded", was === "true" ? "false" : "true");
  });

  test("opens Glance when nothing is saved, with every ticket and pull request a tab away, and keeps it through a phone-width round trip", async ({ page }) => {
    await open(page, dispatch(), new FakeLayouts(null));
    const bench = page.locator(".bench");
    await expect(bench).toHaveAttribute("data-preset", "glance");
    await expect(pane(page, "initiatives").locator('tr[data-init="epic:acme/widgets#12"]')).toContainText("Needs you");
    await expect(pane(page, "issues")).toHaveCount(0);
    await page.getByRole("tab", { name: "Issues in progress", exact: true }).click();
    await expect(pane(page, "issues")).toBeVisible();
    await page.getByRole("tab", { name: "PRs in progress", exact: true }).click();
    await expect(pane(page, "prs")).toBeVisible();
    await page.getByRole("tab", { name: "Initiatives", exact: true }).click();
    await expect(pane(page, "initiatives")).toBeVisible();

    await page.setViewportSize({ width: 390, height: 844 });
    await expect(phoneBar(page)).toBeVisible();
    await tabsFit(page);
    await expect(page.locator(".dv-dockview")).toHaveCount(0);
    await noSideScroll(page);

    await page.setViewportSize({ width: 1400, height: 1000 });
    await expect(bench).toHaveAttribute("data-preset", "glance");
    await expect(pane(page, "initiatives")).toBeVisible();
  });

  test("restores the desktop preset, sidebar and text labels after a phone-width round trip", async ({ page }) => {
    await open(page);
    await pickLayout(page, "workspace");
    await fromMenu(page, "Show text labels");
    await fromMenu(page, "Edit layout");
    await page.getByLabel("Presets").selectOption({ label: "Classic 3-Column" });
    await page.getByRole("toolbar", { name: "Edit layout" }).getByRole("button", { name: "Done" }).click();
    await page.getByRole("button", { name: "Collapse sidebar" }).click();
    await expect(page.getByRole("button", { name: "Expand sidebar" })).toBeVisible();
    const boxes = () =>
      page.evaluate(() =>
        ["needs", "initiatives", "issues", "prs"].map((id) => {
          const r = document.querySelector(`[data-pane="${id}"]`)?.getBoundingClientRect();
          return r ? [id, Math.round(r.x), Math.round(r.y), Math.round(r.width), Math.round(r.height)] : [id];
        }),
      );
    await expect.poll(async () => {
      const [, x = 0, , width = 0] = (await boxes()).at(-1) as number[];
      return x + width;
    }).toBeGreaterThan(1370);
    const before = await boxes();

    await page.setViewportSize({ width: 390, height: 844 });
    await expect(phoneBar(page)).toBeVisible();
    await expect(page.getByRole("navigation", { name: "Workspace" })).toHaveCount(0);
    await phoneSection(page, /^Initiatives/);
    await noSideScroll(page);

    await page.setViewportSize({ width: 1400, height: 1000 });
    await expect(page.getByRole("button", { name: "Expand sidebar" })).toBeVisible();
    await expect(page.locator("html")).toHaveAttribute("data-layout", "workspace");
    await expect(page.locator("html")).toHaveAttribute("data-labels", "on");
    const near = (got: (string | number)[][]) => got.every((row, i) => row.length === before[i]!.length && row.every((v, j) => (typeof v === "number" ? Math.abs(v - Number(before[i]![j])) <= 2 : v === before[i]![j])));
    await expect.poll(async () => near(await boxes())).toBe(true);
  });

  test("folds the Workspace sidebar to its rail while Classic 3-Column needs its room for a coarse pointer, and opens it again", async ({ page, context }) => {
    await page.setViewportSize({ width: 1000, height: 900 });
    await open(page);
    await pickLayout(page, "workspace");
    await fromMenu(page, "Edit layout");
    await page.getByLabel("Presets").selectOption({ label: "Classic 3-Column" });
    await page.getByRole("toolbar", { name: "Edit layout" }).getByRole("button", { name: "Done" }).click();
    const cdp = await context.newCDPSession(page);
    await cdp.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 1 });
    await expect.poll(() => page.evaluate(() => matchMedia("(pointer: coarse)").matches)).toBe(true);
    const collapse = page.getByRole("button", { name: "Collapse sidebar" });
    const expand = page.getByRole("button", { name: "Expand sidebar" });
    await expect(collapse).toBeVisible();
    await page.setViewportSize({ width: 792, height: 900 });
    await expect(expand).toBeVisible();
    const reachable = () =>
      page.evaluate(() => {
        const dock = document.querySelector(".bench-dock")!.getBoundingClientRect();
        return ["Needs you", "Issues in progress", "PRs in progress"].map((title) => {
          const button = document.querySelector<HTMLElement>(`button[aria-label="Maximize ${title}"]`);
          const r = button?.getBoundingClientRect();
          if (!r) return `${title}: no control`;
          const hit = button!.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2));
          return hit && r.right <= dock.right ? "ok" : `${title}: right ${Math.round(r.right)} past ${Math.round(dock.right)}`;
        });
      });
    await expect.poll(reachable).toEqual(["ok", "ok", "ok"]);
    await page.setViewportSize({ width: 1000, height: 900 });
    await expect(collapse).toBeVisible();
    await page.setViewportSize({ width: 792, height: 900 });
    await expect(expand).toBeVisible();
    await expand.click();
    await page.setViewportSize({ width: 780, height: 900 });
    await expect(collapse).toBeVisible();
    await page.setViewportSize({ width: 1000, height: 900 });
    await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
    await page.setViewportSize({ width: 792, height: 900 });
    await expect(expand).toBeVisible();
  });

  test("keeps the gate summary clear of the pane controls in a narrow slot", async ({ page }) => {
    await open(page);
    const prs = pane(page, "prs");
    await slot(page, "prs", 380);
    await expect(prs.locator(".pane-signal-word").first()).toHaveText("needs you");
    const summary = await prs.locator(".pane-summary").boundingBox();
    const actions = await prs.locator(".pane-actions").boundingBox();
    expect(summary && actions && summary.x + summary.width <= actions.x + 1).toBe(true);
  });
});

test.describe("phone", () => {
  test.skip(({ isMobile }) => !isMobile, "the phone tab bar runs at 390 px");

  for (const [count, filtered] of [[2, false], [5, false], [2, true]] as const) test(`Glance keeps keyboard focus on the decision after Undo with ${count} requests${filtered ? " and Blocked selected" : ""}`, async ({ page }) => {
    if (filtered) await page.setViewportSize({ width: 390, height: 550 });
    const extra = Array.from({ length: count - 2 }, (_, i) => ({ ...dispatch().cards[0]!, id: "extra" + i, token: "xt-" + i, handle: "mex-" + i, label: "other#" + i }));
    const base = phoneBoard(extra);
    const posts = await open(page, { ...base, service: { ...base.service, undoSecs: 30 } });
    await firstTile(page).getByRole("button", { name: "approve, reply to c2 gizmo#30" }).tap();
    await phoneSection(page, "Glance");
    const panel = page.getByRole("tabpanel", { name: "Glance", exact: true });
    const blocked = panel.locator('.pg-summary button[data-state="blocked"]');
    if (filtered) await blocked.press("Enter");
    const undo = panel.getByRole("button", { name: /^Undo reply/ });
    await undo.scrollIntoViewIfNeeded();
    await expect.poll(() => panel.evaluate(el => el.scrollTop)).toBeGreaterThan(0);
    await undo.press("Enter");
    if (filtered) await expect(blocked).toHaveAttribute("aria-pressed", "true");
    await expect(panel.locator('.pg-question[data-ask="c2"]')).toBeFocused();
    await expect(panel.locator(".nc-glance")).toContainText(`${count} due`);
    expect(posts).toEqual([]);
  });

  test("Glance folds two decisions again from the keyboard", async ({ page }) => {
    await open(page, phoneBoard());
    await phoneSection(page, "Glance");
    const panel = page.getByRole("tabpanel", { name: "Glance", exact: true });
    const show = panel.getByRole("button", { name: "Show all 2" });
    await show.press("Enter");
    await expect(panel.locator('article[data-card="c2"]')).toBeFocused();
    await panel.getByRole("button", { name: "Show fewer" }).press("Enter");
    await expect(show).toBeFocused();
    await expect(panel.locator(".pg-question")).toHaveCount(2);
    await expect(panel.locator("[data-jump-card]")).toHaveCount(0);
    await expect(panel.locator("article.nc")).toHaveCount(0);
  });

  test("Back from a phone Glance decision reveals the initiative in a wider layout", async ({ page }) => {
    await open(page, phoneBoard(), new FakeLayouts("classic-3-column"));
    await phoneSection(page, "Glance");
    const ask = page.locator('tr[data-init="epic:acme/widgets#12"] [data-ask="c1"]');
    await ask.tap();
    await expect(page.locator('article[data-card="c1"]')).toBeFocused();
    await page.setViewportSize({ width: 1440, height: 900 });
    await expect(page.locator('.bench[data-preset="classic-3-column"]')).toBeVisible();
    await expect(pane(page, "initiatives")).toHaveCount(0);
    await page.goBack();
    await expect(ask).toBeFocused();
  });

  test("selecting Needs you for a held update replaces the saved Glance tab", async ({ page }) => {
    const state = phoneBoard();
    const emit = await liveStream(page, state);
    await serveBoard(page, state);
    await page.goto("./");
    await phoneSection(page, "Glance");
    await page.locator('.pg-question[data-ask="c2"]').tap();
    await expect(page.locator('article[data-card="c2"]')).toBeFocused();
    const next = phoneBoard([{ ...state.cards[0]!, id: "c9", label: "ledger#41", ticket: "th-ledger-41", handle: "m9", token: "tok-9" }]);
    await emit({ ...next, rev: 2 });
    await expect(page.locator("#vtab-dispatch")).toHaveAccessibleName(/^Dispatch, Needs you, choose section, .*1 new/);
    await phoneSection(page, /^Needs you, .*1 new/);
    await expect(pane(page, "needs").getByText("ledger#41").first()).toBeVisible();
    await page.reload();
    await expectSection(page, /^Needs you/);
  });

  test("Back retraces a decision jump from Issues and then one from Glance", async ({ page }) => {
    await open(page, phoneBoard());
    await phoneSection(page, "Glance");
    const initiative = page.locator('tr[data-init="epic:acme/widgets#12"] [data-ask="c1"]');
    const card = page.locator('article[data-card="c1"]');
    await initiative.tap();
    await expect(card).toBeFocused();
    await phoneSection(page, /^Issues in progress/);
    const issue = pane(page, "issues").locator('[data-ask="c1"]').first();
    await issue.tap();
    await expect(card).toBeFocused();
    await page.goBack();
    await expect(issue).toBeFocused();
    await page.goBack();
    await expect(initiative).toBeFocused();
  });

  test("Back returns to the Glance initiative and switching sections keeps an unsent draft", async ({ page }) => {
    const posts = await open(page, phoneBoard());
    const glance = page.getByRole("tabpanel", { name: "Glance", exact: true });
    await phoneSection(page, "Glance");
    const ask = page.locator('tr[data-init="epic:acme/widgets#12"] [data-ask="c1"]');
    await ask.tap();
    const card = page.locator('article[data-card="c1"]');
    await expect(card).toBeFocused();
    await page.goBack();
    await expect(glance).toBeVisible();
    await expect(ask).toBeFocused();
    await phoneSection(page, /^Needs you/);
    await showEveryDecision(page);
    await card.getByRole("button", { name: /^Reply in your own words/ }).tap();
    const draft = card.getByRole("textbox");
    await draft.fill("Check the staging build");
    await phoneSection(page, "Glance");
    await expect(draft).toHaveValue("Check the staging build");
    await phoneSection(page, /^PRs in progress/);
    await phoneSection(page, "Glance");
    await expect(draft).toHaveValue("Check the staging build");
    expect(posts).toEqual([]);
  });

  for (const [width, height] of [[320, 640], [390, 844], [844, 390]] as const) {
    test(`Glance combines decisions and initiatives in one scroll at ${width} px`, async ({ page }, info) => {
      await page.setViewportSize({ width, height });
      const layouts = new FakeLayouts();
      await open(page, phoneBoard(), layouts);
      await expect(page.locator("#vtab-dispatch")).toBeInViewport({ ratio: 1 });
      await phoneSection(page, "Glance");
      const panel = page.getByRole("tabpanel", { name: "Glance", exact: true });
      await expect(panel.locator(".nc-glance")).toContainText("2 due");
      const running = panel.locator('.pg-work[data-work="epic:acme/widgets#12"]');
      await expect(running).toContainText("acme/widgets#12");
      await expect(running).toContainText("Port the panes");
      const lead = panel.locator(".pg-question").first();
      await expect(lead).toHaveAttribute("data-ask", "c2");
      const request = lead.locator("strong");
      await expect(request).toHaveText(`Reply "approve" or "${longReply}".`);
      await expect(request).toBeInViewport({ ratio: 1 });
      expect(await request.evaluate((el) => el.scrollHeight <= el.clientHeight + 1)).toBe(true);
      await expect(panel.locator(".pg-hour").getByText("Last hour", { exact: true })).toBeInViewport({ ratio: 1 });
      await expect(panel.locator(".nc-hold")).not.toContainText(await lead.locator("strong").innerText());
      const decision = await panel.locator(".nc-hold").boundingBox();
      const hour = await panel.locator(".mv-head").boundingBox();
      expect(hour!.y).toBeGreaterThanOrEqual(decision!.y + decision!.height);
      const row = panel.locator('tr[data-init="epic:acme/widgets#12"]');
      await expect(row.locator(".ini-g-done")).toBeVisible();
      await expect(row.locator(".ini-g-state")).toBeVisible();
      await noSideScroll(page);
      expect(await panel.evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
      await page.screenshot({ scale: "css", path: info.outputPath("phone-glance.png") });
      await running.tap();
      await expect(page.getByRole("dialog").getByRole("heading", { level: 2 })).toHaveText("widgets ticket 12 with a title long enough to wrap in a narrow slot");
      await page.goBack();
      await expect(running).toBeFocused();
      await row.locator(".ini-go").tap();
      await expect(page.getByRole("dialog")).toBeVisible();
      await page.goBack();
      await expect(row.locator(".ini-go")).toBeFocused();
      await page.reload();
      await expect(panel).toBeVisible();
      await expectSection(page, "Glance");
      await lead.tap();
      await expect(page.locator('article[data-card="c2"]')).toBeFocused();
      await expect(page.locator("article.nc")).toHaveCount(1);
      await expect(pane(page, "needs").locator(".nc-jump")).toHaveCount(1);
      await expect(panel).toHaveCount(0);
      await phoneSection(page, "Glance");
      await phoneSection(page, /^Needs you/);
      await page.reload();
      await expectSection(page, /^Needs you/);
      expect(layouts.puts).toEqual([]);
    });
  }

  test("starts the first decision under 200 px at 390 by 844 with every answer in view", async ({ page }) => {
    await open(page, phoneBoard());
    const tile = firstTile(page);
    await expect(tile).toHaveAttribute("data-card", "c2");
    const t = await box(tile);
    expect(t.y).toBeLessThan(200);
    await answersInView(page, tile);
    await expect(pane(page, "needs").locator(".nc-jump")).toBeInViewport({ ratio: 1 });
    await tabsFit(page);
    await noSideScroll(page);
    await showEveryDecision(page);
    const second = pane(page, "needs").locator('article.nc[data-card="c1"]');
    await second.scrollIntoViewIfNeeded();
    await answersInView(page, second);
  });

  for (const [width, height] of [
    [320, 640],
    [390, 844],
    [430, 932],
  ] as const) {
    test(`reaches every Dispatch section from the thumb bar in two taps at ${width} px`, async ({ page }) => {
      await page.setViewportSize({ width, height });
      await open(page, phoneBoard());
      expect((await box(firstTile(page))).y).toBeLessThan(200);
      await answersInView(page, firstTile(page));
      await tabsFit(page);
      await noSideScroll(page);
      for (const [name, id] of [
        [/^Initiatives/, "initiatives"],
        [/^Issues in progress/, "issues"],
        [/^PRs in progress/, "prs"],
        [/^Needs you/, "needs"],
      ] as const) {
        await page.locator("#vtab-dispatch").tap();
        await page.getByRole("dialog", { name: "Dispatch", exact: true }).getByRole("tab", { name }).tap();
        await expect(page.locator("[role=tabpanel][data-pane]:visible")).toHaveAttribute("data-pane", id);
        await noSideScroll(page);
      }
    });
  }

  for (const width of [320, 390]) {
    test(`keeps the bar in one place along the bottom, with one row of controls above every section at ${width} px`, async ({ page }) => {
      await page.setViewportSize({ width, height: 844 });
      await open(page, phoneBoard());
      const bar = phoneBar(page);
      const at = await box(bar);
      expect(at.y + at.height).toBeCloseTo(844, 0);
      for (const name of [/^Glance/, /^Needs you/, /^Initiatives/, /^Issues in progress/, /^PRs in progress/]) {
        await phoneSection(page, name);
        await expectSection(page, name);
        expect(await box(bar), `${name} bar`).toEqual(at);
        const content = await box(page.locator(`[role=tabpanel][id^="phone-panel-"]:visible`));
        expect(content.y + content.height, `${name} content`).toBeLessThanOrEqual(at.y + 0.5);
        const rows = await page.locator(".app button:visible, .app [role=tab]:visible").evaluateAll((els, top) => {
          const mid = els.map((e) => e.getBoundingClientRect()).filter((r) => r.bottom <= top + 0.5).map((r) => (r.top + r.bottom) / 2).sort((a, b) => a - b);
          return mid.filter((y, i) => i === 0 || y - mid[i - 1]! > 16).length;
        }, content.y);
        expect(rows, `${name} rows of controls`).toBeLessThanOrEqual(1);
      }
      await bar.getByRole("button", { name: "Menu", exact: true }).focus();
      await page.keyboard.press("Tab");
      await expect(page.locator("main :focus, .tele :focus")).toHaveCount(1);
    });
  }

  test("keeps every tab whole and the bar on one row in a wide system font", async ({ page }) => {
    await open(page, phoneBoard());
    await page.evaluate(() => document.documentElement.style.setProperty("--sans", 'Verdana, "DejaVu Sans", sans-serif'));
    await tabsFit(page);
  });

  test("keeps the bar and the first decision in view in landscape", async ({ page }) => {
    await page.setViewportSize({ width: 844, height: 390 });
    await open(page, phoneBoard());
    await expect(page.locator(".dv-dockview")).toHaveCount(0);
    await lowBar(page);
    await answersInView(page, firstTile(page));
    await tabsFit(page);
    await noSideScroll(page);
  });

  test("keeps the first decision under 200 px when a full, pooled board goes offline", async ({ page }) => {
    const state = {
      ...phoneBoard(),
      routing: {
        mode: "pool",
        pool: "claude",
        strategy: "weighted",
        shareBasis: "picks",
        picks: 12,
        window: "24h",
        error: null,
        runningError: null,
        members: [
          { instanceId: "claude-b", status: "ready", share: 0.5, reason: "", running: 2 },
          { instanceId: "claude-a", status: "limited", share: 0.5, reason: "limited until 21:00", running: 0, limitedUntilLocal: "21:00 UTC", limitReason: "5h window" },
        ],
      },
      capacity: {
        slotsUsed: 2,
        slotsCap: 2,
        slotsFree: 0,
        activeWorkUsed: 4,
        activeWorkCap: 4,
        activeWorkFree: 0,
        activeRunningWorkers: 4,
        waitingPersonOpenTickets: 2,
        waitingPersonLaunchOffers: 1,
      },
    };
    await serveBoard(page, state);
    await page.goto("./");
    await expect(page.locator(".tele .conn-short")).toHaveText("Offline, reconnecting");
    await expect(page.locator(".tele .stale")).toBeVisible();
    await expect(page.getByRole("button", { name: /^Launch routing/ })).toBeVisible();
    await expect(page.getByRole("button", { name: /^Capacity:/ })).toContainText("full");
    expect((await box(firstTile(page))).y).toBeLessThan(200);
    await answersInView(page, firstTile(page));
    await noSideScroll(page);
  });

  test("keeps three-digit counts and their totals on section tabs that fit at 320 px", async ({ page }) => {
    await page.setViewportSize({ width: 320, height: 640 });
    await open(page, busyBoard());
    const needs = (await sectionSheet(page)).getByRole("tab", { name: /^Needs you, 152\b/ });
    await expect(needs.locator(".num").first()).toHaveText("152");
    await sectionsFit(page);
    await searchFor(page, "nothing matches this search");
    await expect((await sectionSheet(page)).getByRole("tab", { name: /^Needs you, 0 of 152\b/ })).toBeVisible();
    await sectionsFit(page);
  });

  test("keeps view labels clear of their counts with several views counted at 320 px", async ({ page }) => {
    await page.setViewportSize({ width: 320, height: 640 });
    await open(page, countedBoard());
    await expect(page.getByRole("tab", { name: /^Triage, 12 / })).toBeVisible();
    await expect(page.getByRole("tab", { name: /^Activity & Settled, 8 / })).toBeVisible();
    await viewsWhole(page);
    await sectionsFit(page);
  });

  for (const [width, height] of [
    [568, 320],
    [667, 375],
  ] as const) {
    test(`keeps the bar on one low row sideways at ${width} by ${height}`, async ({ page }) => {
      await page.setViewportSize({ width, height });
      await open(page, phoneBoard());
      await lowBar(page);
      await tabsFit(page);
      await noSideScroll(page);
    });
  }

  test("gives a short touch screen wider than a tablet the desktop board and header", async ({ page }) => {
    await page.setViewportSize({ width: 1200, height: 420 });
    await open(page, phoneBoard());
    await expect(page.locator(".dv-dockview")).toHaveCount(1);
    await expect(page.getByRole("tablist", { name: "Board sections" })).toHaveCount(0);
    await expect(page.getByRole("searchbox", { name: "Search the board" })).toBeVisible();
    await expect(page.getByRole("button", { name: /^Search and filters/ })).toBeHidden();
  });

  for (const [width, height, scrolled] of [
    [390, 844, false],
    [320, 640, false],
    [320, 640, true],
  ] as const) {
    test(`marks a held arrival on the Dispatch tab without moving the cards at ${width} by ${height}${scrolled ? ", scrolled" : ""}`, async ({ page }) => {
      await page.setViewportSize({ width, height });
      const base = dispatch().cards[0]!;
      const state = scrolled ? phoneBoard(Array.from({ length: 6 }, (_, i) => ({ ...base, id: `s${i}`, label: `widgets#${40 + i}`, ticket: `th-s${i}`, handle: `ms${i}`, token: `tok-s${i}` }))) : phoneBoard();
      const emit = await liveStream(page, state);
      await serveBoard(page, state);
      await page.goto("./");
      const needs = pane(page, "needs");
      await expect(needs.locator("article.nc").first()).toBeVisible();
      if (scrolled) {
        await needs.getByRole("button", { name: `Show all ${state.cards.length}` }).tap();
        await needs.locator(".pane-body").evaluate((el) => (el.scrollTop = 300));
      }
      const answers = needs.locator(".nc-answer:visible");
      const target = answers.nth(scrolled ? 4 : 0);
      await target.focus();
      const boxes = async () => Promise.all((await answers.all()).map((a) => a.boundingBox()));
      const before = await boxes();
      const blocker = { ...base, id: "c9", kind: "blocker", label: "ledger#41", ticket: "th-ledger-41", handle: "m9", token: "tok-9", text: "CI is red", options: [] };
      await emit({ ...state, rev: 2, cards: [...state.cards, blocker], counts: { ...state.counts, cards: state.cards.length + 1 } });
      const tab = page.locator("#vtab-dispatch");
      await expect(tab).toHaveAccessibleName("Dispatch, Needs you, choose section, 1 new - 1 blocker waiting");
      await expect(tab.locator(".phone-tab-news")).toBeVisible();
      await expect(needs.locator(".nc-strip")).toBeHidden();
      await page.waitForTimeout(300);
      expect(await boxes()).toEqual(before);
      const t = await box(target);
      expect(await page.evaluate(([x, y]) => document.elementFromPoint(x!, y!)?.closest(".nc-answer") !== null, [t.x + t.width / 2, t.y + t.height / 2])).toBe(true);
      await viewsFit(page);
      await tab.tap();
      const section = page.getByRole("dialog", { name: "Dispatch", exact: true }).getByRole("tab", { name: /^Needs you/ });
      await expect(section).toHaveAccessibleName(new RegExp(`^Needs you, ${state.cards.length + 1}, .*1 new - 1 blocker waiting$`));
      await section.tap();
      await showEveryDecision(page);
      await expect(needs.locator('article.nc[data-card="c9"]')).toHaveCount(1);
      await expect(tab).toHaveAccessibleName("Dispatch, Needs you, choose section");
      await expect(page.locator(".phone-tab-news")).toHaveCount(0);
      await noSideScroll(page);
    });
  }

  test("puts a refused reply on the Dispatch tab without moving a held card's answers", async ({ page }) => {
    await page.setViewportSize({ width: 320, height: 640 });
    const base = phoneBoard();
    const state = { ...base, service: { ...base.service, undoSecs: 1 } };
    const emit = await liveStream(page, state);
    await serveBoard(page, state);
    const posts: string[] = [];
    await page.route(/\/api\/cards\/[^/]+\/answer$/, async (route) => {
      posts.push(route.request().url());
      if (route.request().url().includes("/c1/")) await route.fulfill({ status: 500, json: { error: "worker gone" } });
      else await route.fulfill({ status: 200, json: { ok: true } });
    });
    await page.goto("./");
    const needs = pane(page, "needs");
    await expect(firstTile(page)).toBeVisible();
    await showEveryDecision(page);
    await needs.getByRole("button", { name: "merge, reply to c1 widgets#13" }).tap();
    const tile = needs.locator('article.nc[data-card="c2"]');
    const approve = tile.getByRole("button", { name: "approve, reply to c2 gizmo#30" });
    await approve.focus();
    const answers = tile.locator(".nc-answer");
    const boxes = async () => Promise.all((await answers.all()).map((a) => a.boundingBox()));
    const before = await boxes();
    const blocker = { ...state.cards[1]!, id: "c9", kind: "blocker", label: "ledger#41", ticket: "th-ledger-41", handle: "m9", token: "tok-9", text: "CI is red", options: [] };
    await emit({ ...state, rev: 2, cards: [...state.cards, blocker], counts: { ...state.counts, cards: state.cards.length + 1 } });
    const tab = page.locator("#vtab-dispatch");
    await expect(tab).toHaveAccessibleName("Dispatch, Needs you, choose section, 1 new - 1 blocker waiting, 1 reply not sent", { timeout: 8000 });
    await expect(tab.locator(".phone-tab-news")).toHaveAttribute("data-urgent", "");
    expect(posts.some((u) => u.includes("/c1/"))).toBe(true);
    expect(await boxes()).toEqual(before);
    const a = await box(approve);
    expect(await page.evaluate(([x, y]) => document.elementFromPoint(x!, y!)?.closest(".nc-answer")?.getAttribute("aria-label") ?? null, [a.x + a.width / 2, a.y + a.height / 2])).toBe("approve, reply to c2 gizmo#30");
  });

  test("keeps 44 px view tabs on a short phone held upright", async ({ page }) => {
    await page.setViewportSize({ width: 320, height: 480 });
    await open(page, countedBoard());
    await tabsFit(page);
    await viewsWhole(page);
    await noSideScroll(page);
  });

  for (const width of [320, 390]) {
    test(`keeps both service problems in the Workspace header at ${width} px`, async ({ page }) => {
      await page.setViewportSize({ width, height: 800 });
      await page.addInitScript(() => localStorage.setItem("t3board.layout", "workspace"));
      await open(page, {
        ...phoneBoard(),
        service: { ...boardState([]).service, t3: { connected: false, lastError: "token expired" }, watcher: { alive: false, lastPass: "10:00", lastPassAt: null } },
      });
      await expect(page.locator(".tele .conn-short")).toHaveText("T3 not connected");
      const facts = page.locator(".tele .conn-facts");
      await expect(facts).toContainText("checks stopped");
      await expect(facts).toBeVisible();
      expect(await facts.evaluate((el) => el.scrollWidth <= el.clientWidth + 1 && el.scrollHeight <= el.clientHeight + 1)).toBe(true);
      const f = await box(facts);
      expect(f.x + f.width).toBeLessThanOrEqual(width + 0.5);
      await noSideScroll(page);
    });
  }

  test("ignores a tap that lands where an answer was just before the header grew", async ({ page }) => {
    const start = Date.now();
    await page.clock.setFixedTime(start);
    await page.setViewportSize({ width: 320, height: 640 });
    await page.addInitScript(() => localStorage.setItem("t3board.layout", "workspace"));
    const state = phoneBoard();
    const emit = await liveStream(page, state);
    await serveBoard(page, state);
    await page.goto("./");
    const tile = firstTile(page);
    const long = tile.getByRole("button", { name: `${longReply}, reply to c2 gizmo#30` });
    const b = await box(long);
    await page.clock.setFixedTime(start + 1000);
    await tile.dispatchEvent("pointerdown", { pointerType: "touch", isPrimary: true });
    const top = (await box(page.locator(".tele"))).height;
    await emit({ ...state, rev: 2, service: { ...state.service, t3: { connected: false, lastError: "token expired" }, watcher: { alive: false, lastPass: "10:00", lastPassAt: null } } });
    await page.waitForFunction((was) => document.querySelector(".tele")!.getBoundingClientRect().height > was + 10, top, { polling: "raf" });
    const now = await box(tile.getByRole("button", { name: "approve, reply to c2 gizmo#30" }));
    const y0 = Math.max(b.y, now.y);
    const y1 = Math.min(b.y + b.height, now.y + now.height);
    expect(y1 - y0, "the old long-reply spot now holds approve").toBeGreaterThan(4);
    await page.clock.setFixedTime(start + 1100);
    await page.touchscreen.tap(now.x + now.width / 2, (y0 + y1) / 2);
    await page.waitForTimeout(300);
    await expect(page.getByRole("dialog")).toHaveCount(0);
    expect(await tile.innerText()).not.toContain("Sending");
    await page.clock.setFixedTime(start + 1500);
    await long.tap();
    await expect(page.getByRole("dialog", { name: `Send “${longReply}” to gizmo#30?` })).toBeVisible();
  });

  test("ignores a tap where an answer was just before the header shrank, scrolled near the end", async ({ page }) => {
    await page.setViewportSize({ width: 320, height: 640 });
    await page.addInitScript(() => localStorage.setItem("t3board.layout", "workspace"));
    const base = phoneBoard().cards[0]!;
    const board = phoneBoard(Array.from({ length: 3 }, (_, i) => ({ ...base, at: ago(3 - i), id: `s${i}`, label: `widgets#${40 + i}`, ticket: `th-s${i}`, handle: `ms${i}`, token: `tok-s${i}` })));
    const bad = { ...board.service, t3: { connected: false, lastError: "token expired" }, watcher: { alive: false, lastPass: "10:00", lastPassAt: null } };
    const state = { ...board, service: bad };
    const emit = await liveStream(page, state);
    await serveBoard(page, state);
    const posts: string[] = [];
    await page.route(/\/api\/cards\/[^/]+\/answer$/, (route) => {
      posts.push(route.request().url());
      return route.fulfill({ status: 200, json: { ok: true } });
    });
    await page.goto("./");
    const needs = pane(page, "needs");
    await expect(needs.locator(".tele, article.nc").first()).toBeVisible();
    await expect(page.locator(".tele .conn-facts")).toContainText("checks stopped");
    await needs.locator(".pane-body").evaluate((el) => (el.scrollTop = el.scrollHeight - el.clientHeight - 24));
    await needs.locator("article.nc").last().dispatchEvent("pointerdown", { pointerType: "touch", isPrimary: true });
    const answers = needs.locator(".nc-answer:visible");
    const before = await Promise.all((await answers.all()).map(async (a) => ({ label: await a.getAttribute("aria-label"), b: await box(a) })));
    const top = (await box(page.locator(".tele"))).height;
    await emit({ ...state, rev: 2, service: board.service });
    await page.waitForFunction((was) => document.querySelector(".tele")!.getBoundingClientRect().height < was - 10, top, { polling: "raf" });
    const spots = await page.evaluate(
      (list) =>
        list.flatMap(({ label, b }) =>
          Array.from({ length: Math.floor(b.height / 4) }, (_, i) => {
            const x = b.x + b.width / 2;
            const y = b.y + 2 + i * 4;
            return { x, y, label, now: document.elementFromPoint(x, y)?.closest(".nc-answer")?.getAttribute("aria-label") ?? null };
          }),
        ),
      before,
    );
    const spot = spots.find((p) => p.now && p.now !== p.label);
    expect(spot, "a tap at some answer's old spot now lands on another answer").toBeTruthy();
    await page.touchscreen.tap(spot!.x, spot!.y);
    await page.waitForTimeout(300);
    expect(await needs.innerText()).not.toContain("Sending");
    expect(posts).toEqual([]);
  });

  test("keeps Undo working while a header change holds taps on the cards", async ({ page }) => {
    await page.clock.install();
    await page.setViewportSize({ width: 320, height: 640 });
    await page.addInitScript(() => localStorage.setItem("t3board.layout", "workspace"));
    const state = phoneBoard();
    const emit = await liveStream(page, state);
    await serveBoard(page, state);
    const posts: string[] = [];
    await page.route(/\/api\/cards\/[^/]+\/answer$/, (route) => {
      posts.push(route.request().url());
      return route.fulfill({ status: 200, json: { ok: true } });
    });
    await page.goto("./");
    const tile = firstTile(page);
    await tile.getByRole("button", { name: "approve, reply to c2 gizmo#30" }).tap();
    const undo = tile.getByRole("button", { name: /^Undo/ });
    await expect(undo).toBeVisible();
    const top = (await box(page.locator(".tele"))).height;
    await emit({ ...state, rev: 2, service: { ...state.service, t3: { connected: false, lastError: "token expired" }, watcher: { alive: false, lastPass: "10:00", lastPassAt: null } } });
    await page.waitForFunction((was) => document.querySelector(".tele")!.getBoundingClientRect().height > was + 10, top, { polling: "raf" });
    const u = await box(undo);
    await page.touchscreen.tap(u.x + u.width / 2, u.y + u.height / 2);
    await expect(tile.getByRole("button", { name: "approve, reply to c2 gizmo#30" })).toBeVisible();
    expect(await tile.innerText()).not.toContain("Sending");
    await page.clock.runFor(5500);
    expect(posts).toEqual([]);
  });

  test("keeps Undo working on a pending card that showing held arrivals just moved", async ({ page }) => {
    await page.clock.install();
    await page.setViewportSize({ width: 390, height: 844 });
    await page.addInitScript(() => localStorage.setItem("t3board.layout", "workspace"));
    const state = phoneBoard();
    const emit = await liveStream(page, state);
    await serveBoard(page, state);
    const posts: string[] = [];
    await page.route(/\/api\/cards\/[^/]+\/answer$/, (route) => {
      posts.push(route.request().url());
      return route.fulfill({ status: 200, json: { ok: true } });
    });
    await page.goto("./");
    const needs = pane(page, "needs");
    const tile = needs.locator('article.nc[data-card="c2"]');
    await tile.getByRole("button", { name: "approve, reply to c2 gizmo#30" }).tap();
    const undo = tile.getByRole("button", { name: /^Undo/ });
    await expect(undo).toBeVisible();
    const was = await box(undo);
    const base = dispatch().cards[0]!;
    const blocker = { ...base, id: "c9", kind: "blocker", label: "ledger#41", ticket: "th-ledger-41", handle: "m9", token: "tok-9", text: "CI is red", options: [], at: new Date(Date.now() - 3_600_000).toISOString() };
    await emit({ ...state, rev: 2, cards: [blocker, ...state.cards], counts: { ...state.counts, cards: state.cards.length + 1 } });
    await phoneSection(page, /^Needs you, .*1 new/);
    await expect(needs.locator('article.nc[data-card="c9"]')).toHaveCount(1);
    await page.waitForFunction((y) => {
      const b = document.querySelector('article.nc[data-card="c2"] .nc-undo')?.getBoundingClientRect();
      return !!b && Math.abs(b.y - y) > 10;
    }, was.y, { polling: "raf" });
    await page.waitForTimeout(220);
    const u = await box(undo);
    await page.touchscreen.tap(u.x + u.width / 2, u.y + u.height / 2);
    await expect(tile.getByRole("button", { name: "approve, reply to c2 gizmo#30" })).toBeVisible();
    await page.clock.runFor(5500);
    expect(posts).toEqual([]);
  });

  test("keeps 44 px view tabs on one row on a short, narrow screen", async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 320 });
    await open(page, countedBoard());
    await tabsFit(page);
    await viewsWhole(page);
    await noSideScroll(page);
  });

  test("wraps a long reply inside its tile at 320 px and asks before a tap sends it", async ({ page }) => {
    await page.setViewportSize({ width: 320, height: 640 });
    const posts = await open(page, phoneBoard());
    const tile = firstTile(page);
    const long = tile.getByRole("button", { name: `${longReply}, reply to c2 gizmo#30` });
    const short = tile.getByRole("button", { name: "approve, reply to c2 gizmo#30" });
    await expect(long).toBeVisible();
    await answersInView(page, tile);
    await noSideScroll(page);

    await long.tap();
    const ask = page.getByRole("dialog", { name: `Send “${longReply}” to gizmo#30?` });
    await expect(ask).toBeVisible();
    await expect(ask.getByRole("button", { name: "Send" })).toBeFocused();
    const a = await box(ask);
    expect(a.x).toBeGreaterThanOrEqual(0);
    expect(a.x + a.width).toBeLessThanOrEqual(320.5);
    await ask.getByRole("button", { name: "Cancel" }).tap();
    await expect(ask).toBeHidden();
    await expect(long).toBeFocused();

    await short.tap();
    await expect(tile.getByText("Sending “approve” to gizmo#30")).toBeVisible();
    await tile.getByRole("button", { name: /^Undo reply/ }).tap();
    await expect(short).toBeVisible();
    expect(posts).toEqual([]);
  });

  test("opens the full message over the phone and returns focus to its button", async ({ page }) => {
    await page.route(/\/api\/msg\/m2$/, (route) => route.fulfill({ status: 200, json: { body: `Reply "approve" or "${longReply}".`, from: "worker-0" } }));
    await open(page, phoneBoard());
    const full = firstTile(page).getByRole("button", { name: "Read full message" });
    await full.first().tap();
    const dialog = page.getByRole("dialog");
    await expect(dialog).toBeVisible();
    const d = await box(dialog);
    expect(d.x).toBeGreaterThanOrEqual(0);
    expect(d.x + d.width).toBeLessThanOrEqual(390.5);
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden();
    await expect(full.first()).toBeFocused();
    await noSideScroll(page);
  });

  test.describe("at 130 percent text size", () => {
    async function enlarge(page: Page) {
      const label = page.locator("#vtab-issues .vtab-t");
      const before = (await box(label)).width;
      await page.evaluate(() => {
        for (const p of ["-webkit-text-size-adjust", "text-size-adjust"]) document.documentElement.style.setProperty(p, "130%", "important");
      });
      await expect.poll(async () => (await box(label)).width / before).toBeGreaterThan(1.2);
    }

    for (const width of [320, 390]) {
      test(`keeps every view one tap away and every section two with counted tabs at ${width} px`, async ({ page }) => {
        await page.setViewportSize({ width, height: 700 });
        await open(page, countedBoard());
        await enlarge(page);
        await tabsFit(page);
        await viewsWhole(page);
        await sectionsFit(page);
        for (const [name, id] of [
          [/^PRs in progress/, "prs"],
          [/^Issues in progress/, "issues"],
          [/^Initiatives/, "initiatives"],
          [/^Needs you/, "needs"],
        ] as const) {
          await phoneSection(page, name);
          await expect(page.locator("[role=tabpanel][data-pane]:visible")).toHaveAttribute("data-pane", id);
        }
        await answersInView(page, firstTile(page));
        await noSideScroll(page);
      });
    }

    test("keeps a busy board's section tabs on screen", async ({ page }) => {
      await page.setViewportSize({ width: 320, height: 700 });
      await open(page, busyBoard());
      await enlarge(page);
      await sectionsFit(page);
      await answersInView(page, firstTile(page));
    });
  });

  test("shows both panes from the section sheet without sideways scroll", async ({ page }) => {
    await open(page);
    await phoneSection(page, /^Initiatives/);
    const row = page.locator('tr[data-init="epic:acme/widgets#12"]');
    await expect(row).toBeVisible();
    await expect.poll(() => row.evaluate((el) => getComputedStyle(el).display)).toBe("grid");
    await expect(row.locator(".ini-c-open")).toBeHidden();
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);

    const item = pane(page, "initiatives").locator('[data-inv="silent:repo:acme/ledger"]');
    await expect(item).toBeVisible();
    const box = await item.boundingBox();
    const first = await row.boundingBox();
    expect(box && first && box.y < first.y).toBe(true);
    await expect(item.locator(".ini-inv-progress")).toContainText("1 open");
    await expect(page.locator('tr[data-init="repo:acme/ledger"]')).toHaveCount(0);
    const project = item.getByRole("button", { name: "View project acme/ledger" });
    await project.tap();
    await expect(page.getByRole("dialog")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(project).toBeFocused();
    const go = item.getByRole("button", { name: /^Inspect / });
    expect(await go.evaluate((el) => el.getBoundingClientRect().height)).toBeGreaterThanOrEqual(32);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);

    await phoneSection(page, /^PRs in progress/);
    const pr = page.locator('[data-key="pr:https://github.com/acme/widgets/pull/82"]');
    await expect(pr.locator(".ask-link")).toHaveText("Merge?");
    await expect.poll(() => pr.locator(".pr-t").evaluate((el) => getComputedStyle(el).whiteSpace)).toBe("normal");
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  });
});

test("Needs you focuses the single request instead of the Overview link", async ({ page, isMobile }) => {
  test.skip(isMobile);
  await open(page, dispatch(), new FakeLayouts("glance"));
  const hero = page.locator(".pg-hero");
  await expect(hero.locator(".pg-question")).toHaveCount(1);
  await hero.getByRole("button", { name: "Needs you", exact: true }).press("Enter");
  await expect(page.locator('[data-pane="needs"] .nc :focus')).toHaveCount(1);
});

for (const target of ["request", "initiative"] as const) test(`keeps focus on a held ${target} when someone else resolves the request`, async ({ page, isMobile }) => {
  const gate = target === "initiative";
  const state = phoneBoard([], gate ? "gate" : "blocker");
  await serveBoard(page, state, new FakeLayouts("glance"));
  const emit = await liveStream(page, state);
  await page.goto("./");
  if (isMobile) await phoneSection(page, "Glance");
  const hero = page.locator(".pg-hero");
  const status = hero.locator(`.pg-summary button[data-state="${gate ? "needs" : "blocked"}"]`);
  const request = page.locator('.pg-question[data-ask="c2"]');
  const focus = gate ? hero.locator(".pg-request").filter({ has: request }).locator(".pg-parent") : request;
  await status.press("Enter");
  await focus.focus();
  await expect(focus).toBeFocused();
  await emit(dispatch());
  const update = hero.getByRole("button", { name: "Show updates" });
  await expect(update).toBeVisible();
  await expect(status).toHaveAttribute("aria-pressed", "true");
  await expect(request).toHaveText("Request changed");
  await expect(request).toHaveAttribute("aria-disabled", "true");
  await expect(focus).toHaveAttribute("aria-disabled", "true");
  await expect(focus).toBeFocused();
  await focus.press("Enter");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await update.press("Enter");
  await expect(request).toHaveCount(0);
});
