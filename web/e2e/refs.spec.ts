import { expect, test, type Page } from "@playwright/test";
import { boardState, gateCards, liveStream, pane, searchBox, serveBoard, watchCsp } from "./board";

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

test("draws board reference tokens on a Needs you card and shows the ticket's row from its chip", async ({ page }) => {
  const [card] = gateCards(1);
  const state = {
    ...boardState([{ ...card, text: "Merge [[pr:widgets#81]] once [[ticket:widgets#14]] lands?" }]),
    tree: [
      {
        thread: "th-14",
        label: "widgets#14",
        issue: "acme/widgets#14",
        repo: "acme/widgets",
        title: "Port the exporter",
        status: "running",
        done: false,
        link: "https://app.t3.codes/threads/p/th-14",
        workers: [],
        pr: { url: "https://github.com/acme/widgets/pull/81", number: 81, state: "open", verdict: "review" },
      },
    ],
  };
  await serveBoard(page, state);
  await page.goto("./");
  const tile = pane(page, "needs").locator("article.nc").first();
  await expect(tile).toContainText("Merge #81 once widgets#14 lands?");
  await expect(tile).not.toContainText("[[");
  await expect(tile.getByRole("link", { name: /^Open PR #81, / })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/81");
  const chip = tile.locator('[data-ref="ticket"]');
  await expect(chip.getByRole("link", { name: "Open thread widgets#14, running" })).toBeVisible();
  const go = chip.getByRole("button", { name: "Show widgets#14 in Issues in progress" });
  await expect.poll(() => go.evaluate((el) => getComputedStyle(el, "::before").maskImage)).toContain("data:image/svg+xml");
  await go.click();
  await expect(pane(page, "issues").locator('.ix-row[data-thread="th-14"] .ix-t')).toBeFocused();
});

test("a ticket chip shows a done or settled ticket's row in Finished", async ({ page }) => {
  const [card] = gateCards(1);
  const done = { thread: "th-16", label: "widgets#16", issue: "acme/widgets#16", repo: "acme/widgets", title: "Trim the logs", status: "done", done: true, workers: [] };
  const settled = { thread: "th-5", label: "widgets#5", issue: "acme/widgets#5", repo: "acme/widgets", title: "Fix the export", status: "done", done: true, workers: [], settledIso: "2026-12-01T09:00:00Z" };
  const state = {
    ...boardState([{ ...card, text: "After [[ticket:widgets#16]] and [[ticket:widgets#5]]?" }]),
    tree: [done],
    settled: { tickets: [settled], asks: [] },
  };
  await serveBoard(page, state);
  await page.goto("./");
  const tile = pane(page, "needs").locator("article.nc").first();
  await tile.getByRole("button", { name: "Show widgets#5 in Finished, Settled" }).click();
  await expect(pane(page, "finished").locator('.fin-settled[data-thread="th-5"] .fin-t')).toBeFocused();
  await expect(page).toHaveURL(/#activity-settled$/);
  await page.goto("./#dispatch");
  await pane(page, "needs").locator("article.nc").first().getByRole("button", { name: "Show widgets#16 in Finished, Done" }).click();
  await expect(pane(page, "finished").locator('.fin-row[data-thread="th-16"] .fin-t')).toBeFocused();
  await expect(page).toHaveURL(/#activity$/);
});

test("a card chip in an Ask answer takes the answer to the card's own tile and sends nothing by itself", async ({ page }) => {
  const [card] = gateCards(1);
  const state = {
    ...boardState([card]),
    service: { undoSecs: 1 },
    asks: [{ id: "a1", question: "What waits on me?", status: "answered", at: "2026-12-02T10:00:00Z", answer: "Only [[card:c0]] waits." }],
  };
  await page.route(/\/api\/state/, (route) => route.fulfill({ status: 200, json: state }));
  await liveStream(page, state);
  await page.route(/\/api\/models$/, (route) => route.fulfill({ status: 200, json: { instanceLabels: {}, projects: [], trackers: {}, repoOverrides: [] } }));
  const answers: unknown[] = [];
  await page.route(/\/api\/cards\/[^/]+\/answer$/, (route) => {
    answers.push(route.request().postDataJSON());
    return route.fulfill({ status: 200, json: { ok: true } });
  });
  await page.goto("./");
  await page.keyboard.press("a");
  const drawer = page.getByRole("dialog", { name: "Ask your agent" });
  const chip = drawer.locator('[data-ref="card"]');
  await expect(chip).toContainText("c0");
  await chip.getByRole("button", { name: "Show the merge answer on c0 widgets#10" }).click();
  await expect(drawer).toHaveCount(0);
  const tile = pane(page, "needs").locator("article.nc").first();
  const merge = tile.getByRole("button", { name: "merge, reply to c0 widgets#10" });
  await expect(merge).toBeFocused();
  await page.waitForTimeout(1500);
  expect(answers).toEqual([]);
  await page.keyboard.press("Enter");
  await expect(tile).toContainText("Sending “merge” to widgets#10");
  await expect.poll(() => answers).toEqual([expect.objectContaining({ text: "merge" })]);
});

test("a chip in Full message closes the dialog before it shows the ticket's row", async ({ page }) => {
  const [card] = gateCards(1);
  const text = "Wait for [[ticket:widgets#14]] first?";
  const state = {
    ...boardState([{ ...card, text }]),
    tree: [{ thread: "th-14", label: "widgets#14", issue: "acme/widgets#14", repo: "acme/widgets", title: "Port the exporter", status: "running", done: false, workers: [] }],
  };
  await serveBoard(page, state);
  await page.route(/\/api\/msg\//, (route) => route.fulfill({ status: 200, json: { body: text, from: "thread-0" } }));
  await page.route(/\/api\/cards\/[^/]+\/context$/, (route) => route.fulfill({ status: 200, json: { thread: "thread-0", message: "" } }));
  await page.goto("./");
  const tile = pane(page, "needs").locator("article.nc").first();
  await tile.getByRole("button", { name: "More for c0 widgets#10" }).click();
  await page.getByRole("menuitem", { name: "Full message for c0 widgets#10" }).click();
  const full = page.getByRole("dialog", { name: "widgets#10" });
  await expect(full).toBeVisible();
  await full.locator('[data-ref="ticket"]').first().getByRole("button", { name: "Show widgets#14 in Issues in progress" }).click();
  await expect(full).toHaveCount(0);
  await expect(pane(page, "issues").locator('.ix-row[data-thread="th-14"] .ix-t')).toBeFocused();
});

test("a chip in Full message leaves without focusing the card's button", async ({ page }) => {
  const [card] = gateCards(1);
  const text = "Wait for [[ticket:widgets#14]] first?";
  const state = {
    ...boardState([{ ...card, text }]),
    tree: [{ thread: "th-14", label: "widgets#14", issue: "acme/widgets#14", repo: "acme/widgets", title: "Port the exporter", status: "running", done: false, workers: [] }],
  };
  await serveBoard(page, state);
  await page.route(/\/api\/msg\//, (route) => route.fulfill({ status: 200, json: { body: text, from: "thread-0" } }));
  await page.route(/\/api\/cards\/[^/]+\/context$/, (route) => route.fulfill({ status: 200, json: { thread: "thread-0", message: "" } }));
  await page.goto("./");
  const opener = pane(page, "needs").locator("article.nc").first().getByRole("button", { name: "Open full message" });
  await opener.click();
  const full = page.getByRole("dialog", { name: "widgets#10" });
  await expect(full).toBeVisible();
  await opener.evaluate((el) => {
    const w = window as unknown as { refocused: number };
    w.refocused = 0;
    el.addEventListener("focus", () => (w.refocused += 1));
  });
  await full.locator('[data-ref="ticket"]').first().getByRole("button", { name: "Show widgets#14 in Issues in progress" }).click();
  await expect(full).toHaveCount(0);
  await expect(pane(page, "issues").locator('.ix-row[data-thread="th-14"] .ix-t')).toBeFocused();
  expect(await page.evaluate(() => (window as unknown as { refocused: number }).refocused)).toBe(0);
});

const models = { instanceLabels: {}, projects: [], trackers: {}, repoOverrides: [] };
const doneTicket = (n: number, over: Record<string, unknown> = {}) => ({ thread: `th-${n}`, label: `widgets#${n}`, issue: `acme/widgets#${n}`, repo: "acme/widgets", title: `Ticket ${n}`, status: "done", done: true, workers: [], ...over });
const drawerGone = (page: Page) => expect.poll(() => page.evaluate(() => (window.history.state as Record<string, unknown> | null)?.inspanDrawer ?? false)).toBe(false);

test("a ticket chip in Ask lands on the other Finished tab and stays there once the drawer's entry is gone", async ({ page }) => {
  const state = {
    ...boardState([]),
    tree: [doneTicket(16)],
    settled: { tickets: [doneTicket(5, { settledIso: "2026-12-01T09:00:00Z" })], asks: [] },
    asks: [{ id: "a1", question: "Where are they?", status: "answered", at: "2026-12-02T10:00:00Z", answer: "See [[ticket:widgets#5]] and [[ticket:widgets#16]]." }],
  };
  await serveBoard(page, state);
  await page.route(/\/api\/models$/, (route) => route.fulfill({ status: 200, json: models }));
  await page.goto("./#activity");
  const fin = pane(page, "finished");
  await expect(fin.locator('.fin-row[data-thread="th-16"]')).toBeVisible();
  await page.keyboard.press("a");
  await page.getByRole("dialog", { name: "Ask your agent" }).getByRole("button", { name: "Show widgets#5 in Finished, Settled" }).click();
  const settled = fin.locator('.fin-settled[data-thread="th-5"] .fin-t');
  await expect(settled).toBeFocused();
  await drawerGone(page);
  await page.waitForTimeout(300);
  await expect(settled).toBeFocused();
  await expect(page).toHaveURL(/#activity-settled$/);
  await page.keyboard.press("a");
  await page.getByRole("dialog", { name: "Ask your agent" }).getByRole("button", { name: "Show widgets#16 in Finished, Done" }).click();
  const done = fin.locator('.fin-row[data-thread="th-16"] .fin-t');
  await expect(done).toBeFocused();
  await drawerGone(page);
  await page.waitForTimeout(300);
  await expect(done).toBeFocused();
  await expect(page).toHaveURL(/#activity$/);
});

test("a ticket chip shows a settled row that Finished was holding back as new", async ({ page }) => {
  const ask = { id: "a1", question: "Is it done?", answer: "Yes, [[ticket:widgets#7]] is done.", settledIso: "2026-12-02T10:00:00Z" };
  const before = { ...boardState([]), tree: [doneTicket(7)], settled: { tickets: [], asks: [ask] } };
  await page.route(/\/api\/state/, (route) => route.fulfill({ status: 200, json: before }));
  const emit = await liveStream(page, before);
  await page.route(/\/api\/models$/, (route) => route.fulfill({ status: 200, json: models }));
  await page.goto("./#activity-settled");
  const fin = pane(page, "finished");
  const row = fin.locator(".fin-ask").first();
  await row.getByRole("button", { name: "Show widgets#7 in Finished, Done" }).focus();
  await emit({ ...before, tree: [], settled: { tickets: [doneTicket(7, { settledIso: "2026-12-02T11:00:00Z" })], asks: [ask] } });
  await expect(fin.getByRole("button", { name: "Show 1 new in Settled" })).toBeVisible();
  await row.getByRole("button", { name: "Show widgets#7 in Finished, Settled" }).click();
  await expect(fin.locator('.fin-settled[data-thread="th-7"] .fin-t')).toBeFocused();
});

test("a newer ticket jump wins over an older one still looking for its row", async ({ page }) => {
  const [card] = gateCards(1);
  const live = (n: number, repo: string) => ({ thread: `th-${n}`, label: `${repo.split("/")[1]}#${n}`, issue: `${repo}#${n}`, repo, title: `Ticket ${n}`, status: "running", done: false, workers: [] });
  const state = {
    ...boardState([{ ...card, ticket: "th-99", label: "gizmo#99", text: "Is [[ticket:widgets#14]] blocking [[ticket:gizmo#30]]?" }]),
    tree: [live(14, "acme/widgets"), live(30, "acme/gizmo")],
  };
  await serveBoard(page, state);
  await page.goto("./");
  await (await searchBox(page)).fill("gizmo");
  const tile = pane(page, "needs").locator("article.nc").first();
  await expect(tile.getByRole("button", { name: "Show gizmo#30 in Issues in progress" })).toBeVisible();
  await tile.evaluate((el) => {
    for (const name of ["Show widgets#14 in Issues in progress", "Show gizmo#30 in Issues in progress"]) el.querySelector<HTMLButtonElement>(`button[aria-label="${name}"]`)?.click();
  });
  const row = pane(page, "issues").locator('.ix-row[data-thread="th-30"] .ix-t');
  await expect(row).toBeFocused();
  await page.waitForTimeout(800);
  await expect(row).toBeFocused();
  await expect(page.getByText("widgets#14 is hidden by the filter.")).toHaveCount(0);
});

test("a chip in the inspector closes it before it shows the ticket's row", async ({ page }) => {
  const filed = {
    id: "n1",
    url: "https://github.com/acme/widgets/issues/30",
    repo: "acme/widgets",
    number: 30,
    label: "widgets#30",
    title: "Split the exporter",
    note: "Follows [[ticket:widgets#14]].",
    thread: "th-a",
    threadLink: null,
    threadTitle: null,
    at: "2026-12-02T10:00:00Z",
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
  };
  const state = {
    ...boardState([]),
    tree: [{ thread: "th-14", label: "widgets#14", issue: "acme/widgets#14", repo: "acme/widgets", title: "Port the exporter", status: "running", done: false, workers: [] }],
    newIssues: [filed],
  };
  await serveBoard(page, state);
  await page.goto("#issues");
  await pane(page, "newIssues").locator('.ni-row[data-key="n1"] .ni-t').click();
  const insp = page.getByRole("dialog", { name: /Split the exporter/ });
  await insp.getByRole("button", { name: "Show widgets#14 in Issues in progress" }).click();
  await expect(insp).toHaveCount(0);
  await expect(pane(page, "issues").locator('.ix-row[data-thread="th-14"] .ix-t')).toBeFocused();
});
