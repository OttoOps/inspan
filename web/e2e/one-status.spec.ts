import { expect, test, type Browser, type Page } from "@playwright/test";
import { FakeLayouts, holdStream, phoneSection, pinFonts, serveBoard } from "./board";
import { asksFor, INITIATIVES, loadBoard, loadFlow, loadTree, STALLED } from "./load";

type Said = Record<string, { status: string; why: string }>;

const LANE: Record<string, RegExp> = {
  moving: /^Advancing$/,
  blocked: /^Blocked/,
  stalled: /^Stalled/,
  needs: /^Needs you$/,
  waiting: /^(Waiting|Idle|Ready|Paused|Snoozed|Status unconfirmed)$/,
  done: /^Completed$/,
};

const NOW = new Date();
const FAILED_BESIDE_RUNNING = "run-search";
const ONLY_WAITING = "track:billing";

function savedBoard() {
  const waiting = new Set(INITIATIVES.find((i) => i.id === ONLY_WAITING)!.threads);
  const tree = loadTree().map((t) => (waiting.has(t.thread) ? { ...t, status: "waiting", workers: [], pr: null } : t));
  return loadBoard(asksFor(1), tree);
}

function flowWithNodes() {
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

async function open(page: Page, board: object, flow: object, preset: "glance" | "stacked-dispatch") {
  await page.clock.setFixedTime(NOW);
  await pinFonts(page);
  await serveBoard(page, board, new FakeLayouts(preset));
  await page.route(/\/api\/flow$/, (route) => route.fulfill({ status: 200, json: flow }));
  await holdStream(page, board);
  await page.goto(new URL("./#dispatch", test.info().project.use.baseURL).href);
  await expect(page.locator("main")).toBeVisible();
}

const view = (page: Page, name: string) => page.getByRole("tab", { name: new RegExp(`^${name}`) }).first().click();

const read = (page: Page, rows: string, status: string, why: string) =>
  page.locator(rows).evaluateAll(
    (els, at) =>
      Object.fromEntries(
        els.map((el) => {
          const said = (selector: string) => {
            const part = el.querySelector(selector);
            return (part?.getAttribute("title") ?? part?.textContent ?? "").replace(/\s+/g, " ").trim();
          };
          const d = (el as HTMLElement).dataset;
          return [d.init ?? d.group ?? "", { status: said(at.status), why: said(at.why) }];
        }),
      ),
    { status, why },
  ) as Promise<Said>;

async function readIssues(page: Page): Promise<Said> {
  return page.locator(".ix-group[data-group]:has(.ix-hd-s)").evaluateAll((els) =>
    Object.fromEntries(
      els.map((el) => {
        const status = el.querySelector<HTMLElement>(".ix-hd-s")!;
        return [(el as HTMLElement).dataset.group ?? "", { status: status.textContent?.replace(/\s+/g, " ").trim() ?? "", why: status.title }];
      }),
    ),
  );
}

async function readInspector(page: Page, ids: string[]): Promise<Said> {
  const said: Said = {};
  for (const id of ids) {
    const row = page.locator(`[data-pane="initiatives"] [data-init="${id}"]`);
    const project = row.locator(".ini-project");
    if (await project.count()) await project.click();
    else await row.getByRole("button", { name: /^Inspect / }).click();
    await expect(row).toHaveAttribute("data-inspected", "true");
    const status = page.locator(".insp-zhead .mark-line");
    await expect(status).toBeVisible();
    const why = page.locator(".insp-zwhy");
    said[id] = { status: (await status.innerText()).replace(/\s+/g, " ").trim(), why: (await why.count()) ? (await why.innerText()).trim() : "" };
    await page.keyboard.press("Escape");
  }
  return said;
}

async function readGlance(browser: Browser, board: object, flow: object, isMobile: boolean) {
  const own = await browser.newContext({ viewport: isMobile ? { width: 390, height: 844 } : { width: 1440, height: 1400 } });
  const page = await own.newPage();
  await open(page, board, flow, "glance");
  if (isMobile) await phoneSection(page, "Glance");
  const lanes: Record<string, { state: string; why: string }> = {};
  const filters = page.getByRole("group", { name: "Filter by initiative status" });
  await expect(filters).toBeVisible();
  const states = await filters.locator("button:not([aria-disabled])").evaluateAll((els) => els.map((el) => (el as HTMLElement).dataset.state ?? ""));
  for (const state of states) {
    await filters.locator(`button[data-state="${state}"]`).click();
    await expect(page.locator(`.pg-groups[data-filtered="${state}"]`)).toBeVisible();
    const shown = await page.locator(".pg-work[data-work]").evaluateAll((els) =>
      els.map((el) => {
        const why = el.querySelector(".pg-why")!.cloneNode(true) as HTMLElement;
        for (const extra of why.querySelectorAll(".sr, .pg-running")) extra.remove();
        const { work = "", state = "" } = (el as HTMLElement).dataset;
        return [work, { state, why: why.textContent?.trim() ?? "" }] as const;
      }),
    );
    Object.assign(lanes, Object.fromEntries(shown));
    await page.getByRole("button", { name: "Clear status filter" }).click();
  }
  if (isMobile) await page.getByRole("button", { name: "Initiative details" }).click();
  await expect(page.locator(".ini-glance tr[data-init]").first()).toBeVisible();
  const table = await read(page, ".ini-glance tr[data-init]", ".ini-g-health .mark-line", ".none");
  await own.close();
  return { lanes, table };
}

test("gives each project the same status and reason in every view of one board", async ({ page, browser, isMobile }) => {
  const board = savedBoard();
  const flow = flowWithNodes();
  const ids = INITIATIVES.map((i) => i.id).sort();
  if (!isMobile) await page.setViewportSize({ width: 1440, height: 2400 });
  await open(page, board, flow, "stacked-dispatch");

  if (isMobile) await phoneSection(page, /^Initiatives/);
  await expect(page.locator('[data-pane="initiatives"] tr[data-init]').first()).toBeVisible();
  const dispatch = await read(page, '[data-pane="initiatives"] [data-init]', ".ini-c-health .mark-line, .ini-inv-why .mark-line", ".ini-why, .ini-inv-sub");
  expect(Object.keys(dispatch).sort()).toEqual(ids);
  for (const [id, said] of Object.entries(dispatch)) expect.soft(said, id).toEqual({ status: expect.stringMatching(/\S/), why: id === ONLY_WAITING ? "" : expect.stringMatching(/\S/) });
  expect(dispatch[FAILED_BESIDE_RUNNING]?.status).toBe("Blocked");
  expect(dispatch[ONLY_WAITING]?.status).toBe("Waiting");
  expect(dispatch[STALLED]).toEqual({ status: "Stalled 6h", why: "Cause unknown. jobs#500, silent 6h, worker PR 1/1. No note. jobs#501, silent 6h, no worker. No note." });
  await expect(page.locator('[data-pane="initiatives"]').getByText("jobs#500 (6h), jobs#501 (6h)")).toBeVisible();
  dispatch[STALLED]!.why = "No progress in 6h. Cause unknown.";

  expect.soft(await readInspector(page, ids), "Inspector").toEqual(dispatch);
  if (isMobile) await phoneSection(page, /^Issues/);
  await expect(page.locator(".ix-hd-s").first()).toBeVisible();
  expect.soft(await readIssues(page), "Issues").toEqual(dispatch);

  const { lanes, table } = await readGlance(browser, board, flow, isMobile);
  expect(Object.keys(lanes).sort()).toEqual(ids);
  for (const id of ids) {
    expect.soft(dispatch[id]?.status, `Glance lane, ${id}`).toMatch(LANE[lanes[id]!.state]!);
    expect.soft(lanes[id]!.why, `Glance reason, ${id}`).toBe(dispatch[id]?.why || dispatch[id]?.status);
    expect.soft(table[id]?.status, `Glance list, ${id}`).toBe(dispatch[id]?.status);
  }

  if (isMobile) return;
  await view(page, "Queue");
  await page.getByRole("group", { name: "Graph zoom level" }).getByRole("button", { name: /^Grouped/ }).click();
  await expect(page.locator(".gzn[data-group]").first()).toBeVisible();
  for (const fold of await page.locator('.gz-quiet-tog[aria-expanded="false"]').all()) await fold.click();
  expect.soft(await read(page, ".gzn[data-group]", ".mark-line", ".gz-why"), "Queue").toEqual(dispatch);
  const snoozed = page.locator('.gzn[data-group="epic:acme/jobs#140"]');
  await expect(snoozed.locator(".gz-why")).toHaveText(/^Next wake /);
  await snoozed.click();
  await expect(page.locator(".gz-detail")).toHaveText(dispatch["epic:acme/jobs#140"]!.why);
});
