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
    const done = fin.getByRole("tab", { name: "Done, 2" });
    await expect(done).toHaveAttribute("aria-selected", "true");
    expect(await contrast(done)).toBeGreaterThanOrEqual(4.5);
    await expect(fin.getByRole("list", { name: "Done tickets" }).getByRole("listitem")).toHaveCount(2);
    for (const sel of [".af-msg", ".af-sub", ".af-act", ".fin-t", ".fin-age", ".hl-h", ".hl-sub"]) {
      expect(await contrast(page.locator(sel).first())).toBeGreaterThanOrEqual(4.5);
    }
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1)).toBe(true);
  });
}

test("phone update arrows share a column and stay put when expanded", async ({ page, isMobile }) => {
  test.skip(!isMobile, "narrow Activity list");
  const head = "Read the source and checked the parser. ".repeat(6) + "Handled the final case.";
  const feed = [ev("a", "widgets#9", 9, head, 1), ev("b", "widgets#12", 12, head, 22)];
  await serveBoard(page, state({ feed }));
  await openActivity(page);
  const arrows = pane(page, "activity").getByRole("button", { name: /^Show full update from/ });
  await expect(arrows).toHaveCount(2);
  for (const width of [320, 390, 430]) {
    await page.setViewportSize({ width, height: 844 });
    const [first, second] = await arrows.evaluateAll(els => els.map(el => el.getBoundingClientRect().x));
    expect(first).toBeCloseTo(second!, 0);
    await arrows.first().tap();
    const close = pane(page, "activity").getByRole("button", { name: /^Collapse update from/ });
    await expect(close).toBeVisible();
    expect((await close.boundingBox())!.x).toBeCloseTo(first!, 0);
    await close.tap();
  }
});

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

test("returns from an answer to its link in the last hour, with the folded ones still open", async ({ page }) => {
  const cards = Array.from({ length: 5 }, (_, i) => ({ ...gateCards(1)[0], id: `q${i}`, ticket: `th-${30 + i}`, label: `widgets#${30 + i}`, kind: "question", text: "Which format?", at: ago(5 + i) }));
  await serveBoard(page, state({ cards }));
  await openActivity(page);
  const feed = pane(page, "activity");
  await feed.getByRole("button", { name: "Show 2 more waiting" }).click();
  const answers = feed.locator(".af-also").getByRole("button", { name: /^Answer widgets#/ });
  await expect(answers).toHaveCount(5);
  const label = (await answers.last().getAttribute("aria-label"))!;
  await answers.last().click();
  await expect(page.locator(`[data-card="q${Number(label.slice(-2)) - 30}"]`)).toBeFocused();
  await page.goBack();
  await expect(feed.getByRole("button", { name: label })).toBeFocused();
  await expect(answers).toHaveCount(5);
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
  await expect(pane(page, "activity").locator(".af-row [data-ask]")).toHaveCount(0);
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

  for (const [w, h, finished] of [
    [1440, 900, true],
    [1440, 900, false],
    [1000, 800, true],
    [1000, 650, true],
  ] as const) {
    test(`reaches the last row at ${w} by ${h} with ${finished ? "work to settle" : "nothing to settle"}`, async ({ page }) => {
      const many = Array.from({ length: 30 }, (_, i) => ev(`m${100 - i}`, `widgets#${20 + i}`, 20 + i, `step ${i} done`, i + 1));
      await page.setViewportSize({ width: w, height: h });
      await serveBoard(page, state({ feed: many, ...(finished ? null : { tree: [ticket(9, { status: "running" })], settled: { tickets: [], asks: [] }, counts: { cards: 0, tickets: 1, running: 1, settled: 0, newIssues: 0 } }) }));
      await openActivity(page);
      const last = pane(page, "activity").locator(".af-row").last();
      await last.hover();
      await expect(last).toBeInViewport({ ratio: 1 });
      if (h >= 700) await expect(pane(page, "finished").getByRole("tablist")).toBeInViewport({ ratio: 1 });
    });
  }

  test("ends the Finished rail with its last ticket", async ({ page }) => {
    const many = Array.from({ length: 30 }, (_, i) => ev(`m${100 - i}`, `widgets#${20 + i}`, 20 + i, `step ${i} done`, i + 1));
    await page.setViewportSize({ width: 1440, height: 900 });
    await serveBoard(page, state({ feed: many }));
    await openActivity(page);
    const rail = (await pane(page, "finished").boundingBox())!;
    const last = (await pane(page, "finished").locator(".fin-row").last().boundingBox())!;
    expect(rail.y + rail.height - (last.y + last.height)).toBeLessThan(24);
  });
});

test.describe("the last hour in lanes", () => {
  const moved = (kind: "merge" | "start", n: number, mins: number) => ({
    id: `${kind}:${n}`,
    kind,
    observedAt: ago(mins),
    mergedAt: kind === "merge" ? ago(mins) : null,
    pr: kind === "merge" ? { forge: "github", repo: "acme/widgets", number: n + 40, reference: `acme/widgets#${n + 40}`, url: `https://github.com/acme/widgets/pull/${n + 40}` } : null,
    tickets: [{ thread: `th-${n}`, missing: false, label: `widgets#${n}`, issue: `acme/widgets#${n}`, part: null, initiative: null, done: kind === "merge" }],
    repo: "acme/widgets",
    project: null,
  });
  const hour = (events: ReturnType<typeof moved>[]) => {
    const of = (kind: string) => ({ total: events.filter((e) => e.kind === kind).length, shown: events.filter((e) => e.kind === kind).length });
    return { status: "complete", windowMins: 60, from: ago(60), asOf: ago(0), recordedSince: ago(240), observedThrough: ago(0), staleAfter: ago(-30), gaps: [], merges: of("merge"), starts: of("start"), truncated: false, events };
  };
  const busy = (over: Record<string, unknown> = {}) => {
    const [blocker, gate] = gateCards(2, 1);
    return state({
      cards: [
        { ...blocker, id: "stuck", ticket: "th-9", label: "widgets#9", at: ago(20) },
        { ...gate, id: "merge", ticket: "th-20", label: "widgets#20", at: ago(8) },
      ],
      history: hour([moved("merge", 12, 30), moved("merge", 13, 12), moved("start", 9, 40)]),
      ...over,
    });
  };
  const openHour = async (page: Page, over: Record<string, unknown> = {}) => {
    await liveStream(page, busy(over));
    await serveBoard(page, busy(over));
    await openActivity(page);
  };
  const lane = (page: Page, name: string) => pane(page, "activity").locator(".hl-lane", { has: page.getByRole("button", { name }) });

  test("puts one mark per event in its lane and draws open work through to now", async ({ page }) => {
    await openHour(page);
    const names = pane(page, "activity").locator(".hl-name");
    await expect(names).toHaveText(["Broken1", "Merged2", "Waiting1", "Started1"]);
    for (const [name, marks, trails] of [
      ["Broken, 1", 1, 1],
      ["Merged, 2", 2, 0],
      ["Waiting, 1", 1, 1],
      ["Started, 1", 1, 0],
    ] as const) {
      await expect(lane(page, name).locator(".hl-mark")).toHaveCount(marks);
      await expect(lane(page, name).locator(".hl-wait")).toHaveCount(trails);
    }
    await expect(pane(page, "activity").getByText("Nothing failing now")).toHaveCount(0);
    const x = async (name: string, i: number) => {
      const b = (await lane(page, name).locator(".hl-mark .hl-shape").nth(i).boundingBox())!;
      return b.x + b.width / 2;
    };
    const left = async (name: string, part: string) => (await lane(page, name).locator(part).boundingBox())!.x;
    const order = [await x("Merged, 2", 0), await left("Broken, 1", ".hl-wait"), await x("Merged, 2", 1), await x("Broken, 1", 0), await x("Waiting, 1", 0)];
    expect(order).toEqual([...order].sort((a, b) => a - b));
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1)).toBe(true);
  });

  for (const theme of ["dark", "light"] as const) {
    test(`keeps lane names, counts and the clock readable in ${theme}`, async ({ page }) => {
      await page.emulateMedia({ colorScheme: theme });
      await openHour(page);
      const board = pane(page, "activity").locator(".hl-board");
      for (const kind of ["fail", "done", "need", "start"]) {
        for (const part of [".hl-word", ".hl-n"]) expect(await contrast(board.locator(`.hl-lane[data-kind="${kind}"] ${part}`))).toBeGreaterThanOrEqual(4.5);
      }
    });
  }

  test("says when nothing is failing", async ({ page }) => {
    await openHour(page, { cards: [] });
    await expect(pane(page, "activity").getByText("Nothing failing now")).toBeVisible();
    await expect(pane(page, "activity").locator(".hl-name")).toHaveText(["Merged2", "Started1"]);
  });

  test("opens a lane into its list, answers from it and shows a row", async ({ page, isMobile }) => {
    await openHour(page);
    const feed = pane(page, "activity");
    const merged = feed.getByRole("button", { name: "Merged, 2" });
    if (isMobile) expect((await merged.boundingBox())!.height).toBeGreaterThanOrEqual(44);
    await merged.click();
    const list = feed.getByRole("list", { name: "Merged" });
    await expect(list.getByRole("listitem")).toHaveCount(2);
    await expect(list.getByRole("link", { name: "Open widgets#52" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/52");
    await list.getByRole("button", { name: /^Show the row for widgets#52/ }).click();
    await expect(feed.locator('.af-row[data-key="m3"]')).toBeFocused();
    await feed.getByRole("button", { name: "Waiting, 1" }).click();
    await expect(list).toHaveCount(0);
    await feed.getByRole("list", { name: "Waiting" }).getByRole("button", { name: /^Answer widgets#20/ }).click();
    await expect(page.locator('[data-card="merge"]')).toBeFocused();
  });

  for (const [w, h] of [
    [1080, 600],
    [768, 1024],
    [641, 700],
  ] as const) {
    test(`keeps the feed in reach under a long open list at ${w} by ${h}`, async ({ page, isMobile }) => {
      test.skip(isMobile, "sets its own window size");
      await page.setViewportSize({ width: w, height: h });
      const many = Array.from({ length: 40 }, (_, i) => ev(`m${100 - i}`, `widgets#${20 + i}`, 20 + i, `step ${i} done`, i + 1));
      await openHour(page, { feed: many, cards: gateCards(12, 0).map((c, i) => ({ ...c, at: ago(i + 1) })) });
      const feed = pane(page, "activity");
      await feed.getByRole("button", { name: "Waiting, 12" }).click();
      await feed.getByRole("button", { name: "Show 4 more" }).click();
      await feed.getByRole("list", { name: "Waiting" }).getByRole("button").last().scrollIntoViewIfNeeded();
      await expect(feed.getByRole("list", { name: "Waiting" }).getByRole("button").last()).toBeInViewport({ ratio: 1 });
      const last = feed.locator(".af-row").last();
      await last.scrollIntoViewIfNeeded();
      await expect(last).toBeInViewport({ ratio: 1 });
      expect((await feed.locator(".af-list").boundingBox())!.height).toBeGreaterThanOrEqual(96);
    });
  }

  test("does not move an Answer button from under the pointer when another ask arrives", async ({ page, isMobile }) => {
    test.skip(isMobile, "the phone has no hover");
    const first = busy();
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await openActivity(page);
    const feed = pane(page, "activity");
    await feed.getByRole("button", { name: "Waiting, 1" }).click();
    const answer = feed.getByRole("list", { name: "Waiting" }).getByRole("button", { name: /^Answer widgets#20/ });
    await answer.hover();
    const at = (await answer.boundingBox())!;
    const next = { ...(first.cards as Record<string, unknown>[])[1], id: "newer", ticket: "th-21", label: "widgets#21", at: ago(0) };
    await emit(busy({ cards: [...first.cards, next] }));
    await expect(feed.getByRole("button", { name: "Waiting, 2" })).toBeVisible();
    await expect(feed.getByText("1 more since you opened this")).toBeVisible();
    expect(await answer.boundingBox()).toEqual(at);
    await answer.click();
    await expect(page.locator('[data-card="merge"]')).toBeFocused();
  });

  test("gives the middle of every mark in a crowd to that mark", async ({ page }) => {
    await openHour(page, { history: hour(Array.from({ length: 12 }, (_, i) => moved("merge", 100 + i, 20 - i / 2))) });
    const marks = lane(page, "Merged, 12").locator(".hl-mark");
    expect(await marks.count()).toBeGreaterThan(2);
    await marks.first().scrollIntoViewIfNeeded();
    const own = await marks.evaluateAll((all) =>
      all.map((mark) => {
        const b = mark.querySelector(".hl-shape")!.getBoundingClientRect();
        return document.elementFromPoint(b.x + b.width / 2, b.y + b.height / 2)?.closest(".hl-mark") === mark;
      }),
    );
    expect(own).toEqual(own.map(() => true));
  });

  test("names a mark on hover and from the arrow keys without moving the page", async ({ page, isMobile }) => {
    test.skip(isMobile, "a phone opens the lane's list instead");
    await openHour(page);
    const feed = pane(page, "activity");
    const top = async () => (await feed.locator(".af-row").first().boundingBox())!.y;
    const at = await top();
    await lane(page, "Merged, 2").locator(".hl-mark").last().hover();
    await expect(feed.locator(".hl-aim")).toContainText("Wire export");
    expect(await top()).toBe(at);
    await page.mouse.move(0, 0);
    await expect(feed.locator(".hl-aim")).toBeEmpty();
    const track = lane(page, "Merged, 2").getByRole("group", { name: /^Merged over time/ });
    await track.focus();
    await page.keyboard.press("Home");
    await expect(feed.locator(".hl-aim")).toContainText("Add retry");
    await page.keyboard.press("ArrowRight");
    await expect(feed.locator(".hl-aim")).toContainText("Wire export");
    expect(await top()).toBe(at);
    await page.keyboard.press("Escape");
    await expect(feed.locator(".hl-aim")).toBeEmpty();
  });
});

test("Settle, Settle all done, search and Restore post to the board", async ({ page }) => {
  const seen = await serveActions(page);
  await serveBoard(page, state({ counts: { cards: 0, tickets: 3, running: 1, settled: 9, newIssues: 0 } }));
  await openActivity(page);
  const fin = pane(page, "finished");
  await fin.getByRole("button", { name: "Settle widgets#13" }).click();
  await expect.poll(() => paths(seen)).toEqual(["/api/tickets/th-13/settle"]);
  await fin.getByRole("button", { name: "Settle all done" }).click();
  await expect.poll(() => paths(seen)).toContain("/api/settle-done");
  await fin.getByRole("searchbox", { name: "Search Done and Settled" }).fill("export");
  await expect(fin.getByRole("list", { name: "Done tickets" }).getByRole("listitem")).toHaveCount(1);
  await fin.getByRole("searchbox", { name: "Search Done and Settled" }).fill("");
  await fin.getByRole("tab", { name: "Settled, 9" }).click();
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
    let box: HTMLElement = el as HTMLElement;
    while (box.scrollHeight <= box.clientHeight || getComputedStyle(box).overflowY !== "auto") box = box.parentElement!;
    box.scrollTop = 600;
    box.dispatchEvent(new Event("scroll"));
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
