import { expect, test, type Page } from "@playwright/test";
import { boardState, contrast, holdStream, liveStream, pane, phoneSection, pinFonts, serveBoard, watchCsp } from "./board";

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
    title: `Widgets ticket ${n} with a title long enough to wrap on a phone`,
    status: "idle",
    done: false,
    workers: [],
    upAt: ago(12),
    lastProgressAt: ago(12),
    activeSlots: 1,
    ...extra,
  };
}

function node(n: number, extra: Record<string, unknown> = {}) {
  return {
    id: `acme/widgets#${n}`,
    repo: "acme/widgets",
    number: n,
    label: `widgets#${n}`,
    url: `https://github.com/acme/widgets/issues/${n}`,
    title: `Issue ${n}`,
    state: "open",
    tracked: true,
    labels: [],
    priority: null,
    milestone: null,
    track: "core",
    trackBy: "label",
    parent: null,
    subIssues: [],
    moreSubIssues: false,
    blockedBy: [],
    moreBlockers: false,
    unlocks: [],
    flowList: null,
    ready: false,
    external: false,
    ticket: { thread: `th-${n}`, link: null, status: "running" },
    warnings: [],
    initiativeId: "run-1",
    ...extra,
  };
}

function fixture() {
  const readiness = {
    reviewDecision: "CHANGES_REQUESTED",
    mergeStateStatus: "CLEAN",
    checks: "passing",
    requestedChanges: { total: 2, items: [{ id: 1, summary: "Rename the helper", path: "src/a.rs", line: 4, author: "rev", excerpt: "This name hides the intent." }] },
  };
  const tree = [
    ticket(12, {
      parentIssue: "acme/widgets#7",
      status: "running",
      last: { kind: "handoff", head: "The start of a long handoff...", handle: "h-1", iso: ago(3), at: "10:27" },
      pr: { url: "https://github.com/acme/widgets/pull/81", number: 81, state: "open", readiness },
      workers: [
        {
          thread: "w-12",
          label: "widgets#12 PR 1/2 build the drawer",
          link: "https://app.t3.codes/threads/p/w-12",
          status: "running",
          done: false,
          upAt: ago(4),
        },
      ],
    }),
    ticket(13, { status: "idle" }),
  ];
  const cards = [
    {
      repo: "acme/widgets",
      project: null,
      id: "c1",
      kind: "gate",
      label: "widgets#13",
      ticket: "th-13",
      link: null,
      text: "Merge https://github.com/acme/widgets/pull/82 at d4db97c?",
      handle: "m1",
      options: ["merge", "hold"],
      at: ago(5),
      atLocal: "03:25",
      token: "tok-1",
    },
  ];
  const note = (handle: string, mins: number, head: string, activity: string | null) => ({ handle, ticket: "th-12", label: "widgets#12", kind: "note", head, activity, iso: ago(mins), at: "" });
  const feed = [note("f-2", 20, "Round 1 asked for two changes.", "review"), note("f-1", 80, "**PR 1 worker launched:** model-v4. As planned.", null)];
  const state = { ...boardState(cards), tree, feed, flow: true, counts: { cards: 1, tickets: 2, running: 1, settled: 0, newIssues: 0 } };
  const flow = {
    enabled: true,
    launch: null,
    maxTickets: 2,
    maxTicketsTotal: 4,
    free: 1,
    running: [],
    queue: [],
    blocked: [],
    skipped: [],
    syncedAt: ago(1),
    initiatives: [
      {
        id: "run-1",
        name: "Drawer port",
        kind: "epic_run",
        repo: "acme/widgets",
        runId: "run-1",
        epicId: "acme/widgets#100",
        progress: { done: 1, total: 4, running: 1, blocked: 0, needsYou: 1, idle: 0, paused: 0, waiting: 0, ready: 1 },
        slots: { used: 2, activeWork: 2, activeWorkers: 1, includesWatcher: false },
        health: { state: "advancing", reason: "" },
      },
    ],
    graph: {
      nodes: [
        node(12, { blockedBy: ["acme/widgets#7"], unlocks: ["acme/widgets#13"], priority: "high", milestone: { title: "M1", dueOn: "2026-12-20" } }),
        node(13, { blockedBy: ["acme/widgets#12"] }),
        node(7, { ticket: null, unlocks: ["acme/widgets#12"], flowList: "queue", ready: true }),
      ],
      edges: [{ from: "acme/widgets#12", to: "acme/widgets#13", kind: "fileConflict", source: "code", files: ["src/a.rs", "src/b.rs"] }],
      warnings: [],
    },
  };
  return { state, flow };
}

const SPLIT_ANSWERS = ["approve", "keep execution slots", "keep waiting tickets"];
const LONG_EPIC = "Epic: Make every widget report its own status and list the parts people can clear";
const UNBROKEN_EPIC = "Epic: widget_status_report_for_every_part_that_people_can_clear";

function splitFixture(epic: string) {
  const { state, flow } = fixture();
  const [card] = state.cards as Record<string, unknown>[];
  const [run] = flow.initiatives;
  return {
    state: {
      ...state,
      cards: [
        {
          ...card,
          text: 'Reply "approve" to approve this PR split, "keep execution slots" or "keep waiting tickets" to approve it with that change, or reply with other changes',
          options: SPLIT_ANSWERS,
        },
      ],
    },
    flow: { ...flow, initiatives: [{ ...run, name: epic, progress: { ...run!.progress, done: 10, total: 15 } }] },
  };
}

async function open(page: Page, { state, flow }: { state: unknown; flow: unknown } = fixture()) {
  await serveBoard(page, state);
  await page.route(/\/api\/flow/, (route) => route.fulfill({ status: 200, json: flow }));
  await page.route(/\/api\/msg\//, (route) => route.fulfill({ status: 200, json: { body: "The start of a long handoff, and the rest of it." } }));
  await holdStream(page, state);
  await page.goto("./");
  await expect(page.locator("[data-pane] .pane-body").first()).toBeVisible();
}

const drawer = (page: Page) => page.getByRole("dialog");

async function inspectRow(page: Page, name = /^Inspect widgets#12/) {
  if ((page.viewportSize()?.width ?? 0) <= 720) await phoneSection(page, /^Issues in progress/);
  const ix = pane(page, "issues");
  await expect(ix.locator('[data-group="run-1"] > .ix-hd')).toBeVisible();
  const btn = ix.getByRole("button", { name });
  if (!(await btn.isVisible())) await ix.locator('[data-group="run-1"] > .ix-hd').click();
  await btn.click();
  return btn;
}

async function expectAnswersInCard(page: Page, width: number, epic: string) {
  const d = drawer(page);
  await expect.poll(async () => (await d.boundingBox())?.width).toBe(width);
  await expect.poll(async () => d.evaluate((el) => el.getBoundingClientRect().right)).toBe(page.viewportSize()!.width);
  const card = d.locator(".insp-dc");
  const answers = card.getByRole("group", { name: /^Answers for/ }).getByRole("button");
  await expect(answers).toHaveText(SPLIT_ANSWERS);
  await expect(card.locator(".dc-line")).toHaveText(epic);
  await expect(card.locator(".dc-left")).toHaveText("5 issues left");

  for (const box of [d, d.locator(".insp-body")]) {
    const { scroll, client } = await box.evaluate((el) => ({ scroll: el.scrollWidth, client: el.clientWidth }));
    expect(scroll).toBeLessThanOrEqual(client);
  }

  const { outside, overlapping, cut } = await card.evaluate((el) => {
    const slack = 0.5;
    const edge = el.getBoundingClientRect();
    const parts = [...el.querySelectorAll<HTMLElement>(".insp-dc-wait, .insp-dq, .dc-line, .dc-cells, .dc-left, button")];
    const boxes = parts.map((part) => {
      const text = document.createRange();
      text.selectNodeContents(part);
      const rects = [part.getBoundingClientRect(), ...text.getClientRects()].filter((r) => r.width > 0);
      return {
        name: part.textContent || part.className,
        left: Math.min(...rects.map((r) => r.left)),
        right: Math.max(...rects.map((r) => r.right)),
        top: Math.min(...rects.map((r) => r.top)),
        bottom: Math.max(...rects.map((r) => r.bottom)),
      };
    });
    return {
      outside: boxes
        .filter((b) => b.left < edge.left - slack || b.right > edge.right + slack || b.top < edge.top - slack || b.bottom > edge.bottom + slack)
        .map((b) => b.name),
      overlapping: boxes.flatMap((a, i) =>
        boxes
          .slice(i + 1)
          .filter((b) => a.left < b.right - slack && b.left < a.right - slack && a.top < b.bottom - slack && b.top < a.bottom - slack)
          .map((b) => `${a.name} / ${b.name}`),
      ),
      cut: [...el.querySelectorAll<HTMLElement>(".insp-dq, .nc-opt-text, .dc-line")]
        .filter((t) => t.scrollWidth > t.clientWidth + 1 || t.scrollHeight > t.clientHeight + 1)
        .map((t) => t.textContent),
    };
  });
  expect(outside).toEqual([]);
  expect(overlapping).toEqual([]);
  expect(cut).toEqual([]);

  await answers.first().focus();
  for (const [i, name] of SPLIT_ANSWERS.entries()) {
    if (i) await page.keyboard.press("Tab");
    const answer = answers.nth(i);
    await expect(answer).toBeFocused();
    await expect(answer).toHaveAttribute("data-answer", name);
    await expect(answer).toBeInViewport({ ratio: 1 });
  }
  expect(await d.locator(".insp-body").evaluate((el) => el.scrollLeft)).toBe(0);
}

test("keeps a long command and its surrounding text inside Behind this decision", async ({ page }) => {
  const copied: string[] = [];
  await page.exposeFunction("copyCode", (text: string) => copied.push(text));
  await page.addInitScript(() => {
    Object.defineProperty(navigator, "clipboard", { value: { writeText: Reflect.get(window, "copyCode") } });
  });
  const { state, flow } = fixture();
  const command = `verify --artifact https://example.test/builds/${"a".repeat(128)} --label 'first  \n  second'`;
  const intro = "Check this release before closing the issue.\n```sh\n";
  const head = intro + "verify --artifact...";
  const body = [intro + command, "```", "Confirm only after the command succeeds."].join("\n");
  state.tree[1] = ticket(13, { last: { kind: "gate", head, handle: "build", iso: ago(5), at: "10:25" } });
  await open(page, { state, flow });
  let release!: () => void;
  const ready = new Promise<void>(resolve => { release = resolve; });
  await page.route("**/api/msg/build", async (route) => {
    await ready;
    await route.fulfill({ json: { body } });
  });
  await inspectRow(page, /^Inspect widgets#13/);
  const deck = drawer(page).locator(".insp-now-deck");
  await expect(deck.getByText("Behind this decision")).toBeVisible();
  const pre = deck.locator("pre");
  const copy = deck.getByRole("button", { name: /^Copy code/ });
  await expect(pre).toHaveText("verify --artifact...");
  await expect(copy).toHaveCount(0);
  release();
  await expect(pre).toHaveText(command);
  await expect(deck.getByText("Confirm only after the command succeeds.")).toBeVisible();
  const clipped = await deck.evaluate((el) => {
    const bounds = el.getBoundingClientRect();
    return [...el.querySelectorAll("p, pre, .insp-text")].filter((part) => {
      const box = part.getBoundingClientRect();
      return box.left < bounds.left - 1 || box.right > bounds.right + 1 || part.scrollWidth > part.clientWidth + 1;
    }).map((part) => part.tagName);
  });
  expect(clipped).toEqual([]);
  await copy.click();
  await expect(deck.getByRole("button", { name: "Copied" })).toBeVisible();
  expect(copied).toEqual([command]);
});

test("selects all lines of only the requested code block when clipboard access fails", async ({ page }) => {
  await page.addInitScript(() => Object.defineProperty(navigator, "clipboard", { value: undefined }));
  const { state, flow } = fixture();
  const code = "prepare --release\n  verify --verbose";
  const head = ["```sh", "list --artifacts", "```", "Run both checks.", "```", code, "```", "Check the output."].join("\n");
  state.tree[1] = ticket(13, { last: { kind: "gate", head, iso: ago(5), at: "10:25" } });
  await open(page, { state, flow });
  await inspectRow(page, /^Inspect widgets#13/);
  const buttons = drawer(page).getByRole("button", { name: /^Copy code/ });
  await expect(buttons).toHaveCount(2);
  await buttons.last().press("Enter");
  await expect(drawer(page).getByText("Press Ctrl+C to copy")).toBeVisible();
  expect(await page.evaluate(() => window.getSelection()?.toString())).toBe(code);
});

test.describe("desktop", () => {
  test.skip(({ isMobile }) => isMobile, "desktop viewport");

  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 1000 });
  });

  test("slides in at 540 px, follows chips and Escape returns to the row", async ({ page }) => {
    await open(page);
    const opener = await inspectRow(page);
    const d = drawer(page);
    await expect(d).toBeVisible();
    await expect(d).toHaveAttribute("aria-modal", "true");
    await expect(d.getByRole("heading", { level: 2 })).toBeFocused();
    await expect.poll(async () => (await d.boundingBox())?.width).toBe(540);
    await expect.poll(async () => d.evaluate((el) => el.getBoundingClientRect().right)).toBe(1400);
    await expect(d.getByRole("navigation", { name: "Breadcrumb" })).toContainText("Drawer port");
    await expect(d.getByRole("region", { name: "Handoff" })).toContainText("and the rest of it.");
    await d.getByRole("button", { name: "Suggested links (1)" }).click();
    const sug = d.getByRole("group", { name: "Suggested links, 1 link" });
    await expect(sug).toContainText("Only a file overlap can hold this issue back");
    await sug.getByRole("button", { name: "Show 2 files shared with widgets#13" }).click();
    await expect(sug).toContainText("src/a.rs, src/b.rs");
    await d.getByRole("button", { name: "Inspect widgets#7: Issue 7, ready" }).click();
    await expect(d.getByRole("heading", { level: 2 })).toHaveText("Issue 7");
    await expect(d.getByRole("region", { name: "Flow" })).toContainText("In the ready queue");
    await page.keyboard.press("Escape");
    await expect(d).toHaveCount(0);
    await expect(opener).toBeFocused();
  });

  test("j and k walk the rows, Enter or Space opens one, and Needs you jumps back to the card", async ({ page }) => {
    await open(page);
    await page.locator("body").press("j");
    const card = pane(page, "needs").locator('article.nc[data-card="c1"]');
    await expect(card).toBeFocused();
    await page.keyboard.press(" ");
    const d = drawer(page);
    await expect(d.getByRole("heading", { level: 2 })).toBeFocused();
    await expect(card).toHaveAttribute("data-inspected", "true");
    await d.getByRole("button", { name: /^Go to Needs you, 1 card/ }).click();
    await expect(d).toHaveCount(0);
    await expect(card).toBeFocused();
    const head = pane(page, "issues").locator(".ix-hd").first();
    await head.focus();
    await page.keyboard.press("j");
    const row = pane(page, "issues").locator(".ix-row:focus");
    await expect(row).toHaveCount(1);
    await page.keyboard.press("k");
    await expect(head).toBeFocused();
    await page.keyboard.press("j");
    await page.keyboard.press("Enter");
    await expect(d).toBeVisible();
    await page.keyboard.press("j");
    await expect(d.getByRole("heading", { level: 2 })).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(d).toHaveCount(0);
  });

  test("says a card answered elsewhere left and keeps its running ticket, focus and buttons in place", async ({ page }) => {
    const { state: base, flow } = fixture();
    const state = { ...base, tree: base.tree.map((t) => (t.thread === "th-13" ? { ...t, status: "running" } : t)) };
    await serveBoard(page, state);
    await page.route(/\/api\/flow/, (route) => route.fulfill({ status: 200, json: flow }));
    const emit = await liveStream(page, state);
    await page.goto("./");
    await expect(page.locator("[data-pane] .pane-body").first()).toBeVisible();
    await page.locator("body").press("j");
    await expect(pane(page, "needs").locator('article.nc[data-card="c1"]')).toBeFocused();
    await page.keyboard.press(" ");
    const d = drawer(page);
    await expect(d.getByRole("heading", { level: 2 })).toHaveText(/Widgets ticket 13/);
    await expect.poll(async () => d.evaluate((el) => el.getBoundingClientRect().right)).toBe(1400);
    const pause = d.getByRole("button", { name: "Pause ticket widgets#13" });
    await pause.focus();
    const before = await pause.boundingBox();
    await emit({ ...state, rev: 2, cards: [], counts: { ...state.counts, cards: 0 } });
    await expect(d.locator(".insp-gone")).toHaveText("Card c1 was resolved. This ticket's details are below.");
    await expect(page.locator("p.sr[role=status]").filter({ hasText: "Card c1 was resolved. This ticket's details are below." })).toHaveCount(1);
    await expect(d).not.toHaveAttribute("data-gone");
    await expect(d.getByRole("heading", { level: 2 })).toHaveText(/Widgets ticket 13/);
    await expect(d.locator(".insp-pills").first()).toContainText("running");
    await expect(pause).toBeFocused();
    await expect(pause).not.toHaveAttribute("aria-disabled");
    await expect(pause).toBeInViewport({ ratio: 1 });
    expect(await pause.boundingBox()).toEqual(before);
  });

  test("the telemetry Needs you button works over the open drawer", async ({ page }) => {
    await open(page);
    await inspectRow(page);
    await expect(drawer(page)).toBeVisible();
    await page.locator(".t-need").click();
    await expect(drawer(page)).toHaveCount(0);
    await expect(pane(page, "needs").locator('article.nc[data-card="c1"]')).toBeFocused();
  });

  test("Go to card focuses that visible card", async ({ page }) => {
    await open(page);
    const ix = pane(page, "issues");
    const btn = ix.getByRole("button", { name: /^Inspect widgets#13/ });
    if (!(await btn.isVisible())) await ix.locator(".ix-hd").first().click();
    await btn.click();
    await drawer(page).getByRole("button", { name: /^Go to card .* in Needs you$/ }).click();
    await expect(drawer(page)).toHaveCount(0);
    await expect(pane(page, "needs").locator('article.nc[data-card="c1"]')).toBeFocused();
  });

  test("Go to card for a card the filter hides says so and focuses no other card", async ({ page }) => {
    await open(page);
    await page.getByRole("button", { name: "Card kind filter" }).click();
    await page.getByRole("group", { name: "Card kind filter" }).getByRole("checkbox", { name: "blocker" }).check();
    await page.keyboard.press("Escape");
    const ix = pane(page, "issues");
    const btn = ix.getByRole("button", { name: /^Inspect widgets#13/ });
    if (!(await btn.isVisible())) await ix.locator(".ix-hd").first().click();
    await btn.click();
    await drawer(page).getByRole("button", { name: /^Go to card .* in Needs you$/ }).click();
    await expect(drawer(page)).toHaveCount(0);
    await expect(page.getByRole("status").filter({ hasText: "c1 is hidden by the filter." })).toHaveCount(1);
    await expect(pane(page, "needs").locator(".pane-body")).toBeFocused();
  });

  test("keeps three answers and a long epic inside the card at 540 px", async ({ page }) => {
    await pinFonts(page);
    await open(page, splitFixture(LONG_EPIC));
    await inspectRow(page, /^Inspect widgets#13/);
    await expectAnswersInCard(page, 540, LONG_EPIC);
  });

  test("skip links reveal and focus each core pane", async ({ page }) => {
    await open(page);
    await page.keyboard.press("Tab");
    const skip = page.getByRole("link", { name: "Skip to Needs you" });
    await expect(skip).toBeFocused();
    await expect(skip).toBeInViewport();
    await page.keyboard.press("Enter");
    await expect(pane(page, "needs").locator('article.nc[data-card="c1"]')).toBeFocused();
    await page.getByRole("link", { name: "Skip to PRs in progress" }).focus();
    await page.keyboard.press("Enter");
    await expect(pane(page, "prs").locator(":focus")).toHaveCount(1);
  });

  test("zooms between the initiative and an item and closes from the scrim", async ({ page }) => {
    await open(page);
    const go = pane(page, "initiatives").getByRole("button", { name: "Inspect Drawer port" });
    await go.click();
    const d = drawer(page);
    await expect(d.getByRole("heading", { level: 2 })).toHaveText("Drawer port");
    await d.getByRole("region", { name: /Open tickets/ }).getByRole("button", { name: /widgets#12/ }).click();
    await expect(d.getByRole("heading", { level: 2 })).toContainText("Widgets ticket 12");
    await d.getByRole("navigation", { name: "Breadcrumb" }).getByRole("button", { name: "Drawer port" }).click();
    await expect(d.getByRole("heading", { level: 2 })).toHaveText("Drawer port");
    await page.mouse.click(100, 500);
    await expect(d).toHaveCount(0);
    await expect(go).toBeFocused();
  });

  test("pauses through the board API and opens the requested changes", async ({ page }) => {
    await open(page);
    const posts: string[] = [];
    await page.route(/\/api\/links\//, (route) => {
      posts.push(new URL(route.request().url()).pathname);
      return route.fulfill({ status: 200, json: { ok: true } });
    });
    await inspectRow(page);
    const d = drawer(page);
    await d.getByRole("button", { name: "Pause ticket widgets#12", exact: true }).click();
    await expect.poll(() => posts).toEqual(["/api/links/th-12/pause"]);
    await d.getByRole("button", { name: "Show 2 requested changes on PR #81" }).click();
    await expect(d.getByRole("button", { name: "Hide 2 requested changes on PR #81" })).toHaveAttribute("aria-expanded", "true");
    await d.getByRole("button", { name: "Rename the helper" }).click();
    await expect(d.getByText("This name hides the intent.")).toBeVisible();
  });

  test("keeps Tab inside the drawer", async ({ page }) => {
    await open(page);
    await inspectRow(page);
    const d = drawer(page);
    for (let i = 0; i < 40; i++) {
      await page.keyboard.press("Tab");
      expect(await d.evaluate((el) => el.contains(document.activeElement))).toBe(true);
    }
  });

  test("does not animate under reduced motion", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await open(page);
    await inspectRow(page);
    expect(await drawer(page).evaluate((el) => getComputedStyle(el).animationName)).toBe("none");
  });
});

test.describe("phone", () => {
  test.skip(({ isMobile }) => !isMobile, "the phone tab bar runs at 390 px");

  test("fills the width without sideways scroll and closes back onto the row", async ({ page }) => {
    await open(page);
    const opener = await inspectRow(page);
    const d = drawer(page);
    await expect(d).toBeVisible();
    await expect.poll(async () => (await d.boundingBox())?.width).toBe(390);
    expect(await d.locator(".insp-body").evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
    const pause = d.getByRole("button", { name: "Pause ticket widgets#12", exact: true });
    expect((await pause.boundingBox())?.height).toBeGreaterThanOrEqual(44);
    await d.getByRole("button", { name: "Close details" }).click();
    await expect(d).toHaveCount(0);
    await expect(opener).toBeFocused();
  });

  test("keeps the stage ribbon on one line inside the drawer with day-long stages", async ({ page }) => {
    const { state, flow } = fixture();
    const [review, launch] = state.feed;
    await pinFonts(page);
    await open(page, { state: { ...state, feed: [{ ...review, iso: ago(23 * 60 + 45) }, { ...launch, iso: ago(47 * 60 + 30) }] }, flow });
    await inspectRow(page);
    const ribbon = drawer(page).locator('.insp-ribbon[role="tablist"]');
    await expect(ribbon.locator('[data-status="now"] .insp-rib-meta')).toHaveText("23h 45m");
    for (const width of [320, 376, 390, 411, 440]) {
      await page.setViewportSize({ width, height: 844 });
      const at = () => ribbon.evaluate((el) => {
        const body = el.closest(".insp-body")!;
        const last = [...el.querySelectorAll(".insp-rib-btn")].at(-1)!.getBoundingClientRect();
        return { drawer: Math.round(el.closest(".insp")!.getBoundingClientRect().width), room: body.getBoundingClientRect().right - parseFloat(getComputedStyle(body).paddingRight) - last.right >= -1, sideways: body.scrollWidth > body.clientWidth + 1 };
      });
      await expect.poll(at, `${width} px`).toEqual({ drawer: width, room: true, sideways: false });
    }
  });

  for (const [width, words, epic] of [
    [390, "a long epic", LONG_EPIC],
    [320, "a long epic", LONG_EPIC],
    [320, "an epic with no spaces", UNBROKEN_EPIC],
  ] as const) {
    test(`keeps three answers and ${words} inside the card at ${width} px`, async ({ page }) => {
      await page.setViewportSize({ width, height: 844 });
      await pinFonts(page);
      await open(page, splitFixture(epic));
      await inspectRow(page, /^Inspect widgets#13/);
      await expectAnswersInCard(page, width, epic);
    });
  }
});

test("keeps drawer text at AA contrast in both themes and layouts on every viewport", async ({ page }) => {
  await open(page);
  await inspectRow(page);
  const d = drawer(page);
  await d.getByRole("button", { name: "Show 2 requested changes on PR #81" }).click();
  await d.getByRole("button", { name: "Suggested links (1)" }).click();
  await d.getByRole("button", { name: "Show 2 files shared with widgets#13" }).click();
  const targets = {
    crumb: d.locator(".insp-crumb .insp-link").first(),
    here: d.locator(".insp-crumb [aria-current]"),
    need: d.locator(".insp-need"),
    close: d.getByRole("button", { name: "Close details" }),
    id: d.locator(".insp-id > .insp-chip"),
    idl: d.locator(".insp-idl .insp-chip").first(),
    title: d.getByRole("heading", { level: 2 }),
    pill: d.locator(".insp-pills .mark-w").first(),
    split: d.locator(".insp-rc-w"),
    fact: d.locator(".insp-facts .insp-fact").first(),
    act: d.locator(".insp-acts .insp-btn").first(),
    past: d.locator('.insp-rib-btn[data-status="past"] .insp-rib-lbl').first(),
    now: d.locator('.insp-rib-btn[data-status="now"] .insp-rib-lbl'),
    next: d.locator('.insp-rib-btn[data-status="next"] .insp-rib-lbl').first(),
    ribmeta: d.locator('.insp-rib-btn[data-status="now"] .insp-rib-meta'),
    live: d.locator(".insp-now-k"),
    before: d.locator(".insp-next-k"),
    gate: d.locator(".insp-next-list .insp-cond-in").first(),
    after: d.locator(".insp-then-foot"),
    text: d.locator(".insp-text"),
    meta: d.locator(".insp-meta").first(),
    rcn: d.locator(".insp-rc-n"),
    loc: d.locator(".insp-rc-loc"),
    depchip: d.locator(".insp-depbtn .insp-chip").first(),
    how: d.locator(".insp-unlock-how").first(),
    worker: d.locator(".insp-wn a"),
    detail: d.locator(".insp-detail"),
    tog: d.locator(".insp-sug > .insp-tog"),
    why: d.locator(".insp-why").first(),
    edgeact: d.locator('.insp-act[data-writes="github"]').first(),
    ignore: d.locator('.insp-act[data-writes="board"]').first(),
    flow: d.locator(".insp-settings-sum"),
  };
  for (const [name, l] of Object.entries(targets)) await expect(l, name).toHaveCount(1);
  for (const skin of ["dispatch", "workspace"]) {
    for (const theme of ["dark", "light"]) {
      await page.evaluate(
        ([l, t]) => {
          document.documentElement.dataset.layout = l;
          document.documentElement.dataset.theme = t;
          for (const a of document.getAnimations()) if (a.effect?.getComputedTiming().endTime !== Infinity) a.finish();
        },
        [skin, theme],
      );
      for (const [name, l] of Object.entries(targets)) expect(await contrast(l), `${skin} ${theme} ${name}`).toBeGreaterThanOrEqual(4.5);
    }
  }
});
