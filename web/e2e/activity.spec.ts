import { expect, test, type Page, type Request } from "@playwright/test";
import { blurWindow, boardState, contrast, FakeLayouts, fromMenu, gateCards, liveStream, pane, serveBoard, serveLayouts, watchCsp } from "./board";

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

function ticket(n: number, extra: Record<string, unknown> = {}) {
  return {
    thread: `th-${n}`,
    label: `widgets#${n}`,
    issue: `acme/widgets#${n}`,
    repo: "acme/widgets",
    title: `Ticket ${n}`,
    status: "idle",
    done: false,
    workers: [],
    upAt: ago(10),
    lastProgressAt: ago(10),
    link: `https://app.t3.codes/threads/p/th-${n}`,
    ...extra,
  };
}

function ev(handle: string, label: string, n: number, head: string, mins: number, activity?: string) {
  return {
    handle,
    label,
    ticket: `th-${n}`,
    ticketLabel: `widgets#${n}`,
    head,
    kind: "note",
    ...(activity ? { activity } : {}),
    iso: ago(mins),
    at: "10:00",
    repo: "acme/widgets",
  };
}

const FEED = [
  ev("m3", "widgets#12 PR 1/2", 12, "PR 1/2 checks green on [[pr:widgets#81]]", 2, "review"),
  ev("m2", "widgets#12 PR 1/2", 12, "review started", 5),
  ev("m1", "widgets#9", 9, "built the parser", 9),
];

function state(over: Record<string, unknown> = {}) {
  const base = boardState();
  return {
    ...base,
    tree: [ticket(12, { done: true, title: "Add retry", pr: { url: "https://github.com/acme/widgets/pull/81", number: 81, state: "merged" } }), ticket(13, { done: true, title: "Wire export" }), ticket(9, { status: "running" })],
    feed: FEED,
    asks: [{ id: "a1", question: "Is CI green?", status: "answered", answer: "Yes." }],
    settled: {
      tickets: [{ ...ticket(5, { title: "Old work", done: true }), settledIso: ago(90), settledAt: "08:30" }],
      asks: [{ id: "a2", question: "How do I deploy?", answer: "Use the **tag** workflow.\nThen watch CI.", link: "https://app.t3.codes/threads/p/th-a2" }],
    },
    counts: { cards: 0, tickets: 3, running: 1, settled: 2, newIssues: 0 },
    ...over,
  };
}

async function serveActions(page: Page): Promise<Request[]> {
  const seen: Request[] = [];
  await page.route(/\/api\/(tickets\/[^/]+\/(settle|restore)|asks\/[^/]+\/(settle|restore)|settle-done)$/, (route) => {
    seen.push(route.request());
    return route.fulfill({ status: 200, json: { ok: true } });
  });
  return seen;
}

async function openActivity(page: Page) {
  await page.goto("./#activity");
  await expect(page.getByRole("tab", { name: /^Activity & Settled/ })).toHaveAttribute("aria-selected", "true");
  await expect(pane(page, "activity").locator(".af-row").first()).toBeVisible();
}

const paths = (seen: Request[]) => seen.map((r) => new URL(r.url()).pathname);

for (const theme of ["dark", "light"] as const) {
  test(`Activity sits beside Finished and reads well in ${theme}`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: theme });
    await serveBoard(page, state());
    await openActivity(page);
    const feed = pane(page, "activity");
    await expect(feed.locator(".af-row")).toHaveCount(2);
    await expect(feed.locator(".af-row").first()).toContainText("Checks green on #81");
    await expect(feed.locator(".af-row").first().locator(".af-act")).toHaveText("In review");
    await expect(feed.locator(".af-row").first().locator('.af-msg [data-ref="pr"]')).toHaveCount(1);
    await feed.getByRole("button", { name: "Show 1 earlier from PR 1/2" }).click();
    await expect(feed.locator(".af-earlier")).toContainText("Review started");
    const fin = pane(page, "finished");
    await expect(fin.getByRole("tab", { name: "Done, 2" })).toHaveAttribute("aria-selected", "true");
    await expect(fin.getByRole("list", { name: "Done tickets" }).getByRole("listitem")).toHaveCount(2);
    for (const sel of [".af-msg", ".af-sub", ".af-act", ".fin-t", ".fin-age", ".pane-summary"]) {
      expect(await contrast(page.locator(sel).first())).toBeGreaterThanOrEqual(4.5);
    }
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1)).toBe(true);
  });
}

test("reaches a quiet row's earlier updates and full message by touch", async ({ page, isMobile }) => {
  test.skip(!isMobile, "a mouse shows them on hover");
  const long = `${"checked every path in the importer and ".repeat(6)}found nothing`;
  await serveBoard(page, state({ feed: [ev("t1", "widgets#9", 9, "built the parser", 1), ev("t2", "widgets#12", 12, long, 2), ev("t3", "widgets#12", 12, "review started", 5)] }));
  await openActivity(page);
  const row = pane(page, "activity").locator(".af-row[data-quiet]");
  await expect(row).toHaveCount(1);
  const title = await row.locator(".af-name").boundingBox();
  for (const name of ["Show 1 earlier from widgets#12", "Show full update from widgets#12"]) {
    const target = await row.getByRole("button", { name }).boundingBox();
    expect(Math.min(target!.width, target!.height)).toBeGreaterThanOrEqual(44);
    expect(target!.y).toBeGreaterThanOrEqual(title!.y + title!.height - 1);
  }
  await row.getByRole("button", { name: "Show 1 earlier from widgets#12" }).click();
  await expect(row.locator(".af-earlier")).toContainText("Review started");
  await row.getByRole("button", { name: "Show full update from widgets#12" }).click();
  await expect(row.locator(".af-peek .af-msg")).toContainText("found nothing");
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1)).toBe(true);
});

test("links the latest entry to its one pending decision by thread and returns to that entry", async ({ page }) => {
  const cards = gateCards(2).map((card, i) => ({ ...card, id: `c${i}`, ticket: i ? "th-9" : "other-9", label: "widgets#9", text: "Which format?" }));
  await serveBoard(page, state({ cards }));
  await openActivity(page);
  const from = pane(page, "activity").getByRole("button", { name: "View the decision for widgets#9 in Needs you" });
  await from.click();
  await expect(page.locator('[data-card="c1"]')).toBeFocused();
  await page.goBack();
  await expect(from).toBeFocused();
});

test("names both choices only for an exact pair and opens the card without answering", async ({ page }) => {
  const cards = gateCards(2).map((card, i) => i
    ? { ...card, ticket: "th-9", label: "widgets#9", kind: "blocker", text: "Build failed.", options: ["retry", "drop"] }
    : { ...card, ticket: "th-12", label: "widgets#12" });
  await serveBoard(page, state({ cards }));
  const replies: string[] = [];
  page.on("request", (r) => {
    if (r.method() === "POST" && r.url().includes("/answer")) replies.push(r.url());
  });
  await openActivity(page);
  const feed = pane(page, "activity");
  const ask = feed.getByRole("button", { name: /Merge or hold\? View the decision for widgets#12/ });
  await expect(ask).toHaveText("Merge or hold?");
  await expect(feed.getByRole("button", { name: /Retry or drop\? View the blocker for widgets#9/ })).toHaveText("Retry or drop?");
  await ask.click();
  await expect(page.locator('[data-card="c0"]')).toBeFocused();
  expect(replies).toEqual([]);
  await page.goBack();
  await expect(ask).toBeFocused();
});

test("keeps generic navigation for a gate with more than two choices", async ({ page }) => {
  const cards = gateCards(1).map((c) => ({ ...c, ticket: "th-9", label: "widgets#9", options: ["merge", "hold", "revise"] }));
  await serveBoard(page, state({ cards }));
  await openActivity(page);
  await expect(pane(page, "activity").getByRole("button", { name: "View the decision for widgets#9 in Needs you" })).toHaveText("View decision");
});

test("never picks a decision for a thread with more than one pending request", async ({ page }) => {
  const cards = gateCards(2).map((card) => ({ ...card, ticket: "th-9", label: "widgets#9" }));
  await serveBoard(page, state({ cards }));
  await openActivity(page);
  await expect(pane(page, "activity").locator("[data-ask]")).toHaveCount(0);
});

test.describe("Activity and Finished window sizes", () => {
  test.skip(({ isMobile }) => isMobile, "resizes a desktop viewport");

  const boxes = async (page: Page) => ({
    feed: (await pane(page, "activity").boundingBox())!,
    fin: (await pane(page, "finished").boundingBox())!,
    scrolls: await page.locator(".pair").evaluate((el) => getComputedStyle(el).overflowY),
  });

  for (const [w, h, side, fixed] of [
    [1280, 720, true, true],
    [1280, 560, true, false],
    [1000, 800, false, true],
    [1000, 650, false, false],
  ] as const) {
    test(`lays out at ${w} by ${h}`, async ({ page }) => {
      await page.setViewportSize({ width: w, height: h });
      await serveBoard(page, state());
      await openActivity(page);
      const b = await boxes(page);
      if (side) expect(Math.round(b.fin.y)).toBe(Math.round(b.feed.y));
      else expect(b.fin.y).toBeGreaterThanOrEqual(b.feed.y + b.feed.height);
      expect(b.scrolls).toBe(fixed ? "hidden" : "auto");
    });
  }
});

test("Settle, Settle all done, search and Restore post to the board", async ({ page }) => {
  const seen = await serveActions(page);
  await serveBoard(page, state());
  await openActivity(page);
  const fin = pane(page, "finished");
  await fin.getByRole("button", { name: "Settle widgets#13" }).click();
  await expect.poll(() => paths(seen)).toEqual(["/api/tickets/th-13/settle"]);
  await fin.getByRole("button", { name: "Settle all done" }).click();
  await expect.poll(() => paths(seen)).toContain("/api/settle-done");
  await fin.getByRole("searchbox", { name: "Search Done and Settled" }).fill("export");
  await expect(fin.getByRole("list", { name: "Done tickets" }).getByRole("listitem")).toHaveCount(1);
  await fin.getByRole("searchbox", { name: "Search Done and Settled" }).fill("");
  await fin.getByRole("tab", { name: "Settled, 2" }).click();
  await expect(page).toHaveURL(/#activity-settled$/);
  await expect(fin.getByText("settled 1h 30m")).toBeVisible();
  await fin.getByRole("button", { name: "Restore widgets#5" }).click();
  await fin.getByRole("button", { name: 'Restore the question "How do I deploy?"' }).click();
  await expect.poll(() => paths(seen)).toEqual(expect.arrayContaining(["/api/tickets/th-5/restore", "/api/asks/a2/restore"]));
});

test("opens on the Settled tab from its link", async ({ page }) => {
  await serveBoard(page, state());
  await page.goto("./#activity-settled");
  await expect(pane(page, "finished").getByRole("tab", { name: "Settled, 2" })).toHaveAttribute("aria-selected", "true");
  await expect(pane(page, "finished").getByRole("listitem")).toHaveCount(2);
});

test("holds new activity while the list is scrolled away from the top", async ({ page }) => {
  const many = Array.from({ length: 40 }, (_, i) => ev(`m${100 - i}`, `widgets#${20 + i}`, 20 + i, `step ${i} done`, i + 1));
  const emit = await liveStream(page, state({ feed: many }));
  await serveBoard(page, state({ feed: many }));
  await openActivity(page);
  const list = pane(page, "activity").locator(".af-list");
  await list.evaluate((el) => {
    el.scrollTop = 400;
    el.dispatchEvent(new Event("scroll"));
  });
  await page.mouse.move(0, 0);
  await emit(state({ feed: [ev("m200", "widgets#9", 9, "opened PR 90", 0), ...many] }));
  const show = pane(page, "activity").getByRole("button", { name: "Show 1 new in Activity" });
  await expect(show).toBeVisible();
  await expect(list.locator('.af-row[data-key="m200"]')).toHaveCount(0);
  await show.click();
  await expect(list.locator(".af-row").first()).toHaveAttribute("data-key", "m200");
  await expect(list.locator(".af-row").first()).toBeFocused();
});

test("keeps Activity updating once the window loses focus with the pointer and focus left in it", async ({ page, isMobile }) => {
  test.skip(isMobile, "the phone has no hover and no second window");
  const emit = await liveStream(page, state());
  await serveBoard(page, state());
  await openActivity(page);
  const feed = pane(page, "activity");
  await feed.locator(".af-row").first().hover();
  await feed.locator(".af-row button").first().focus();
  await blurWindow(page);
  await emit(state({ feed: [ev("m200", "widgets#9", 9, "opened PR 90", 0), ...FEED] }));
  await expect(feed.locator(".af-row").first()).toHaveAttribute("data-key", "m200");
  await expect(feed.getByRole("button", { name: "Show 1 new in Activity" })).toHaveCount(0);
});

test("keeps Finished updating once the window loses focus with the pointer and focus left in it", async ({ page, isMobile }) => {
  test.skip(isMobile, "the phone has no hover and no second window");
  const emit = await liveStream(page, state());
  await serveBoard(page, state());
  await openActivity(page);
  const fin = pane(page, "finished");
  await expect(fin.locator('.fin-row[data-thread="th-12"]')).toBeVisible();
  await fin.locator('.fin-row[data-thread="th-12"]').hover();
  await fin.locator('.fin-row[data-thread="th-12"] button').first().focus();
  await blurWindow(page);
  const base = state();
  await emit({ ...base, tree: [...base.tree, ticket(14, { done: true, title: "Fresh finish" })] });
  await expect(fin.locator('.fin-row[data-thread="th-14"]')).toBeVisible();
  await expect(fin.getByRole("button", { name: /^Show 1 new in / })).toHaveCount(0);
});

test.describe("docking", () => {
  test.skip(({ isMobile }) => isMobile, "Edit Layout runs at desktop width");

  test("docks Triage, Activity and Launch routing on the workbench and brings them back after reload", async ({ page }) => {
    await page.setViewportSize({ width: 1600, height: 1000 });
    const layouts = await serveLayouts(page, new FakeLayouts());
    await serveBoard(page, state());
    await page.route(/\/api\/board\/layouts/, (route) => layouts.handle(route));
    await page.goto("./#dispatch");
    await expect(page.getByRole("heading", { name: "Needs you" })).toBeVisible();
    await expect(pane(page, "activity")).toHaveCount(0);
    await fromMenu(page, "Edit layout");
    const dock = page.getByRole("group", { name: "Dock panes from other views" });
    for (const name of ["Activity", "Triage", "Launch routing"]) {
      await dock.getByRole("button", { name }).click();
      await expect(dock.getByRole("button", { name })).toHaveAttribute("aria-pressed", "true");
    }
    await expect(pane(page, "activity")).toBeVisible();
    await expect(pane(page, "newIssues")).toBeAttached();
    await expect(pane(page, "routing")).toBeAttached();
    await expect.poll(() => Object.keys((layouts.buckets.get("desktop")?.layout as { panels?: object } | undefined)?.panels ?? {}).sort()).toEqual([
      "activity",
      "initiatives",
      "issues",
      "needs",
      "newIssues",
      "prs",
      "routing",
    ]);
    await page.getByRole("button", { name: "Save preset" }).click();
    await page.getByRole("textbox", { name: "Preset name" }).fill("With activity");
    await page.getByRole("button", { name: "Save", exact: true }).click();
    await expect.poll(() => [...layouts.presets.values()].map((p) => p.name)).toEqual(["With activity"]);
    await page.getByRole("button", { name: "Done", exact: true }).click();

    await page.reload();
    await expect(page.getByRole("heading", { name: "Needs you" })).toBeVisible();
    await expect(pane(page, "activity")).toBeAttached();
    await expect(pane(page, "routing")).toBeAttached();
    await expect(pane(page, "activity").locator(".af-row").first()).toContainText("Checks green");

    await fromMenu(page, "Edit layout");
    await page.getByLabel("Presets").selectOption("stacked-dispatch");
    await expect(pane(page, "activity")).toHaveCount(0);
    await page.getByLabel("Presets").selectOption({ label: "With activity" });
    await expect(pane(page, "activity")).toBeAttached();
  });
});
