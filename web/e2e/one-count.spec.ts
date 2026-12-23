import { expect, test, type Locator, type Page } from "@playwright/test";
import { FakeLayouts, holdStream, pane, phoneSection, pinFonts, sectionSheet, serveBoard, showEveryDecision } from "./board";
import { asksFor, loadBoard, loadFlow, URGENT } from "./load";

type Counts = Record<string, number>;

const ASKS = asksFor(6, [URGENT]) as { id: string; kind: string }[];
const BOARD = loadBoard(ASKS);
const BLOCKERS = ASKS.filter((c) => ["blocker", "error", "escalate"].includes(c.kind)).map((c) => c.id);

async function open(page: Page) {
  await page.clock.setFixedTime(new Date());
  await pinFonts(page);
  await serveBoard(page, BOARD, new FakeLayouts("stacked-dispatch"));
  await page.route(/\/api\/flow$/, (route) => route.fulfill({ status: 200, json: loadFlow() }));
  await holdStream(page, BOARD);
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

test("counts each kind of work once, the same in every header and in the rows below it", async ({ page, isMobile }) => {
  if (!isMobile) await page.setViewportSize({ width: 1440, height: 3000 });
  await open(page);
  const heads = await (isMobile ? phoneHeads(page) : desktopHeads(page));
  const show = async (id: PaneId) => (isMobile ? phoneSection(page, new RegExp(`^${PANES[id]}`)) : undefined);

  await show("needs");
  await showEveryDecision(page);
  const cards = pane(page, "needs").locator("[data-card]:not(.nc-snz)");
  await expect(cards).toHaveCount(heads.needs.n);
  const urgent = await cards.evaluateAll((els, ids) => els.filter((el) => ids.includes((el as HTMLElement).dataset.card!)).length, BLOCKERS);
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
  expect(heads.prs.tallies).toEqual(await marked(rows, { failing: '.pr-stage.s-alert, .pr-stage.s-fail', "need you": ".pr-ask" }));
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
          return [...by.values()].filter((shown) => !shown).length;
        });
        const link = initiatives.getByRole("button", { name: /^Show \d+ more initiatives?$/ });
        const said = (await link.count()) ? Number.parseInt(await link.innerText(), 10) : 0;
        if (said === hidden) seen.push(hidden);
        return said - hidden;
      })
      .toBe(0);
  }
  expect(Math.max(...seen)).toBeGreaterThan(0);
});

test("keeps the filters in the title bar beside the counts at common desktop widths", async ({ page, isMobile }) => {
  test.skip(isMobile, "desktop headers");
  await open(page);
  for (const width of [1280, 1366, 1440]) {
    await page.setViewportSize({ width, height: 800 });
    for (const [id, filters] of [["issues", ".ix-ctl"], ["prs", ".pr-ctl"]] as const) {
      await expect(pane(page, id).locator(`.pane-bar ${filters}`), `${id} at ${width}`).toBeVisible();
    }
    for (const id of Object.keys(PANES) as PaneId[]) {
      const cut = () =>
        pane(page, id).evaluate((el) => {
          const bar = el.querySelector(".pane-bar")!;
          const body = el.querySelector(".pane-body")!.getBoundingClientRect();
          const rooms = [bar, el.querySelector(".pane-summary")!].map((x) => x.getBoundingClientRect());
          const parts = [...bar.querySelectorAll(".pane-count, [data-tally] .ico, [data-tally] .num, .pane-slot button, .pane-actions button")];
          const row = el.querySelector("[data-card], [data-init], .ix-row, .pr-row, .ix-hd, .pr-hd")!.getBoundingClientRect();
          return [
            ...parts.filter((x) => {
              const at = x.getBoundingClientRect();
              const room = x.closest(".pane-summary") ? rooms[1]! : rooms[0]!;
              return at.width > 0 && (at.left < room.left - 1 || at.right > room.right + 1 || at.bottom > rooms[0]!.bottom + 1);
            }).map((x) => x.getAttribute("aria-label") ?? x.textContent),
            ...(rooms[0]!.height > 46 ? [`bar is ${rooms[0]!.height} px`] : []),
            ...(row.height && row.top >= body.top - 1 && row.bottom <= body.bottom + 1 ? [] : ["first row is cut"]),
          ];
        });
      await expect.poll(cut, { message: `${id} at ${width}` }).toEqual([]);
    }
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
  await expect(cap).toHaveAccessibleName(`Capacity: ${activeRunningWorkers} workers running · ${slotsUsed} issues in progress · room for ${slotsFree}`);
  if (!isMobile) await expect(pane(page, "issues").locator(".pane-count")).toHaveText(String(slotsUsed));
  await cap.click();
  await expect(page.getByRole("group", { name: "Capacity details" }).getByRole("heading").first()).toHaveText(`You can launch ${slotsFree} more issues`);
});
