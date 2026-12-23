import { expect, test, type Locator, type Page } from "@playwright/test";
import { FakeLayouts, holdStream, pane, phoneSection, pinFonts, sectionSheet, serveBoard } from "./board";
import { asksFor, loadBoard, loadFlow, URGENT } from "./load";

type Counts = Record<string, number>;

const BOARD = loadBoard(asksFor(6, [URGENT]));

async function open(page: Page) {
  await page.clock.setFixedTime(new Date());
  await pinFonts(page);
  await serveBoard(page, BOARD, new FakeLayouts("stacked-dispatch"));
  await page.route(/\/api\/flow$/, (route) => route.fulfill({ status: 200, json: loadFlow() }));
  await holdStream(page, BOARD);
  await page.goto("./#dispatch");
  await expect(page.locator("main")).toBeVisible();
}

const tallies = (root: Locator): Promise<Counts> =>
  root.locator("[data-tally]").evaluateAll((els) =>
    els.reduce<Record<string, number>>((all, el) => {
      const tone = (el as HTMLElement).dataset.tally!;
      return { ...all, [tone]: (all[tone] ?? 0) + Number(el.querySelector(".num")!.textContent) };
    }, {}),
  );

const nonZero = (counts: Counts) => Object.fromEntries(Object.entries(counts).filter(([, n]) => n > 0));

async function marked(rows: Locator, by: Record<string, string>): Promise<Counts> {
  const out: Counts = {};
  for (const [tone, selector] of Object.entries(by)) out[tone] = await rows.filter({ has: rows.page().locator(selector) }).count();
  return nonZero(out);
}

async function below(page: Page) {
  const initiatives = await pane(page, "initiatives")
    .locator("[data-init]")
    .evaluateAll((els) =>
      Object.fromEntries(els.map((el) => [(el as HTMLElement).dataset.init!, el.querySelector(".ini-c-health .mark-line, .ini-inv-why .mark-line")?.textContent?.trim() ?? ""])),
    );
  return initiatives;
}

async function unfold(root: Locator, head: string) {
  const folded = root.locator(`${head}[aria-expanded="false"]`);
  for (let left = await folded.count(); left; left -= 1) await folded.first().click();
  await expect(folded).toHaveCount(0);
}

const inState = (said: Record<string, string>): Counts => {
  const words = Object.values(said);
  const starts = (word: string) => words.filter((w) => w.startsWith(word)).length;
  return nonZero({ blocker: starts("Blocked"), gate: starts("Needs you"), stalled: starts("Stalled") });
};

test("counts each kind of work once, the same in every header and in the rows below it", async ({ page, isMobile }) => {
  if (!isMobile) await page.setViewportSize({ width: 1440, height: 3000 });
  await open(page);
  const heads: Record<string, { n: string; tallies: Counts }> = {};
  const ids = { needs: "Needs you", initiatives: "Initiatives", issues: "Issues", prs: "PRs" } as const;
  if (isMobile) {
    const readings = page.getByRole("group", { name: "Whole board" });
    for (const width of [320, 360, 390]) {
      await page.setViewportSize({ width, height: 844 });
      expect(await readings.evaluate((el) => new Set([...el.children].map((c) => c.getBoundingClientRect().top)).size), `${width}`).toBe(1);
    }
    const sheet = await sectionSheet(page);
    for (const [id, name] of Object.entries(ids)) {
      const tab = sheet.getByRole("tab", { name: new RegExp(`^${name}`) });
      heads[id] = { n: (await tab.locator(":scope > .num").innerText()).trim(), tallies: await tallies(tab) };
    }
    await sheet.getByRole("button", { name: "Done" }).click();
    await expect(sheet).toBeHidden();
    const { blocker = 0, gate = 0 } = heads.needs!.tallies;
    expect(blocker + gate).toBe(Number(heads.needs!.n));
    await expect(readings).toContainText(new RegExp(`^${blocker} blockers? ?${gate} decisions?`));
  } else {
    for (const id of Object.keys(ids)) {
      const bar = pane(page, id).locator(".pane-bar");
      heads[id] = { n: (await bar.locator(".pane-count").innerText()).trim(), tallies: await tallies(bar) };
    }
  }
  const show = async (name: string) => (isMobile ? phoneSection(page, new RegExp(`^${name}`)) : undefined);

  const due = page.locator("#vtab-dispatch .vtab-n, #vtab-dispatch .num").first();
  if (await due.count()) await expect(due).toHaveText(heads.needs!.n);
  expect(heads.needs!.n).toBe("7");

  await show("Initiatives");
  await expect(pane(page, "initiatives").locator("[data-init]").first()).toBeVisible();
  expect(inState(await below(page))).toEqual(heads.initiatives!.tallies);

  await show("Issues");
  await unfold(pane(page, "issues"), ".ix-hd");
  const issues = pane(page, "issues").locator(".ix-row[data-key]");
  await expect(issues).toHaveCount(Number(heads.issues!.n));
  expect(await marked(issues, { blocker: '.ix-mk:not([data-lent]) [data-mark="fail"]', gate: '.ix-mk:not([data-lent]) [data-mark="need"]', stalled: '.ix-silent[data-stalled]' })).toEqual(heads.issues!.tallies);
  const asked = (heads.issues!.tallies.blocker ?? 0) + (heads.issues!.tallies.gate ?? 0);
  expect(asked).toBeLessThanOrEqual(Number(heads.needs!.n));

  await show("PRs");
  const prs = pane(page, "prs");
  await unfold(prs, ".pr-hd");
  const rows = prs.locator('.pr-row[data-key^="pr:"]');
  await expect(rows).toHaveCount(Number(heads.prs!.n));
  expect(await rows.filter({ has: page.getByRole("button", { name: /View the decision for/ }) }).count()).toBe(heads.prs!.tallies.gate ?? 0);
  await expect(prs.getByRole("button", { name: /^All,/ }).locator(".pr-seg-n")).toHaveCount(0);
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
