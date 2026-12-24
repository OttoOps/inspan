import { expect, test, type Locator, type Page } from "@playwright/test";
import { FakeLayouts, holdStream, liveStream, pane, phoneSection, pinFonts, sectionSheet, serveBoard, showEveryDecision } from "./board";
import { asksFor, loadBoard, loadFlow, loadTree, MERGE_LEDGER, URGENT } from "./load";
import { setPrefs } from "./parity";

type Counts = Record<string, number>;

const ASKS = asksFor(6, [URGENT]) as { id: string; kind: string }[];
const BOARD = loadBoard(ASKS);

function mixedBoard() {
  const tree = loadTree();
  const change = (n: number, readiness: object, verdict = "open") => Object.assign(tree.flatMap((t) => t.workers).find((w) => w.pr?.number === n)!.pr!, { readiness, verdict });
  change(810, { isDraft: false, mergeStateStatus: "BLOCKED", reviewDecision: null, checks: "failing" }, "checksFailing");
  change(990, { isDraft: false, mergeStateStatus: "DIRTY", reviewDecision: null, checks: "passing" }, "conflict");
  change(131, { isDraft: false, mergeStateStatus: "BLOCKED", reviewDecision: "CHANGES_REQUESTED", checks: "passing" }, "changesRequested");
  const early = { ...MERGE_LEDGER, id: "early", repo: "acme/storefront", label: "storefront#201", ticket: "th-storefront-201", token: "tok-early", text: MERGE_LEDGER.text.replaceAll("152", "810").replaceAll("acme/ledger", "acme/storefront") };
  return loadBoard([...ASKS, early], tree);
}

const isBlocker = (c: { kind: string }) => ["blocker", "error", "escalate"].includes(c.kind);

async function open(page: Page, board = BOARD) {
  await page.clock.setFixedTime(new Date());
  await pinFonts(page);
  await serveBoard(page, board, new FakeLayouts("stacked-dispatch"));
  await page.route(/\/api\/flow$/, (route) => route.fulfill({ status: 200, json: loadFlow() }));
  await holdStream(page, board);
  await page.goto("./#dispatch");
  await expect(page.locator("main")).toBeVisible();
}

interface Head {
  n: number;
  tallies: Counts;
}

const PANES = { needs: "Needs you", initiatives: "Initiatives", issues: "Issues", prs: "PRs" } as const;
type PaneId = keyof typeof PANES;

async function headOf(count: Locator, root: Locator): Promise<Head> {
  await expect(count).toHaveText(/\d/);
  const said = await root.locator("[data-tally]").evaluateAll((els) => els.map((el) => el.getAttribute("aria-label")!));
  const tallies = Object.fromEntries(said.map((text) => [text.replace(/^\d+ |:.*/g, "").replace(/^needs? you$/, "need you").replace(/s$/, ""), Number.parseInt(text, 10)]));
  return { n: Number((await count.innerText()).trim()), tallies };
}

async function desktopHeads(page: Page): Promise<Record<PaneId, Head>> {
  const out = {} as Record<PaneId, Head>;
  for (const id of Object.keys(PANES) as PaneId[]) {
    const bar = pane(page, id).locator(".pane-bar");
    out[id] = await headOf(bar.locator(".pane-count"), bar);
  }
  return out;
}

async function phoneHeads(page: Page): Promise<Record<PaneId, Head>> {
  const sheet = await sectionSheet(page);
  const out = {} as Record<PaneId, Head>;
  for (const [id, name] of Object.entries(PANES)) {
    const tab = sheet.getByRole("tab", { name: new RegExp(`^${name}`) });
    out[id as PaneId] = await headOf(tab.locator(":scope > .num"), tab);
  }
  await sheet.getByRole("button", { name: "Done" }).click();
  await expect(sheet).toBeHidden();
  return out;
}

const nonZero = (counts: Counts) => Object.fromEntries(Object.entries(counts).filter(([, n]) => n > 0));

async function marked(rows: Locator, by: Record<string, string>): Promise<Counts> {
  const out: Counts = {};
  for (const [word, selector] of Object.entries(by)) out[word] = await rows.filter({ has: rows.page().locator(selector) }).count();
  return nonZero(out);
}

const states = (page: Page) =>
  pane(page, "initiatives")
    .locator("[data-init]")
    .evaluateAll((els) =>
      Object.fromEntries(
        els
          .filter((el) => (el as HTMLElement).getClientRects().length)
          .map((el) => [(el as HTMLElement).dataset.init!, el.querySelector(".ini-c-health .mark-line, .ini-inv-why .mark-line")?.textContent?.trim() ?? ""]),
      ),
    );

async function unfold(root: Locator, head: string) {
  const folded = root.locator(`${head}[aria-expanded="false"]`);
  for (let left = await folded.count(); left; left -= 1) await folded.first().click();
  await expect(folded).toHaveCount(0);
}

for (const [name, board, broken] of [
  ["", BOARD, "failing"],
  [", with one pull request both failing and up for a decision", mixedBoard(), "to fix"],
] as const) test(`counts each kind of work once, the same in every header and in the rows below it${name}`, async ({ page, isMobile }) => {
  if (!isMobile) await page.setViewportSize({ width: 1440, height: 3000 });
  await open(page, board);
  const heads = await (isMobile ? phoneHeads(page) : desktopHeads(page));
  const show = async (id: PaneId) => (isMobile ? phoneSection(page, new RegExp(`^${PANES[id]}`)) : undefined);

  await show("needs");
  await showEveryDecision(page);
  const cards = pane(page, "needs").locator("[data-card]:not(.nc-snz)");
  await expect(cards).toHaveCount(heads.needs.n);
  const blockers = (board.cards as { id: string; kind: string }[]).filter(isBlocker).map((c) => c.id);
  const urgent = await cards.evaluateAll((els, ids) => els.filter((el) => ids.includes((el as HTMLElement).dataset.card!)).length, blockers);
  expect(heads.needs.tallies).toEqual({ blocker: urgent, decision: heads.needs.n - urgent });
  expect(urgent).toBeGreaterThan(0);

  await show("initiatives");
  await expect(pane(page, "initiatives").locator("[data-init]").first()).toBeVisible();
  const words = Object.values(await states(page));
  const starts = (word: string) => words.filter((w) => w.startsWith(word)).length;
  expect(heads.initiatives).toEqual({ n: words.length, tallies: nonZero({ blocked: starts("Blocked"), "need you": starts("Needs you"), stalled: starts("Stalled") }) });

  await show("issues");
  await unfold(pane(page, "issues"), ".ix-hd");
  const issues = pane(page, "issues").locator(".ix-row[data-key]");
  await expect(issues).toHaveCount(heads.issues.n);
  const mark = (state: string) => `.ix-mk:not([data-lent]) [data-mark="${state}"]`;
  const { blocked = 0, failed = 0, "to fix": both = 0, ...rest } = heads.issues.tallies;
  expect({ red: blocked + failed + both, ...rest }).toEqual({ red: await issues.filter({ has: page.locator(mark("fail")) }).count(), ...(await marked(issues, { "need you": mark("need"), stalled: ".ix-silent[data-stalled]" })) });

  await show("prs");
  const prs = pane(page, "prs");
  await unfold(prs, ".pr-hd");
  const rows = prs.locator('.pr-row[data-key^="pr:"]');
  await expect(rows).toHaveCount(heads.prs.n);
  const kinds = await rows.evaluateAll((els) => els.map((el) => (el.querySelector(".pr-ask") ? "ask" : el.querySelector(".pr-stage.s-alert, .pr-stage.s-fail") ? "red" : "")));
  const of = (kind: string) => kinds.filter((k) => k === kind).length;
  expect(of("red")).toBeGreaterThan(0);
  expect(heads.prs.tallies).toEqual({ [broken]: of("red"), "need you": of("ask") });
  if (board !== BOARD) await expect(rows.filter({ has: page.locator(".pr-ask") }).filter({ has: page.locator(".pr-stage.s-alert") })).toHaveCount(1);
  await expect(prs.getByRole("button", { name: /^All,/ }).locator(".pr-seg-n")).toHaveCount(0);
});

test("links to as many more initiatives as the pane hides, Standalone left out", async ({ page, isMobile }) => {
  test.skip(isMobile, "the phone shows the pane whole");
  await open(page);
  const initiatives = pane(page, "initiatives");
  const seen: number[] = [];
  for (const height of [640, 800, 1000]) {
    await page.setViewportSize({ width: 1440, height });
    await expect
      .poll(async () => {
        const hidden = await initiatives.locator(".pane-body").evaluate((body) => {
          const view = body.getBoundingClientRect();
          const by = new Map<string, boolean>();
          for (const row of body.querySelectorAll<HTMLElement>(".ini-tab tbody tr[data-init], .ini-inv-row[data-init]")) {
            const at = row.getBoundingClientRect();
            if (!at.height || row.dataset.init === "ad_hoc") continue;
            const shown = Math.min(at.bottom, view.bottom) - Math.max(at.top, view.top) >= at.height / 2;
            by.set(row.dataset.init!, shown || by.get(row.dataset.init!) === true);
          }
          return { n: [...by.values()].filter((shown) => !shown).length, all: by.size };
        });
        const link = initiatives.getByRole("button", { name: hidden.n === hidden.all ? /^Show all \d+ initiatives?$/ : /^Show \d+ more initiatives?$/ });
        const said = (await link.count()) ? Number((await link.innerText()).match(/\d+/)?.[0]) : 0;
        if (said === hidden.n) seen.push(hidden.n);
        return said - hidden.n;
      })
      .toBe(0);
  }
  expect(Math.max(...seen)).toBeGreaterThan(0);
});

test("a short Workspace distinguishes investigation rows, hidden decisions and totals", async ({ page, isMobile }) => {
  test.skip(isMobile, "desktop Workspace");
  await setPrefs(page, "light", "workspace");
  await page.setViewportSize({ width: 1366, height: 800 });
  await open(page);
  const side = page.getByRole("navigation", { name: "Workspace" });
  const issues = side.getByRole("button", { name: /^Issues in progress,/ });
  await expect(issues.locator(".side-warning")).toHaveText("2");
  await expect(issues.locator(".side-count")).toHaveText("23");
  await expect(issues).toHaveAccessibleDescription(/2 blocked/);
  const decisions = pane(page, "needs");
  const first = decisions.getByRole("group", { name: "Up next" }).getByRole("button").first();
  const shortcut = decisions.getByRole("button", { name: "Up next 4" });
  await expect(shortcut).toBeInViewport({ ratio: 1 });
  await expect(first).not.toBeInViewport();
  const writes: string[] = [];
  page.on("request", req => { if (req.method() === "POST") writes.push(req.url()); });
  await shortcut.press("Enter");
  await expect(first).toBeFocused();
  await expect(first).toBeInViewport({ ratio: 1 });
  expect(writes).toEqual([]);
  const initiatives = pane(page, "initiatives");
  const show = initiatives.getByRole("button", { name: /^Show all \d+ initiatives$/ });
  await expect(show).toBeVisible();
  await show.click();
  await expect(initiatives.locator(".ini-tab tbody tr[data-init]").first()).toBeInViewport({ ratio: 1 });
});

const HEADERS = {
  needs: { tallies: 2, filters: 0, row: "[data-card]", rows: 3 },
  initiatives: { tallies: 3, filters: 0, row: "[data-init]", rows: 3 },
  issues: { tallies: 3, filters: 4, row: ".ix-row[data-key]", rows: 2 },
  prs: { tallies: 2, filters: 3, row: ".pr-row[data-key]", rows: 2 },
} as const;

test("keeps the filters, every tally and the first rows whole at common desktop widths", async ({ page, isMobile }) => {
  test.skip(isMobile, "desktop headers");
  await open(page);
  for (const width of [1280, 1366, 1440]) {
    await page.setViewportSize({ width, height: 800 });
    for (const id of Object.keys(PANES) as PaneId[]) {
      const want = HEADERS[id];
      const look = () =>
        pane(page, id).evaluate((el, row) => {
          const box = (x: Element) => x.getBoundingClientRect();
          const bar = el.querySelector(".pane-bar")!;
          const [inBar, inSummary, body] = [bar, el.querySelector(".pane-summary")!, el.querySelector(".pane-body")!].map(box) as [DOMRect, DOMRect, DOMRect];
          const whole = (x: Element | null) => {
            if (!x) return false;
            const [at, room] = [box(x), x.closest(".pane-summary") ? inSummary : inBar];
            return at.width > 0 && at.height > 0 && at.left >= room.left - 1 && at.right <= room.right + 1 && at.top >= inBar.top - 1 && at.bottom <= inBar.bottom + 1;
          };
          const tallies = [...bar.querySelectorAll("[data-tally]")];
          const seen = [...el.querySelectorAll(row)].filter((x) => {
            const at = box(x);
            return at.height > 0 && at.top >= body.top - 1 && at.bottom <= body.bottom + 1;
          });
          return {
            count: whole(bar.querySelector(".pane-count")),
            tallies: tallies.filter((x) => whole(x.querySelector(".ico")) && whole(x.querySelector(".num"))).length,
            filters: [...bar.querySelectorAll(".ix-ctl button, .pr-ctl button")].filter(whole).length,
            actions: [...bar.querySelectorAll(".pane-actions button")].filter(whole).length >= 2,
            oneLine: inBar.height <= 46,
            rows: seen.length,
          };
        }, want.row);
      const seen = async () => {
        const { rows, ...bar } = await look();
        return { ...bar, rows: Math.min(rows, want.rows) };
      };
      await expect.poll(seen, { message: `${id} at ${width}` }).toEqual({ count: true, tallies: want.tallies, filters: want.filters, actions: true, oneLine: true, rows: want.rows });
    }
  }
});

test("keeps every count on a pull request pane folded to a rail, its building workers too", async ({ page, isMobile }) => {
  test.skip(isMobile, "the phone folds no pane");
  const tree = loadTree();
  for (const t of tree) if (["ledger#102", "themes#121"].includes(t.label)) Object.assign(t, { pr: null, workers: t.workers.map(({ pr: _, ...w }) => w) });
  await open(page, loadBoard(ASKS, tree));
  const prs = pane(page, "prs");
  await expect(prs.locator('[data-tally="working"]')).toHaveCount(0);
  await prs.getByRole("button", { name: "Collapse PRs in progress" }).click();
  await expect(prs).toHaveAttribute("data-folded", "width");
  await expect(prs.getByRole("heading", { name: "PRs in progress" })).toBeAttached();
  for (const height of [700, 800, 1000]) {
    await page.setViewportSize({ width: 1440, height });
    const whole = () =>
      prs.evaluate((el) => {
        const room = el.getBoundingClientRect();
        return [...el.querySelectorAll(".pane-count, [data-tally]")]
          .filter((x) => {
            const at = x.getBoundingClientRect();
            return at.width > 0 && at.left >= room.left && at.right <= room.right && at.bottom <= room.bottom;
          })
          .map((x) => x.getAttribute("title") ?? x.textContent);
      });
    await expect.poll(whole, { message: `at ${height}` }).toEqual(["15", "1 failing", "3 need you", "2 workers building"]);
  }
});

test("gives the phone the numbers the desktop headers give", async ({ page, isMobile }) => {
  test.skip(isMobile, "one page shows both layouts");
  await page.setViewportSize({ width: 1440, height: 1000 });
  await open(page);
  const { initiatives, ...desktop } = await desktopHeads(page);
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(page.locator(".phone-bar")).toBeVisible();
  const { initiatives: active, ...phone } = await phoneHeads(page);
  expect(phone).toEqual(desktop);
  expect(active.tallies).toEqual(initiatives.tallies);

  const readings = page.getByRole("group", { name: "Whole board" });
  const { blocker = 0, decision = 0 } = phone.needs.tallies;
  expect(blocker + decision).toBe(phone.needs.n);
  await expect(readings).toContainText(new RegExp(`^${blocker} blockers? ?${decision} decisions?`));
  for (const width of [320, 360, 390]) {
    await page.setViewportSize({ width, height: 844 });
    expect(await readings.evaluate((el) => new Set([...el.children].map((c) => c.getBoundingClientRect().top)).size), `${width}`).toBe(1);
  }
});

test("says how many workers run and how many issues are in progress and how many more fit", async ({ page, isMobile }) => {
  await open(page);
  const cap = page.getByRole("button", { name: /^Capacity:/ });
  const { activeRunningWorkers, slotsUsed, slotsFree } = BOARD.capacity;
  await expect(cap).toHaveAccessibleName(`Capacity: ${activeRunningWorkers} workers running · ${slotsUsed} issues in progress · ${slotsFree} below ticket cap`);
  if (!isMobile) await expect(pane(page, "issues").locator(".pane-count")).toHaveText(String(slotsUsed));
  await cap.click();
  await expect(page.getByRole("group", { name: "Capacity details" }).getByRole("heading").first()).toHaveText(`Room for ${slotsFree} more tickets`);
});

test("keeps the phone's status line one line when the board goes stale, in any font", async ({ page, isMobile }) => {
  test.skip(!isMobile, "the desktop line gives up other parts first");
  await page.clock.setFixedTime(new Date());
  await pinFonts(page);
  await serveBoard(page, BOARD);
  const push = await liveStream(page, BOARD);
  let down = false;
  await page.route(/\/api\/flow$/, (route) => route.fulfill(down ? { status: 502, json: { error: "GitHub is down" } } : { status: 200, json: loadFlow() }));
  await page.goto("./#queue");
  const line = page.locator(".tele");
  const cap = page.getByRole("button", { name: /^Capacity:/ });
  await expect(cap).toBeVisible();

  const heights = async () => {
    const out: Record<string, number> = {};
    for (const spacing of [0, 0.4, 0.8])
      for (const width of [320, 360, 390, 430]) {
        await page.evaluate((px) => {
          const wider = new CSSStyleSheet();
          wider.replaceSync(`.tele, .tele * { letter-spacing: ${px}px !important; }`);
          document.adoptedStyleSheets = [wider];
        }, spacing);
        await page.setViewportSize({ width, height: 844 });
        await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
        out[`${width} +${spacing}`] = (await line.boundingBox())!.height;
      }
    return out;
  };

  const fresh = await heights();
  expect(new Set(Object.values(fresh)).size).toBe(1);
  down = true;
  await push({ ...BOARD, rev: BOARD.rev + 1 });
  await expect(line.getByText("Stale", { exact: true })).toBeVisible();
  expect(await heights()).toEqual(fresh);
  await expect(cap).toHaveAccessibleName(/ issues in progress · \d+ below ticket cap$/);
});
