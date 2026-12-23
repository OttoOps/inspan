import { expect, test, type Page } from "@playwright/test";
import { boardState, contrast, fits, fromMenu, holdStream, pane, phoneSection, serveBoard, shown, slot, watchCsp } from "./board";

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

function issues() {
  const tree = [
    ticket("widgets", 12, {
      status: "running",
      progress: { step: 2, of: 3, merged: 1 },
      last: { kind: "report", head: "Opened the pull request for the pane port" },
      workers: [
        { thread: "w-1", label: "widgets#12 PR 1/3", status: "idle", done: true, step: { n: 1, of: 3 }, upAt: ago(40) },
        {
          thread: "w-2",
          label: "widgets#12 PR 2/3 port the Issues in progress pane to the workbench",
          link: "https://app.t3.codes/threads/p/w-2",
          status: "running",
          step: { n: 2, of: 3 },
          pr: { url: "https://github.com/acme/widgets/pull/83", number: 83, state: "open", verdict: "review" },
          upAt: ago(4),
        },
      ],
    }),
    ticket("widgets", 13, { parentIssue: "acme/widgets#12" }),
    ticket("widgets", 14, { parentIssue: "acme/widgets#13" }),
    ticket("gizmo", 30, { status: "paused", paused: true }),
    ticket("ledger", 40, { lastProgressAt: ago(300), upAt: ago(300) }),
    { ...ticket("ledger", 41), thread: null, joined: false, launch: "stuck", status: "stuck", launchId: "L41" },
  ];
  const gate = {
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
  };
  const cards = [
    gate,
    {
      ...gate,
      id: "c2",
      label: "widgets#14",
      ticket: "th-widgets-14",
      text: "Merge https://github.com/acme/widgets/pull/84 at d4db97c?",
      handle: "m2",
      token: "tok-2",
    },
  ];
  return { ...boardState(cards), tree, counts: { cards: 1, tickets: tree.length, running: 1, settled: 0, newIssues: 0 } };
}

async function open(page: Page) {
  const state = issues();
  await serveBoard(page, state);
  await holdStream(page, state);
  await page.goto("./");
}

const row = (page: Page, key: string) => pane(page, "issues").locator(`.ix-row[data-key="${key}"]`);
async function listFits(page: Page) {
  expect(
    await pane(page, "issues")
      .locator(".ix-list")
      .evaluate((el) => el.scrollWidth <= el.clientWidth + 1),
  ).toBe(true);
}

async function unfold(page: Page, key: string) {
  const r = row(page, key);
  await r.getByRole("button", { name: /^Unfold / }).click();
  await expect(r.locator(".story")).toHaveAttribute("data-story", "open");
  return r;
}

const head = (page: Page, id: string) => pane(page, "issues").locator(`[data-group="${id}"] > .ix-hd`);

test("offers a manual launch on an empty board and takes no action on open", async ({ page, isMobile }) => {
  const state = boardState();
  await serveBoard(page, state);
  await holdStream(page, state);
  const launches: string[] = [];
  page.on("request", (r) => { if (r.url().endsWith("/api/launch")) launches.push(r.method()); });
  await page.goto("./");
  if (isMobile) await phoneSection(page, /^Issues/);
  const ix = pane(page, "issues");
  await expect(ix.getByRole("group", { name: "Group issues by" })).toBeHidden();
  const start = (isMobile ? ix : pane(page, "needs")).getByRole("button", { name: "Launch an issue" });
  await start.click();
  const dlg = page.getByRole("dialog", { name: "Launch tickets" });
  await expect(dlg.getByRole("textbox", { name: "Issues to launch, one per line" })).toHaveValue("");
  await page.keyboard.press("Escape");
  await expect(start).toBeFocused();
  expect(launches).toEqual([]);
});

test("aligns idle and running tickets under their headings, with a first ticket to recognize", async ({ page, isMobile }) => {
  test.skip(isMobile, "the phone keeps inline status labels");
  await page.setViewportSize({ width: 1440, height: 900 });
  const tree = ["widgets", "shipping", "ledger"].flatMap((repo) => [
    ticket(repo, 1, { status: "running", title: "Prepare invoices" }),
    ticket(repo, 2),
  ]);
  const state = { ...boardState(), tree };
  await serveBoard(page, state);
  await holdStream(page, state);
  await page.goto("./");
  const ix = pane(page, "issues");
  await expect(ix.locator(".ix-group")).toHaveCount(3);
  const widgets = head(page, "repo:acme/widgets");
  await expect(widgets).toHaveAttribute("aria-expanded", "true");
  await ix.getByRole("button", { name: "Fold healthy groups in Issues in progress" }).click();
  await expect(widgets.locator(".ix-hd-peek")).toHaveText("Prepare invoices");
  await expect(widgets.locator("[data-count]")).toHaveCount(2);
  const lefts = await ix.locator(".ix-hd .ix-counts").evaluateAll((els) => els.map((e) => [...e.children].map((s) => [(s as HTMLElement).dataset.count, Math.round(s.getBoundingClientRect().left)])));
  expect(lefts[0]!.map(([state]) => state)).toEqual(["run", "idle"]);
  for (const row of lefts.slice(1)) expect(row).toEqual(lefts[0]);
  await widgets.click();
  await expect(row(page, "th-widgets-1")).toBeVisible();
  await ix.getByRole("button", { name: "State", exact: true }).click();
  await listFits(page);
});

test("keeps the worker and its ticket distinct on pause", async ({ page, isMobile }) => {
  const posts: string[] = [];
  await page.route(/\/api\/links\/.*\/pause$/, async (route) => {
    posts.push(new URL(route.request().url()).pathname);
    await route.fulfill({ json: { ok: true } });
  });
  const worker = { thread: "w-12", label: "widgets#12 PR 1/1", status: "running", done: false, upAt: ago(1) };
  const state = { ...boardState(), tree: [ticket("widgets", 12, { workers: [worker], status: "running" })] };
  await serveBoard(page, state);
  await holdStream(page, state);
  await page.goto("./");
  if (isMobile) await phoneSection(page, /^Issues/);
  const ix = pane(page, "issues");
  await expect(ix.locator('[data-group="repo:acme/widgets"] > .ix-hd')).toHaveAttribute("aria-expanded", "true");
  const r = row(page, "th-widgets-12");
  if (isMobile) await r.getByRole("button", { name: /^Inspect widgets#12/ }).tap();
  else await unfold(page, "th-widgets-12");
  const at = isMobile ? page.getByRole("dialog") : r;
  const pauseWorker = at.getByRole("button", { name: "Pause worker widgets#12 PR 1/1", exact: true });
  const pauseTicket = at.getByRole("button", { name: "Pause ticket widgets#12", exact: true });
  await expect(pauseWorker).toContainText("Pause worker");
  await expect(pauseTicket).toContainText("Pause ticket");
  if (isMobile) {
    await expect.poll(async () => {
      const [a, b] = await Promise.all([pauseWorker.boundingBox(), pauseTicket.boundingBox()]);
      return a && b && a.height >= 44 && b.height >= 44 && Math.abs(a.y - b.y) >= 44;
    }).toBe(true);
    await pauseWorker.tap();
  } else await pauseWorker.click();
  await expect.poll(() => posts).toEqual(["/api/links/w-12/pause"]);
  if (isMobile) await pauseTicket.tap();
  else await pauseTicket.click();
  await expect.poll(() => posts).toEqual(["/api/links/w-12/pause", "/api/links/th-widgets-12/pause"]);
});

test.describe("desktop", () => {
  test.skip(({ isMobile }) => isMobile, "resizes a desktop viewport");

  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 1000 });
  });

  test("groups issues three ways and expands or folds the groups", async ({ page }) => {
    await open(page);
    const ix = pane(page, "issues");
    await expect(ix.locator(".pane-count")).toHaveText("6");
    await expect(ix.locator(".pane-summary").getByRole("img", { name: "2 need you" })).toBeVisible();
    await expect(ix.locator(".pane-summary")).not.toContainText("open");
    await expect(head(page, "epic:acme/widgets#12")).toHaveAttribute("aria-expanded", "true");
    await expect(row(page, "th-widgets-13")).toHaveAttribute("data-rel", "child");
    const parent = row(page, "th-widgets-13").locator('.ix-chip[data-hide="wide"]');
    await expect(parent).toHaveText("of widgets#12");
    await expect(parent).toHaveCSS("clip-path", "inset(50%)");
    await expect(row(page, "th-widgets-12")).toContainText("Step 2/3");
    await expect(row(page, "th-widgets-14")).toHaveAttribute("data-rel", "nested");
    await expect(row(page, "th-widgets-14")).toContainText("of widgets#13 → #12");
    await expect(head(page, "repo:acme/gizmo")).toHaveAttribute("aria-expanded", "false");
    await expect(head(page, "repo:acme/ledger")).toHaveAttribute("aria-expanded", "true");
    await ix.getByRole("button", { name: "Expand every group in Issues in progress" }).click();
    await expect(head(page, "repo:acme/gizmo")).toHaveAttribute("aria-expanded", "true");
    await ix.getByRole("button", { name: "Fold healthy groups in Issues in progress" }).click();
    await expect(head(page, "repo:acme/gizmo")).toHaveAttribute("aria-expanded", "false");

    await ix.getByRole("button", { name: "State" }).click();
    await expect(ix.locator(".ix-list > [data-group]")).toHaveCount(5);
    await expect(head(page, "need")).toContainText("Needs you");
    await ix.getByRole("button", { name: "Repo" }).click();
    await expect(head(page, "acme/widgets")).toContainText("3 tickets");
    await page.reload();
    await expect(ix.getByRole("button", { name: "Repo" })).toHaveAttribute("aria-pressed", "true");
  });

  test("pauses, resumes and retries a launch through the board API", async ({ page }) => {
    const posts: string[] = [];
    await page.route(/\/api\/(links|tickets|pending)\//, async (route) => {
      const req = route.request();
      posts.push(`${req.method()} ${new URL(req.url()).pathname} ${req.postData() ?? ""}`);
      await route.fulfill({ status: 200, json: { ok: true } });
    });
    await open(page);
    const ix = pane(page, "issues");
    await ix.getByRole("button", { name: "Expand every group in Issues in progress" }).click();
    for (const [key, name] of [["th-widgets-12", "Pause ticket widgets#12"], ["th-gizmo-30", "Resume gizmo#30"], ["pending:ledger#41", "Retry the launch of ledger#41"]] as const) {
      await (await unfold(page, key)).getByRole("button", { name, exact: true }).click();
    }
    await expect
      .poll(() => posts)
      .toEqual(["POST /api/links/th-widgets-12/pause {}", "POST /api/links/th-gizmo-30/resume {}", 'POST /api/pending/ledger%2341/retry {"launchId":"L41"}']);
    await expect(ix.getByRole("status")).toHaveText("Launching ledger#41 again.");
  });

  test("expands a collapsed Needs you and focuses the card a row jumps to", async ({ page }) => {
    await open(page);
    await page.getByRole("button", { name: "Collapse Needs you" }).click();
    await expect(pane(page, "needs")).toHaveAttribute("data-folded", /.+/);
    await row(page, "th-widgets-13").getByRole("button", { name: "View the decision for widgets#13 in Needs you" }).click();
    await expect(pane(page, "needs")).not.toHaveAttribute("data-folded");
    await expect(page.locator('[data-card="c1"]')).toBeFocused();
    await expect(page.locator('[data-card="c1"]')).toBeInViewport();
  });

  test("reflows rows in wide and narrow dock slots down to the dock minimum", async ({ page }) => {
    await open(page);
    const r = await unfold(page, "th-widgets-12");
    const boxes = async () => {
      const [t, jr, side] = await Promise.all([".ix-t", ".jr", ".ix-side"].map((part) => r.locator(part).boundingBox()));
      return { t: t!, jr: jr!, side: side! };
    };
    await slot(page, "issues", 900);
    const wide = await boxes();
    expect(wide.jr.x >= wide.t.x + wide.t.width && Math.abs(wide.jr.y + wide.jr.height / 2 - wide.t.y - wide.t.height / 2) <= 4).toBe(true);
    expect(wide.side.y >= wide.t.y + wide.t.height - 2 && wide.side.x > wide.t.x).toBe(true);
    await fits(page, "issues");
    await listFits(page);
    await slot(page, "issues", 480);
    await expect.poll(async () => { const at = await boxes(); return at.jr.y - at.t.y; }).toBeGreaterThan(10);
    const narrow = await boxes();
    expect(narrow.side.y).toBeGreaterThan(narrow.jr.y + narrow.jr.height - 2);
    await fits(page, "issues");
    await listFits(page);
    await slot(page, "issues", 320);
    await expect.poll(() => shown(r.locator(".ix-mk"))).toBe(true);
    const seg = await pane(page, "issues").locator(".ix-seg").boundingBox();
    const body = await pane(page, "issues").locator(".pane-body").boundingBox();
    expect(seg && body && seg.width > body.width - 40).toBe(true);
    await fits(page, "issues");
    await listFits(page);
    await slot(page, "issues", 160);
    await expect.poll(() => shown(r.locator(".ix-age"))).toBe(false);
    await expect
      .poll(() =>
        pane(page, "issues")
          .locator(".ix-seg")
          .evaluate((el) => getComputedStyle(el).flexDirection),
      )
      .toBe("column");
    await fits(page, "issues");
    await listFits(page);
    await page.evaluate(() => document.documentElement.style.setProperty("--sans", 'Verdana, "DejaVu Sans", sans-serif'));
    await fits(page, "issues");
    await listFits(page);
  });

  test("keeps row text at AA contrast in every theme and layout", async ({ page }) => {
    await open(page);
    const ix = pane(page, "issues");
    await ix.getByRole("button", { name: "Expand every group in Issues in progress" }).click();
    for (const key of ["th-widgets-12", "th-widgets-14", "th-gizmo-30"]) await unfold(page, key);
    const targets = {
      step: row(page, "th-widgets-12").locator(".ix-step"),
      pill: row(page, "th-widgets-12").locator(".ix-state .mark-w"),
      stage: row(page, "th-widgets-12").locator(".ix-stage"),
      fact: row(page, "th-widgets-12").locator(".story-fact > dt").first(),
      note: row(page, "th-widgets-12").locator(".ix-note"),
      more: row(page, "th-widgets-12").locator('.ix-w[data-worker="w-1"] .ix-wn'),
      chip: row(page, "th-widgets-14").locator(".ix-chip"),
      jump: row(page, "th-widgets-13").locator(".ix-needs"),
      label: row(page, "th-widgets-13").locator(".ix-l a, .ix-l").first(),
      tag: row(page, "pending:ledger#41").locator(".ix-tag"),
      act: row(page, "th-gizmo-30").locator(".ix-act").first(),
      paused: row(page, "th-gizmo-30").locator(".ix-state .mark-w"),
      tally: head(page, "repo:acme/ledger").locator(".ix-hd-r"),
      sub: head(page, "epic:acme/widgets#12").locator(".ix-hd-sub"),
      seg: ix.locator(".ix-seg-btn[aria-pressed='true']"),
      fold: ix.locator(".ix-fold"),
    };
    for (const skin of ["dispatch", "workspace"]) {
      for (const theme of ["dark", "light"]) {
        await page.evaluate(
          ([l, t]) => {
            document.documentElement.dataset.layout = l;
            document.documentElement.dataset.theme = t;
          },
          [skin, theme],
        );
        await page.mouse.move(0, 0);
        await ix.evaluate((el) => Promise.all(el.getAnimations({ subtree: true }).filter((a) => a instanceof CSSTransition).map((a) => a.finished)));
        for (const [name, l] of Object.entries(targets)) expect(await contrast(l), `${skin} ${theme} ${name}`).toBeGreaterThanOrEqual(4.5);
      }
    }
  });

  test("keeps the issue list reachable in a short dock", async ({ page }) => {
    await open(page);
    const ix = pane(page, "issues");
    await ix.evaluate((el) => {
      (el as HTMLElement).style.height = "140px";
    });
    await expect(ix.locator(".ix-pane")).toHaveAttribute("data-short", "");
    const body = ix.locator(".pane-body");
    await expect.poll(() => body.evaluate((el) => el.scrollHeight > el.clientHeight)).toBe(true);
    const list = ix.locator(".ix-list");
    await page.evaluate(() => {
      const w = window as unknown as { wheels: boolean[] };
      w.wheels = [];
      const handle = (e: WheelEvent) => {
        const top = document.querySelector('[data-pane="issues"] .pane-body')?.scrollTop;
        w.wheels.push(e.target instanceof Element && !!e.target.closest('[data-pane="issues"] .ix-list') && top === 0);
      };
      document.addEventListener("wheel", handle, { capture: true, passive: false });
    });
    const wheels = () => page.evaluate(() => (window as unknown as { wheels: boolean[] }).wheels);
    await expect(async () => {
      await body.evaluate((el) => {
        el.scrollTop = 0;
        (window as unknown as { wheels: boolean[] }).wheels = [];
      });
      const box = await list.boundingBox();
      await page.mouse.move(box!.x + 20, box!.y + 10);
      await page.mouse.wheel(0, 200);
      await expect.poll(() => body.evaluate((el) => el.scrollTop), { timeout: 1000 }).toBeGreaterThan(0);
      const seen = await wheels();
      expect(seen.length).toBeGreaterThan(0);
      expect(seen).not.toContain(false);
    }).toPass({ timeout: 5000 });
  });
});

test.describe("phone", () => {
  test.skip(({ isMobile }) => !isMobile, "the phone tab bar runs at 390 px");

  test("shows issues without sideways scroll and jumps to the Needs you tab", async ({ page }) => {
    await open(page);
    await phoneSection(page, /^Issues in progress/);
    const r = row(page, "th-widgets-13");
    await expect(r).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
    await page.getByRole("button", { name: "Expand every group in Issues in progress" }).click();
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
    await r.getByRole("button", { name: "View the decision for widgets#13 in Needs you" }).click();
    await expect(page.locator("[role=tabpanel][data-pane]")).toHaveAttribute("data-pane", "needs");
    await expect(page.locator('[data-card="c1"]')).toBeFocused();
  });
});

test.describe("icon row actions", () => {
  test("names Resume and Close in words in the unfolded story, inside the pane", async ({ page, isMobile }) => {
    test.skip(isMobile, "hovers with a mouse");
    await open(page);
    await pane(page, "issues").getByRole("button", { name: "Expand every group in Issues in progress" }).click();
    const r = row(page, "th-gizmo-30");
    const resume = r.getByRole("button", { name: "Resume gizmo#30", exact: true });
    const close = r.getByRole("button", { name: "Close gizmo#30", exact: true });
    for (const b of [resume, close]) await expect(b).toBeHidden();
    await unfold(page, "th-gizmo-30");
    const area = (await pane(page, "issues").locator(".pane-body").boundingBox())!;
    for (const [b, word] of [[resume, "Resume"], [close, "Close"]] as const) {
      await expect(b.locator(".icon-btn-text")).toBeVisible();
      await expect(b.locator(".icon-btn-text")).toHaveText(word);
      const box = (await b.boundingBox())!;
      expect(box.x + box.width).toBeLessThanOrEqual(area.x + area.width + 1);
    }
    await close.hover();
    await expect(close.locator("xpath=..").locator(".icon-btn-tip")).toBeHidden();
    await page.mouse.move(0, 0);
    await close.focus();
    await page.keyboard.press("Shift+Tab");
    await page.keyboard.press("Tab");
    await expect(close).toBeFocused();
    await expect(page.getByRole("dialog")).toHaveCount(0);
  });

  test("shows the row action words once text labels are on, on 44px touch targets on a phone", async ({ page, isMobile }) => {
    await open(page);
    if (isMobile) await phoneSection(page, /^Issues in progress/);
    await pane(page, "issues").getByRole("button", { name: "Expand every group in Issues in progress" }).click();
    await fromMenu(page, "Show text labels");
    const pause = (await unfold(page, "th-widgets-12")).getByRole("button", { name: "Pause ticket widgets#12", exact: true });
    await expect(pause.locator(".icon-btn-text")).toHaveText("Pause ticket");
    await expect(pause.locator(".icon-btn-text")).toBeVisible();
    if (isMobile) {
      const r = (await pause.boundingBox())!;
      expect(Math.min(r.width, r.height)).toBeGreaterThanOrEqual(44);
    }
  });
});

test("shows a long group name whole on a phone and still keeps every group header in view", async ({ page, isMobile }) => {
  test.skip(!isMobile, "phone layout");
  const long = "customer-notification-preferences-service-for-enterprise-accounts";
  const tree = [ticket(long, 1, { status: "running", upAt: ago(3), lastProgressAt: ago(3) }), ticket(long, 2), ticket("bravo", 3), ticket("charlie", 4), ticket("delta", 5)];
  await serveBoard(page, { ...boardState(), tree });
  await page.goto("/");
  await phoneSection(page, /^Issues in progress/);
  const name = page.locator(".ix-hd-t", { hasText: long });
  await expect(name).toBeVisible();
  const seen = await page.locator(".ix-list").evaluate((list) => {
    const bottom = list.getBoundingClientRect().bottom;
    const cut = (t: HTMLElement) => t.scrollWidth > t.clientWidth + 1 || t.scrollHeight > t.clientHeight + 1;
    return {
      cut: [...list.querySelectorAll<HTMLElement>(".ix-hd-t")].filter(cut).map((t) => t.textContent),
      below: [...list.querySelectorAll(".ix-hd")].filter((h) => h.getBoundingClientRect().bottom > bottom + 1).length,
    };
  });
  expect(seen).toEqual({ cut: [], below: 0 });
});

test("opens groups by itself only while every group header stays in view, failing checks first", async ({ page, isMobile }) => {
  const failing = { isDraft: false, checks: "failing", mergeStateStatus: "BLOCKED", reviewDecision: null };
  const run = { status: "running", upAt: ago(3), lastProgressAt: ago(3) };
  const tree = [
    ticket("alpha", 1, run),
    ticket("alpha", 2, run),
    ticket("alpha", 3, run),
    ticket("alpha", 4),
    ticket("bravo", 5, run),
    ticket("bravo", 6, run),
    ticket("charlie", 7, { title: "Reindex on deploy", ...run, pr: { url: "https://github.com/acme/charlie/pull/70", number: 70, state: "open", readiness: failing } }),
    ticket("charlie", 8, { title: "Drop stale shards" }),
    ticket("delta", 9),
    ticket("echo", 10),
    ticket("foxtrot", 11),
    ticket("golf", 12),
  ];
  await serveBoard(page, { ...boardState(), tree });
  if (!isMobile) await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  if (isMobile) await phoneSection(page, /^Issues in progress/);
  await expect(page.locator(".ix-group")).toHaveCount(7);
  await expect(page.locator(".ix-hd", { hasText: "charlie" })).toHaveAttribute("aria-expanded", "true");
  const seen = await page.locator(".ix-list").evaluate((list) => {
    const bottom = list.getBoundingClientRect().bottom;
    const folded = list.querySelector<HTMLElement>('.ix-hd[aria-expanded="false"] .ix-hd-l')!;
    folded.dataset.change = "alpha#1 → Review";
    return {
      below: [...list.querySelectorAll(".ix-hd")].filter((h) => h.getBoundingClientRect().bottom > bottom + 1).length,
      cut: [...list.querySelectorAll<HTMLElement>(".ix-hd-t")].filter((t) => t.scrollWidth > t.clientWidth + 1).map((t) => t.textContent),
      change: getComputedStyle(folded, "::after").content,
      room: parseFloat(getComputedStyle(folded, "::after").width) > 60,
    };
  });
  expect(seen).toEqual({ below: 0, cut: [], change: '"alpha#1 → Review"', room: true });
  const sizes = isMobile ? [[390, 720], [360, 780], [412, 915]] : [[1440, 800], [1440, 1000], [1180, 820], [1180, 900], [1024, 900], [1024, 1100]];
  for (const [width, height] of sizes) {
    await page.setViewportSize({ width: width!, height: height! });
    await expect
      .poll(
        () =>
          page.locator(".ix-list").evaluate((list) => {
            const own = list.scrollHeight > list.clientHeight ? list : list.closest(".pane-body")!;
            const bottom = own.getBoundingClientRect().bottom;
            const heads = [...list.querySelectorAll(".ix-hd")];
            const opened = heads.some((h) => h.getAttribute("aria-expanded") === "true");
            return opened ? heads.filter((h) => h.getBoundingClientRect().bottom > bottom + 1).length : 0;
          }),
        { message: `every header in view at ${width}x${height}` },
      )
      .toBe(0);
  }
});
