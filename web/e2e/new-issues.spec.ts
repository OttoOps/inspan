import { expect, test, type Locator, type Page, type Request } from "@playwright/test";
import { boardState, contrast, fromMenu, holdStream, liveStream, openFilters, pane, pickLayout, serveBoard, serveLayouts, watchCsp } from "./board";
import { finger, longPress, recordVibrations } from "./touch";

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

function githubState(repo: string, number: number, state: "open" | "closed" | "unknown" = "open", stale: Record<string, unknown> | null = null) {
  return {
    state,
    checkedAt: state === "unknown" ? null : ago(2),
    stale,
    nodeId: null,
    repoId: null,
    repo,
    number,
    closedAt: state === "closed" ? ago(15) : null,
    history: [],
  };
}

function issue(id: string, repo: string, number: number, extra: Record<string, unknown> = {}) {
  const short = repo.split("/")[1];
  const disposition = (extra.disposition as string | undefined) ?? "triage";
  const defaultState = disposition === "closed" ? "closed" : "open";
  return {
    id,
    url: `https://github.com/${repo}/issues/${number}`,
    repo,
    number,
    label: `${short}#${number}`,
    title: `${short} issue ${number}`,
    note: null,
    thread: "th-a",
    threadLink: "https://app.t3.codes/threads/p/th-a",
    threadTitle: "Fix flaky sync",
    at: ago(5),
    atLocal: "10:00 MST",
    checkedAtLocal: "10:03 MST",
    dismissed: false,
    dismissedAt: null as string | null,
    dismissedAtLocal: null as string | null,
    restoredAt: null,
    github: githubState(repo, number, defaultState),
    coveredBy: [] as unknown[],
    disposition: "triage",
    reason: "open",
    why: "Open on GitHub, and nothing on the board covers it.",
    route: null as unknown,
    ...extra,
  };
}

type Issue = ReturnType<typeof issue>;

function counted<T extends { newIssues: readonly unknown[]; counts: object }>(s: T): T {
  return { ...s, counts: { ...s.counts, newIssues: s.newIssues.filter((i) => (i as { disposition?: unknown } | undefined)?.disposition === "triage").length } };
}

function state(over: Record<string, unknown> = {}) {
  const newIssues = [
    issue("n1", "acme/widgets", 21, { title: "Add retry to the sync loop" }),
    issue("n2", "acme/widgets", 22, {
      title: "Wire the export button",
      thread: "th-b",
      threadLink: null,
      threadTitle: "Export work",
      at: ago(30),
      reason: "coverageEnded",
      why: "PR #88 merged, but GitHub still shows the issue open, and nothing else covers it.",
      coveredBy: [
        {
          kind: "merged",
          ticket: "widgets#22",
          ticketThread: "tt-1",
          worker: "widgets#22 PR 1/1",
          thread: "w-9",
          link: null,
          status: "done",
          pr: { url: "https://github.com/acme/widgets/pull/88", number: 88, state: "merged" },
        },
      ],
    }),
    issue("n3", "acme/gizmo", 7, { title: "Document the gizmo API", at: ago(60), note: "Filed from **review**." }),
  ];
  const dismissedIssues = [
    issue("n4", "acme/ledger", 3, {
      title: "Old ledger cleanup",
      dismissed: true,
      dismissedAt: ago(10),
      dismissedAtLocal: "10:05 MST",
      disposition: "dismissed",
      reason: "dismissed",
      why: "Dismissed by hand; Restore puts it back.",
    }),
  ];
  return counted({ ...boardState(), newIssues, dismissedIssues, counts: { cards: 0, tickets: 0, running: 0, settled: 0, newIssues: 0 }, ...over });
}

async function serveActions(page: Page, reply: (step: string, id: string) => unknown = () => ({ ok: true })): Promise<Request[]> {
  const seen: Request[] = [];
  await page.route(/\/api\/new-issues\/[^/]+\/(launch|dismiss|restore)$/, (route) => {
    seen.push(route.request());
    const parts = new URL(route.request().url()).pathname.split("/");
    const id = parts[parts.length - 2] ?? "";
    const step = parts[parts.length - 1] ?? "";
    const out = reply(step, id);
    if (out && typeof out === "object" && "__status" in out) {
      const { __status, ...body } = out as { __status: number; [k: string]: unknown };
      return route.fulfill({ status: __status, json: body });
    }
    return route.fulfill({ status: 200, json: out });
  });
  return seen;
}

async function openIssues(page: Page, s = state()): Promise<void> {
  await serveBoard(page, s);
  await page.goto("#issues");
  await expect(page.getByRole("tablist", { name: "Board views" }).getByRole("tab", { name: /Triage/ })).toHaveAttribute("aria-selected", "true");
  await expect(pane(page, "newIssues").locator(".ni-row")).toHaveCount(3);
  await expect(page.getByRole("tabpanel", { name: /^Triage/ })).toHaveAttribute("id", "view-issues");
}

const row = (page: Page, id: string) => pane(page, "newIssues").locator(`.ni-row[data-key="${id}"]`);
const wide = (page: Page) => page.viewportSize()!.width >= 1040;

async function focusReport(page: Page, id: string): Promise<void> {
  const r = row(page, id);
  if ((await r.getAttribute("data-active")) === "true") return;
  await r.locator(".ni-sev-col").click();
  await expect(r).toHaveAttribute("data-active", "true");
  await r.evaluate((el) => Promise.all(el.getAnimations({ subtree: true }).map((a) => a.finished)));
}

async function pickBox(page: Page, id: string, label: string): Promise<Locator> {
  const box = row(page, id).getByRole("checkbox", { name: `Select ${label}` });
  const select = pane(page, "newIssues").getByRole("button", { name: "Select", exact: true });
  if (await select.isVisible()) await select.click();
  await expect(box).toBeVisible();
  return box;
}

async function openReport(page: Page, id: string): Promise<void> {
  await focusReport(page, id);
  await row(page, id).locator(".ni-sev-col").click();
}

const deck = (page: Page, label: string) => pane(page, "newIssues").getByRole("complementary", { name: `Focused report: ${label}` });

async function reportAct(page: Page, id: string, verb: "Launch" | "Dismiss" | "Restore" | "Review status of", label: string): Promise<Locator> {
  if (wide(page)) await row(page, id).hover();
  else {
    await focusReport(page, id);
    return pane(page, "newIssues").getByRole("button", { name: `${verb} focused report ${label}`, exact: true });
  }
  return row(page, id).getByRole("button", { name: verb === "Launch" ? `Launch a ticket for ${label}` : `${verb} ${label}`, exact: true });
}

const status = (page: Page) => pane(page, "newIssues").locator(".ni-pane > [role=status]");

test("switches to Triage by tab, digit, g n and #issues hash, and survives reload", async ({ page }) => {
  await serveBoard(page, state());
  await page.goto("");
  await expect(page.locator('[data-pane="needs"]')).toBeVisible();
  const tab = page.getByRole("tablist", { name: "Board views" }).getByRole("tab", { name: "Triage, 3 to triage" });
  await tab.click();
  await expect(pane(page, "newIssues")).toBeVisible();
  await expect(page).toHaveURL(/#issues$/);
  await page.getByRole("tablist", { name: "Board views" }).getByRole("tab", { name: /^Dispatch/ }).click();
  await expect(page.locator('[data-pane="needs"]')).toBeVisible();
  await page.locator("body").press("2");
  await expect(pane(page, "newIssues")).toBeVisible();
  await page.locator("body").press("g");
  await page.locator("body").press("d");
  await expect(page.locator('[data-pane="needs"]')).toBeVisible();
  await page.locator("body").press("g");
  await page.locator("body").press("n");
  await expect(pane(page, "newIssues")).toBeVisible();
  await page.reload();
  await expect(page.getByRole("tablist", { name: "Board views" }).getByRole("tab", { name: "Triage, 3 to triage" })).toHaveAttribute("aria-selected", "true");
  await expect(pane(page, "newIssues")).toBeVisible();
  await page.goto("#dispatch");
  await expect(page.locator('[data-pane="needs"]')).toBeVisible();
});

test("j and k stop on the group headers", async ({ page }) => {
  await openIssues(page);
  const p = pane(page, "newIssues");
  const heads = p.locator(".ni-hd");
  await row(page, "n1").locator(".ni-t").focus();
  await page.keyboard.press("k");
  await expect(heads.first()).toBeFocused();
  await page.keyboard.press("j");
  await expect(row(page, "n1")).toBeFocused();
  await page.keyboard.press("j");
  await page.keyboard.press("j");
  await expect(heads.nth(1)).toBeFocused();
  await page.keyboard.press("j");
  await expect(row(page, "n3")).toBeFocused();
});

test("g keys close the inspector, and switch views from it", async ({ page }) => {
  await openIssues(page);
  const opener = row(page, "n1").locator(".ni-t");
  await opener.focus();
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("dialog", { name: /Add retry/ });
  await expect(dialog).toBeVisible();
  await page.keyboard.press("g");
  await page.keyboard.press("n");
  await expect(dialog).toHaveCount(0);
  await expect(opener).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(dialog).toBeVisible();
  await page.keyboard.press("g");
  await page.keyboard.press("d");
  await expect(dialog).toHaveCount(0);
  await expect(page.locator('[data-pane="needs"]')).toBeVisible();
});

test("groups by repository, filing thread and newest and remembers across reload", async ({ page }) => {
  await openIssues(page);
  const p = pane(page, "newIssues");
  const heads = p.locator(".ni-hd");
  const headed = async (want: string[]) => {
    await expect(heads).toHaveCount(want.length);
    await expect.poll(() => heads.evaluateAll((els) => els.map((el) => `${el.querySelector(".ni-hd-t")?.textContent} ${el.querySelector(".ni-hd-n")?.textContent}`))).toEqual(want);
  };
  await headed(["acme/widgets 2", "acme/gizmo 1"]);
  await p.getByRole("button", { name: "Filing thread" }).click();
  await headed(["Fix flaky sync 2", "Export work 1"]);
  await expect(status(page)).toHaveText("Triage grouped by filing thread.");
  await p.getByRole("button", { name: "Newest" }).click();
  await expect(heads).toHaveCount(0);
  await expect(p.locator(".ni-row .ni-l")).toHaveText(["widgets#21", "widgets#22", "gizmo#7"]);
  await page.reload();
  await expect(p.getByRole("button", { name: "Newest" })).toHaveAttribute("aria-pressed", "true");
});

test("launches clean triage items, shows Review status on open-with-merged-PR, and shows a failed launch", async ({ page }) => {
  let fail = false;
  const seen = await serveActions(page, () => (fail ? { ok: false, error: "launch cap reached", card: "c7" } : { ok: true }));
  await openIssues(page);
  await (await reportAct(page, "n1", "Launch", "widgets#21")).click();
  await expect.poll(() => seen.map((r) => new URL(r.url()).pathname)).toEqual(["/api/new-issues/n1/launch"]);
  await expect(status(page)).toHaveText("Launched widgets#21.");

  // Open issue with a merged PR: Review status, never Launch anyway on the row!
  await expect(row(page, "n2").getByRole("button", { name: /^Launch/ })).toHaveCount(0);
  await (await reportAct(page, "n2", "Review status of", "widgets#22")).click();
  const dlg = page.getByRole("dialog", { name: "Wire the export button" });
  await expect(dlg).toBeVisible();
  await expect(dlg.getByRole("link", { name: "View PR #88 for widgets#22 on GitHub" })).toHaveText("View PR #88");
  await dlg.getByRole("button", { name: "Relaunch acme/widgets#22" }).click();
  await expect(dlg.getByRole("button", { name: "Confirm relaunch acme/widgets#22" })).toBeVisible();
  await dlg.getByRole("button", { name: "Cancel" }).click();
  await page.keyboard.press("Escape");

  fail = true;
  await (await reportAct(page, "n3", "Launch", "gizmo#7")).click();
  await expect(pane(page, "newIssues").getByRole("alert")).toContainText("launch cap reached (card c7)");
  await pane(page, "newIssues").getByRole("alert").getByRole("button", { name: "Close" }).click();
  await expect(pane(page, "newIssues").getByRole("alert")).toHaveCount(0);
});

test("dismisses, shows dismissed and restores", async ({ page }) => {
  const seen = await serveActions(page);
  await openIssues(page);
  const p = pane(page, "newIssues");
  await (await reportAct(page, "n3", "Dismiss", "gizmo#7")).click();
  await expect.poll(() => seen.map((r) => new URL(r.url()).pathname)).toEqual(["/api/new-issues/n3/dismiss"]);
  await expect(status(page)).toHaveText("Dismissed gizmo#7.");
  const flip = p.getByRole("button", { name: "Show 1 dismissed issue" });
  await flip.click();
  await expect(p.getByRole("button", { name: "Show triage" })).toHaveAttribute("aria-pressed", "true");
  await expect(p.locator(".ni-row")).toHaveCount(1);
  await expect(row(page, "n4")).toContainText("dismissed");
  await expect(row(page, "n4").getByRole("button", { name: /^Launch/ })).toHaveCount(0);
  await (await reportAct(page, "n4", "Restore", "ledger#3")).click();
  await expect.poll(() => seen.map((r) => new URL(r.url()).pathname)).toContain("/api/new-issues/n4/restore");
  await expect(status(page)).toHaveText("Restored ledger#3.");
  await p.getByRole("button", { name: "Show triage" }).click();
  await expect(p.locator(".ni-row")).toHaveCount(3);
});

test("offers the dismissed list from Triage zero state and from Activity when triage is clear", async ({ page }) => {
  const closedOnly = state({
    newIssues: [issue("n5", "acme/gizmo", 8, { title: "Closed bug", disposition: "closed", reason: "closed", why: "Closed on GitHub." })],
  });
  await serveBoard(page, closedOnly);
  await page.goto("#issues");
  const p = pane(page, "newIssues");
  await expect(p.locator(".st-lead")).toHaveText("0 to triageNone need a second look");
  await expect(p.getByRole("region", { name: "Closed on GitHub, 1 report" }).locator(".st-row")).toHaveCount(1);
  await expect(p.getByRole("region", { name: "Dismissed here, 1 report" }).getByRole("button", { name: /^Restore/ })).toBeVisible();
  await p.getByRole("button", { name: "Show 1 dismissed issue" }).click();
  await expect(row(page, "n4")).toBeVisible();

  await page.goto("#activity");
  const fin = pane(page, "finished");
  await fin.getByRole("button", { name: "Show 1 dismissed issue" }).click();
  await expect(pane(page, "newIssues")).toBeVisible();
  await expect(row(page, "n4")).toBeVisible();
});

test("selects reviewed items, handles partial dismissal failure and recovers via retry and restore", async ({ page }, testInfo) => {
  let failN2 = true;
  let cur = state();
  const emit = await liveStream(page, cur);
  const seen: string[] = [];
  await page.route(/\/api\/new-issues\/[^/]+\/(launch|dismiss|restore)$/, async (route) => {
    const [id, step] = new URL(route.request().url()).pathname.split("/").slice(-2) as [string, string];
    seen.push(`${step}:${id}`);
    if (step === "dismiss" && id === "n2" && failN2) {
      return route.fulfill({ status: 500, json: { error: "store locked" } });
    }
    const all = [...cur.newIssues, ...cur.dismissedIssues];
    const it = all.find((i) => i.id === id);
    const rest = (l: typeof all) => l.filter((i) => i.id !== id);
    if (it && step === "dismiss") {
      cur = counted({
        ...cur,
        newIssues: rest(cur.newIssues),
        dismissedIssues: [{ ...it, dismissed: true, dismissedAt: new Date().toISOString(), dismissedAtLocal: "10:40 MST", disposition: "dismissed", reason: "dismissed" }, ...rest(cur.dismissedIssues)],
      });
    }
    if (it && step === "restore") {
      cur = counted({
        ...cur,
        dismissedIssues: rest(cur.dismissedIssues),
        newIssues: [{ ...it, dismissed: false, dismissedAt: null, dismissedAtLocal: null, disposition: "triage", reason: "open" }, ...rest(cur.newIssues)],
      });
    }
    await route.fulfill({ status: 200, json: { ok: true } });
    await emit(cur);
  });

  await openIssues(page, cur);
  const p = pane(page, "newIssues");

  if (testInfo.project.name === "phone") {
    await (await pickBox(page, "n1", "widgets#21")).tap();
    await row(page, "n2").getByRole("checkbox", { name: "Select widgets#22" }).tap();
  } else {
    await row(page, "n1").getByRole("checkbox", { name: "Select widgets#21" }).click();
    await row(page, "n2").locator(".ni-t").focus();
    await page.keyboard.press("x");
  }

  const selbar = p.getByRole("region", { name: "Selection actions" });
  await expect(selbar).toContainText("2 reports selected (2 to triage)");
  await expect(selbar).toContainText("Local dismissal only; GitHub issues stay unchanged");

  await selbar.getByRole("button", { name: "Dismiss 2 selected reports locally" }).click();
  const alert = p.getByRole("alert");
  await expect(alert).toContainText("1 report could not be dismissed locally and stayed actionable:");
  await expect(alert).toContainText("widgets#22: store locked");
  await expect(row(page, "n2")).toHaveAttribute("data-failed", "");
  await expect(row(page, "n2").getByRole("checkbox", { name: "Select widgets#22" })).toBeChecked();
  // Successful dismissal stays immediately restorable alongside partial failure retry.
  await expect(p.locator(".ni-done")).toContainText("Dismissed 1 report locally. GitHub issues were not changed.");
  await expect(p.locator(".ni-done").getByRole("button", { name: "Restore 1" })).toBeVisible();

  failN2 = false;
  await alert.getByRole("button", { name: "Retry failed (1)" }).click();
  await expect(alert).toHaveCount(0);
  await expect(p.locator(".ni-done")).toContainText("Dismissed 2 reports locally. GitHub issues were not changed.");
  await p.locator(".ni-done").getByRole("button", { name: "Restore 2" }).click();
  await expect(seen).toEqual(["dismiss:n1", "dismiss:n2", "dismiss:n2", "restore:n1", "restore:n2"]);
});

test("row context menu runs aligned actions by mouse and keyboard", async ({ page }) => {
  const seen = await serveActions(page);
  await openIssues(page);
  await row(page, "n1").locator(".ni-sev-col").click({ button: "right" });
  const menu = page.getByRole("menu", { name: "Actions for widgets#21" });
  await expect(menu.getByRole("menuitem")).toHaveText(["Inspect", "Open on GitHub", "Open filing thread", "Launch", "Dismiss", "Copy reference"]);
  await expect(menu.getByRole("menuitem", { name: "Open issue widgets#21 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/widgets/issues/21");
  await expect(menu.getByRole("menuitem").first()).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("End");
  await expect(menu.getByRole("menuitem", { name: /Copy reference/ })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);

  const title = row(page, "n2").locator(".ni-t");
  await title.focus();
  await page.keyboard.press("Shift+F10");
  const m2 = page.getByRole("menu", { name: "Actions for widgets#22" });
  await expect(m2.getByRole("menuitem")).toHaveText(["Review status", "Open on GitHub", "View PR #88", "Dismiss", "Copy reference"]);
  await expect(m2.getByRole("menuitem", { name: /^Launch/ })).toHaveCount(0);
  await page.keyboard.press("d");
  await expect(m2.getByRole("menuitem", { name: "Dismiss widgets#22" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(m2).toHaveCount(0);
  await expect(title).toBeFocused();
  await expect.poll(() => seen.map((r) => new URL(r.url()).pathname)).toEqual(["/api/new-issues/n2/dismiss"]);

  await row(page, "n3").scrollIntoViewIfNeeded();
  await row(page, "n3").locator(".ni-sev-col").click({ button: "right" });
  await page.getByRole("menu").getByRole("menuitem", { name: "Inspect gizmo#7" }).click();
  await expect(page.getByRole("dialog", { name: "Document the gizmo API" })).toBeVisible();
});

async function openSwipeBoard(page: Page) {
  const board = state();
  await holdStream(page, board);
  await openIssues(page, board);
}

async function issueTouch(page: Page, id: string) {
  const item = row(page, id);
  const title = item.locator(".ni-t");
  await title.scrollIntoViewIfNeeded();
  const box = (await title.boundingBox())!;
  const y = box.y + box.height / 2;
  const halfway = await item.evaluate(el => Math.ceil(el.clientWidth / 2));
  return { item, y, halfway, touch: await finger(page) };
}

test("dragging a title previews Dismiss, disarms on retreat and offers Undo above the bar", async ({ page, isMobile }) => {
  test.skip(!isMobile, "phone rows");
  const actions = await serveActions(page);
  await openSwipeBoard(page);
  const { item, y, touch } = await issueTouch(page, "n2");
  await touch.startSwipe(225, 195, y);
  await touch.move(154, y);
  await expect(item.locator(".ni-swipe")).toHaveText("Dismiss");
  await expect(item).not.toHaveAttribute("data-ready");
  const faded = () => item.locator(".ni-body").evaluate(el => Number(getComputedStyle(el).opacity));
  const before = await faded();
  expect(before).toBeLessThan(1);
  await touch.move(34, y);
  await expect(item).toHaveAttribute("data-ready");
  expect(await faded()).toBeLessThan(before);
  await touch.move(166, y);
  await expect(item).not.toHaveAttribute("data-ready");
  await touch.up();
  await expect(item).not.toHaveAttribute("data-swipe");
  await expect(page.locator(".swipe-undo")).toHaveCount(0);
  await expect(page.locator("#vtab-issues")).toHaveAttribute("aria-selected", "true");
  await touch.startSwipe(225, 183, y);
  await touch.move(32, y);
  await touch.up();
  const bar = page.locator(".swipe-undo");
  await expect(bar).toContainText("Dismissing widgets#22");
  const rect = (await bar.boundingBox())!;
  expect(rect.y + rect.height).toBeLessThanOrEqual((await page.locator(".phone-bar").boundingBox())!.y);
  const undo = bar.getByRole("button", { name: /Undo/ });
  await expect(undo).toBeInViewport({ ratio: 1 });
  await undo.tap();
  await expect(bar).toHaveCount(0);
  await expect(item).toBeVisible();
  expect(actions).toHaveLength(0);
});

for (const [action, id, x, direction, width] of [["Dismiss", "n1", 234, -1, 360], ["Launch", "n1", 92, 1, 431], ["Restore", "n4", 234, -1, 390]] as const) {
  test(`a slow Triage swipe arms at half width and settles with a double click for ${action}`, async ({ page, isMobile }) => {
    test.skip(!isMobile, "phone rows");
    await page.setViewportSize({ width, height: 844 });
    const pulses = await recordVibrations(page, true);
    const actions = await serveActions(page);
    await openSwipeBoard(page);
    if (action === "Restore") await pane(page, "newIssues").getByRole("button", { name: "Show 1 dismissed issue" }).tap();
    else await page.locator(".tele").tap({ position: { x: 4, y: 4 } });
    const { item, y, halfway, touch } = await issueTouch(page, id);
    const expanded = await item.getAttribute("data-active");
    const move = (distance: number) => touch.move(x + direction * distance, y);
    await touch.down(x, y);
    await page.waitForTimeout(90);
    await move(5);
    expect(await pulses()).toEqual([]);
    await move(24);
    await expect(item.locator(".ni-swipe")).toHaveText(action);
    await move(38);
    expect(await pulses()).toEqual([8]);
    await page.waitForTimeout(90);
    await move(84);
    await expect(item).not.toHaveAttribute("data-ready");
    await move(halfway - 1);
    await expect(item).not.toHaveAttribute("data-ready");
    await expect(item.locator(".ni-swipe")).toHaveCSS("width", (halfway - 1) + "px");
    expect(await pulses()).toEqual([8]);
    await move(halfway);
    await expect(item).toHaveAttribute("data-ready");
    expect(await pulses()).toEqual([8, 16]);
    if (action === "Dismiss") await page.waitForTimeout(100);
    await touch.up();
    await expect(page.locator(".swipe-undo")).toBeVisible();
    await expect.poll(pulses).toEqual([8, 16, [16, 64, 8]]);
    await expect(item).toHaveCount(0);
    if (expanded) await expect(page.locator(".ni-row[data-active]")).toHaveCount(0);
    if (action === "Restore") {
      await expect(page.locator(".ni-empty")).toContainText("Swipe actions in progress");
      await expect(page.locator(".ni-scope")).toContainText("Showing 0 dismissed reports");
    }
    await page.locator(".swipe-undo button").tap();
    await expect(item).toBeVisible();
    if (expanded) await expect(item).toHaveAttribute("data-active", "true");
    expect(await pulses()).toEqual([8, 16, [16, 64, 8], 10]);
    expect(actions).toHaveLength(0);
  });
}

test("a slow swipe that returns or is interrupted gets no release tick", async ({ page, isMobile }) => {
  test.skip(!isMobile, "phone rows");
  const pulses = await recordVibrations(page, true);
  const actions = await serveActions(page);
  await openSwipeBoard(page);
  await page.locator(".tele").tap({ position: { x: 4, y: 4 } });
  const { item, y, touch } = await issueTouch(page, "n2");
  for (const cancel of [false, true]) {
    await touch.down(232, y);
    await page.waitForTimeout(90);
    await touch.move(208, y);
    await touch.move(36, y);
    await expect(item).toHaveAttribute("data-ready");
    await page.waitForTimeout(90);
    if (cancel) await touch.cancel();
    else {
      await touch.move(192, y);
      await touch.up();
    }
    await expect(item).not.toHaveAttribute("data-swipe");
    await expect(page.locator(".swipe-undo")).toHaveCount(0);
  }
  expect(await pulses()).toEqual([8, 16, 8, 8, 16]);
  expect(actions).toHaveLength(0);
});

test("a row ticks at the visual threshold, on retreat and on successful Undo", async ({ page, isMobile }) => {
  test.skip(!isMobile, "phone rows");
  const pulses = await recordVibrations(page, true);
  const actions = await serveActions(page);
  await openSwipeBoard(page);
  await page.locator(".tele").tap({ position: { x: 4, y: 4 } });
  const { item, y, touch } = await issueTouch(page, "n2");
  await touch.startSwipe(245, 137, y);
  await expect(item).not.toHaveAttribute("data-ready");
  expect(await pulses()).toEqual([]);
  await touch.move(55, y);
  await expect(item).toHaveAttribute("data-ready");
  expect(await pulses()).toEqual([16]);
  await touch.move(31, y);
  await page.waitForTimeout(110);
  await touch.move(203, y);
  await expect(item).not.toHaveAttribute("data-ready");
  await touch.up();
  expect(await pulses()).toEqual([16, 8]);
  await touch.startSwipe(245, 42, y);
  await touch.up();
  await page.locator(".swipe-undo button").tap();
  expect(await pulses()).toEqual([16, 8, 16, 10]);
  expect(actions).toHaveLength(0);
});

test("a first touch can tick on release when the browser only activates then", async ({ page, isMobile }) => {
  test.skip(!isMobile, "phone rows");
  const pulses = await recordVibrations(page, true);
  await page.addInitScript(() => {
    const activation = { hasBeenActive: false };
    Object.defineProperty(navigator, "userActivation", { value: activation });
    window.addEventListener("pointerup", () => { activation.hasBeenActive = true; }, { capture: true });
  });
  const actions = await serveActions(page);
  await openSwipeBoard(page);
  const { item, y, touch } = await issueTouch(page, "n1");
  await touch.startSwipe(94, 300, y);
  await expect(item).toHaveAttribute("data-ready");
  expect(await pulses()).toEqual([]);
  await touch.up();
  const undo = page.locator(".swipe-undo button");
  await expect(undo).toBeVisible();
  expect(await pulses()).toEqual([16]);
  await undo.press("Enter");
  await expect(undo).toHaveCount(0);
  expect(await pulses()).toEqual([16]);
  expect(actions).toHaveLength(0);
});

test("a vibration rejection never prevents Undo or launches a report", async ({ page, isMobile }) => {
  test.skip(!isMobile, "phone rows");
  const pulses = await recordVibrations(page, true, true);
  const actions = await serveActions(page);
  await openSwipeBoard(page);
  await page.locator(".tele").tap({ position: { x: 4, y: 4 } });
  const { y, touch } = await issueTouch(page, "n1");
  await touch.startSwipe(92, 302, y);
  await touch.up();
  await page.locator(".swipe-undo button").tap();
  await expect(page.locator(".swipe-undo")).toHaveCount(0);
  expect(await pulses()).toEqual([16, 10]);
  expect(actions).toHaveLength(0);
});

test("a right swipe shows Launch and Undo still works after leaving Triage", async ({ page, isMobile }) => {
  test.skip(!isMobile, "phone rows");
  const actions = await serveActions(page);
  await openSwipeBoard(page);
  const { item, y, touch } = await issueTouch(page, "n1");
  await touch.startSwipe(94, 137, y);
  await touch.move(304, y);
  await expect(item.locator(".ni-swipe svg")).toBeVisible();
  await expect(item.locator(".ni-swipe")).toHaveText("Launch");
  await expect(item).toHaveAttribute("data-ready");
  await touch.up();
  const undo = page.locator(".swipe-undo");
  await expect(undo).toContainText("Launching widgets#21");
  await page.locator("#vtab-queue").tap();
  await expect(page.locator(".ni-row")).toHaveCount(0);
  await undo.getByRole("button", { name: /Undo/ }).tap();
  await expect(undo).toHaveCount(0);
  expect(actions).toHaveLength(0);
});

test("a burst of swipes keeps the newest Undo in reach without overwriting earlier actions", async ({ page, isMobile }) => {
  test.skip(!isMobile, "phone rows");
  const actions = await serveActions(page);
  const reports = Array.from({ length: 20 }, (_, i) => issue("b" + i, "acme/widgets", i + 10, { at: ago(i + 1) }));
  const board = state({ newIssues: reports, service: { ...boardState().service, undoSecs: 30 } });
  await holdStream(page, board);
  await serveBoard(page, board);
  await page.goto("#issues");
  const touch = await finger(page);
  const dock = page.getByRole("region", { name: "Triage actions" });
  for (let i = 1; i <= 7; i++) {
    const title = row(page, "b" + i).locator(".ni-t");
    await title.scrollIntoViewIfNeeded();
    const y = await title.evaluate(el => {
      el.scrollIntoView({ block: "start" });
      el.closest(".ni-list")!.scrollTop -= 48;
      return el.getBoundingClientRect().top + 10;
    });
    await touch.startSwipe(241, 194, y);
    await touch.move(40, y);
    await touch.up();
    await expect(dock.getByRole("button")).toHaveCount(i);
    await expect(dock.getByRole("button", { name: "Undo Dismissing widgets#" + (10 + i) })).toBeVisible();
    const drift = await page.locator(".ni-hd").evaluate(el => el.getBoundingClientRect().top - el.closest(".ni-list")!.getBoundingClientRect().top);
    expect(Math.abs(drift)).toBeLessThanOrEqual(1);
  }
  const newest = dock.getByRole("button", { name: "Undo Dismissing widgets#17" });
  await expect(newest).toBeInViewport({ ratio: 1 });
  await newest.tap();
  await expect(newest).toHaveCount(0);
  await expect(dock.getByRole("button")).toHaveCount(6);
  await expect(dock.getByRole("button", { name: "Undo Dismissing widgets#16" })).toBeInViewport({ ratio: 1 });
  expect(actions).toHaveLength(0);
});

test("a failed swipe announces the report and reason after leaving Triage", async ({ page, isMobile }) => {
  test.skip(!isMobile, "phone rows");
  const actions = await serveActions(page, () => ({ ok: false, error: "No worker available" }));
  await openSwipeBoard(page);
  const { y, touch } = await issueTouch(page, "n1");
  await touch.startSwipe(94, 137, y);
  await touch.move(304, y);
  await touch.up();
  await expect(page.locator(".swipe-undo")).toContainText("Launching widgets#21");
  await page.locator("#vtab-queue").tap();
  const dock = page.getByRole("region", { name: "Triage actions" });
  await expect(dock.getByRole("alert")).toHaveText(/widgets#21.*No worker available/, { timeout: 10000 });
  expect(actions.map(r => new URL(r.url()).pathname)).toEqual(["/api/new-issues/n1/launch"]);
  expect(actions[0]!.postDataJSON()).toEqual({ target: "acme/widgets#21", nodeId: null });
  await dock.getByRole("button", { name: "Close swipe message" }).tap();
  await expect(dock).toHaveCount(0);
});

test("a short hold, cancellation and a right swipe on a review-only report all leave it alone", async ({ page, isMobile }) => {
  test.skip(!isMobile, "phone rows");
  const pulses = await recordVibrations(page, true);
  const actions = await serveActions(page);
  await openSwipeBoard(page);
  await page.locator(".tele").tap({ position: { x: 4, y: 4 } });
  const { item, y, touch } = await issueTouch(page, "n2");
  await touch.startSwipe(222, 119, y);
  await expect(item.locator(".ni-swipe")).toHaveText("Dismiss");
  await page.waitForTimeout(150);
  await touch.up();
  await expect(item).not.toHaveAttribute("data-swipe");
  await touch.startSwipe(222, 29, y);
  await expect(item).toHaveAttribute("data-ready");
  await touch.cancel();
  await expect(item).not.toHaveAttribute("data-ready");
  expect(await pulses()).toEqual([16]);
  await touch.startSwipe(96, 205, y);
  await touch.up();
  expect(await pulses()).toEqual([16]);
  await expect(item).not.toHaveAttribute("data-swipe");
  await expect(page.locator("#vtab-issues")).toHaveAttribute("aria-selected", "true");
  await expect(page.locator(".swipe-undo, .rmenu, .insp")).toHaveCount(0);
  expect(actions).toHaveLength(0);
});

test("a dismissed report previews Restore and can be left dismissed", async ({ page, isMobile }) => {
  test.skip(!isMobile, "phone rows");
  const actions = await serveActions(page);
  await openSwipeBoard(page);
  await pane(page, "newIssues").getByRole("button", { name: "Show 1 dismissed issue" }).tap();
  const { item, y, touch } = await issueTouch(page, "n4");
  await touch.startSwipe(226, 180, y);
  await touch.move(31, y);
  await expect(item.locator(".ni-swipe")).toHaveText("Restore");
  await touch.up();
  const undo = page.locator(".swipe-undo");
  await expect(undo).toContainText("Restoring ledger#3");
  await undo.getByRole("button", { name: /Undo/ }).tap();
  await expect(undo).toHaveCount(0);
  await expect(item).toBeVisible();
  expect(actions).toHaveLength(0);
});

test("a committed swipe reaches the server once, then a dismissed report can be restored", async ({ page, isMobile }) => {
  test.skip(!isMobile, "phone rows");
  const actions = await serveActions(page);
  const board = state();
  const emit = await liveStream(page, board);
  await openIssues(page, board);
  const { y, touch } = await issueTouch(page, "n3");
  await touch.startSwipe(227, 157, y);
  await touch.move(30, y);
  await touch.up();
  await expect(page.locator(".swipe-undo")).toContainText("Dismissing gizmo#7");
  expect(actions).toHaveLength(0);
  await expect.poll(() => actions.map(r => new URL(r.url()).pathname), { timeout: 10000 }).toEqual(["/api/new-issues/n3/dismiss"]);
  await expect(page.locator(".swipe-undo")).toHaveCount(0);
  await expect(row(page, "n3")).toHaveCount(0);
  const n3 = board.newIssues.find(i => i.id === "n3")!;
  await emit(counted({ ...board, rev: 2, newIssues: board.newIssues.filter(i => i.id !== "n3"), dismissedIssues: [...board.dismissedIssues, { ...n3, dismissed: true, disposition: "dismissed" }] }));
  const undo = page.locator(".nf-undo");
  await expect(undo).toBeInViewport({ ratio: 1 });
  await undo.getByRole("button", { name: /^Undo/ }).tap();
  await expect.poll(() => actions.map(r => new URL(r.url()).pathname)).toEqual(["/api/new-issues/n3/dismiss", "/api/new-issues/n3/restore"]);
});

test("two fingers page over Triage without acting on either row", async ({ page, isMobile }) => {
  test.skip(!isMobile, "phone views");
  const pulses = await recordVibrations(page, true);
  const actions = await serveActions(page);
  await openSwipeBoard(page);
  await page.locator(".tele").tap({ position: { x: 4, y: 4 } });
  const touch = await finger(page);
  const box = (await row(page, "n2").boundingBox())!;
  const y = box.y + box.height - 9;
  await touch.down(255, y, { x: 240, y: y + 56 });
  await touch.move(211, y, { x: 196, y: y + 56 });
  await touch.move(110, y, { x: 95, y: y + 56 });
  await touch.up();
  await expect(page.locator("#vtab-queue")).toHaveAttribute("aria-selected", "true");
  await expect(page.locator(".ni-row, .swipe-undo")).toHaveCount(0);
  expect(await pulses()).toEqual([10]);
  expect(actions).toHaveLength(0);
});

test("adding a second finger to an armed row cancels it without changing pages", async ({ page, isMobile }) => {
  test.skip(!isMobile, "phone rows");
  const actions = await serveActions(page);
  await openSwipeBoard(page);
  const { item, y, touch } = await issueTouch(page, "n2");
  await touch.startSwipe(256, 51, y);
  await expect(item).toHaveAttribute("data-ready");
  await touch.down(51, y, { x: 51, y: y + 60 });
  await expect(item).not.toHaveAttribute("data-swipe");
  await touch.up();
  await expect(page.locator("#vtab-issues")).toHaveAttribute("aria-selected", "true");
  await expect(page.locator(".swipe-undo")).toHaveCount(0);
  expect(actions).toHaveLength(0);
});

test("a pinch on a report zooms the page without navigating or acting", async ({ page, isMobile }) => {
  test.skip(!isMobile, "phone zoom");
  const pulses = await recordVibrations(page, true);
  const actions = await serveActions(page);
  await openSwipeBoard(page);
  await page.locator(".tele").tap({ position: { x: 4, y: 4 } });
  const touch = await finger(page);
  const box = (await row(page, "n2").boundingBox())!;
  const y = box.y + box.height - 9;
  await touch.down(165, y, { x: 225, y });
  for (const d of [12, 25, 45, 68, 98, 122]) {
    await touch.move(165 - d, y, { x: 225 + d, y });
  }
  await touch.up();
  await expect.poll(() => page.evaluate(() => window.visualViewport!.scale)).toBeGreaterThan(1);
  const left = () => page.evaluate(() => window.visualViewport!.offsetLeft);
  const before = await left();
  await touch.down(253, 410);
  await touch.move(204, 410);
  await touch.move(127, 410);
  await touch.up();
  await expect.poll(left).toBeGreaterThan(before + 5);
  expect(await pulses()).toEqual([]);
  await expect(page.locator("#vtab-issues")).toHaveAttribute("aria-selected", "true");
  await expect(page.locator("[data-swipe], .swipe-undo")).toHaveCount(0);
  expect(actions).toHaveLength(0);
});

test("moving two fingers in different directions cannot turn the page", async ({ page, isMobile }) => {
  test.skip(!isMobile, "phone views");
  const actions = await serveActions(page);
  await openSwipeBoard(page);
  const { touch, y } = await issueTouch(page, "n2");
  await touch.down(220, y, { x: 220, y: y + 110 });
  await touch.move(210, y + 55, { x: 100, y: y + 55 });
  await touch.move(164, y + 55, { x: 54, y: y + 55 });
  await touch.up();
  await expect(page.locator(".phone-view")).toHaveCount(1);
  await expect(page.locator("#vtab-issues")).toHaveAttribute("aria-selected", "true");
  await expect(page.locator("[data-swipe], .swipe-undo")).toHaveCount(0);
  expect(actions).toHaveLength(0);
});

test("a touch long press opens a row's menu without inspecting it", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  await openIssues(page);
  await longPress(page, row(page, "n1").locator(".ni-when"));
  const menu = page.getByRole("menu", { name: "Actions for widgets#21" });
  await expect(menu.getByRole("menuitem").first()).toBeFocused();
  await expect(page.getByRole("dialog", { name: "Add retry to the sync loop" })).toHaveCount(0);
  await menu.getByRole("menuitem", { name: "Inspect widgets#21" }).tap();
  await expect(page.getByRole("dialog", { name: "Add retry to the sync loop" })).toBeVisible();
});

test("inspector aligns with row and menu across clean, open-with-merged-PR, and dismissed items", async ({ page }) => {
  const seen = await serveActions(page);
  await openIssues(page);
  await openReport(page, "n3");
  const dlg = page.getByRole("dialog", { name: "Document the gizmo API" });
  await expect(dlg).toBeVisible();
  await expect(dlg.getByRole("navigation", { name: "Breadcrumb" })).toContainText("Triage");
  await expect(dlg.locator(".insp-chip").first()).toHaveText("gizmo#7");
  await expect(dlg.getByText("Note from the filing thread")).toBeVisible();
  await expect(dlg.locator("strong")).toHaveText("review");
  await expect(dlg.getByRole("link", { name: "Open issue gizmo#7 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/gizmo/issues/7");
  await expect(dlg.getByRole("link", { name: "Open the thread that filed gizmo#7" })).toBeVisible();
  await expect(row(page, "n3")).toHaveAttribute("data-inspected", "true");
  await dlg.getByRole("button", { name: "Launch a ticket for gizmo#7" }).click();
  await dlg.getByRole("button", { name: "Dismiss gizmo#7" }).click();
  await expect.poll(() => seen.map((r) => new URL(r.url()).pathname)).toEqual(["/api/new-issues/n3/launch", "/api/new-issues/n3/dismiss"]);
  await page.keyboard.press("Escape");
  await expect(dlg).toHaveCount(0);

  await openReport(page, "n2");
  const d2 = page.getByRole("dialog", { name: "Wire the export button" });
  await expect(d2.getByRole("heading", { name: /Previous coverage/ })).toBeVisible();
  await expect(d2.getByRole("button", { name: /^Launch/ })).toHaveCount(0);
  await expect(d2.getByRole("button", { name: "Relaunch acme/widgets#22" })).toBeVisible();
  await page.keyboard.press("Escape");

  await pane(page, "newIssues").getByRole("button", { name: "Show 1 dismissed issue" }).click();
  await openReport(page, "n4");
  const d4 = page.getByRole("dialog", { name: "Old ledger cleanup" });
  await expect(d4.getByRole("button", { name: /^Launch/ })).toHaveCount(0);
  await d4.getByRole("button", { name: "Restore ledger#3" }).click();
  await expect.poll(() => seen.map((r) => new URL(r.url()).pathname)).toContain("/api/new-issues/n4/restore");
});

test("search filters Triage, distinguishes filtered vs global counts, and finds full refs and URLs", async ({ page }) => {
  await openIssues(page);
  await page.locator("body").press("/");
  await page.keyboard.type("gizmo");
  const p = pane(page, "newIssues");
  await expect(p.locator(".ni-row")).toHaveCount(1);
  await expect(p.locator(".pane-count")).toHaveText("1/3");
  await expect(p.locator(".ni-scope")).toContainText("Showing 1 of 3 to triage matching filter");
  await expect(page.getByRole("tab", { name: "Triage, 3 to triage" })).toBeVisible();
  await page.keyboard.type("zzz");
  await expect(p.getByText("No triage reports match the filter (3 waiting globally).")).toBeVisible();
  await page.keyboard.press("Escape");

  for (const q of ["acme/gizmo#7", "https://github.com/acme/gizmo/issues/7"]) {
    await page.locator("body").press("/");
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.type(q);
    await expect(p.locator(".ni-row")).toHaveCount(1);
    await expect(row(page, "n3")).toBeVisible();
    await page.keyboard.press("Escape");
  }
});

test("the Project picker offers repos seen only in Triage, open or dismissed", async ({ page }) => {
  await openIssues(page);
  await openFilters(page);
  await page.getByRole("button", { name: "Project filter" }).click();
  const pop = page.getByRole("group", { name: "Project filter" });
  await expect(pop.getByRole("checkbox", { name: "acme/gizmo" })).toBeVisible();
  await expect(pop.getByRole("checkbox", { name: "acme/ledger" })).toBeVisible();
  await pop.getByRole("checkbox", { name: "acme/gizmo" }).check();
  await page.keyboard.press("Escape");
  await expect(pane(page, "newIssues").locator(".ni-row")).toHaveCount(1);
  await expect(row(page, "n3")).toBeVisible();
});

test("search counts the dismissed list while it shows", async ({ page }) => {
  const extra = issue("n5", "acme/gizmo", 9, { title: "Retire the gizmo", dismissed: true, dismissedAt: ago(20), dismissedAtLocal: "09:55 MST", disposition: "dismissed", reason: "dismissed" });
  await openIssues(page, state({ dismissedIssues: [...state().dismissedIssues, extra] }));
  const p = pane(page, "newIssues");
  await p.getByRole("button", { name: "Show 2 dismissed issues" }).click();
  await expect(p.locator(".pane-bar")).toContainText("2 dismissed");
  await page.locator("body").press("/");
  await page.keyboard.type("ledger");
  await expect(p.locator(".ni-row")).toHaveCount(1);
  await expect(p.locator(".pane-count")).toHaveText("1/2");
  await expect(p.locator(".pane-bar")).toContainText("1 of 2 dismissed");
});

function handled() {
  const s = state();
  const [n1, n2, n3] = s.newIssues as [Issue, Issue, Issue];
  const routedPr = {
    ...n2,
    disposition: "routed",
    reason: "pr",
    why: "PR #90 is open in worker widgets#22 PR 1/1 under widgets#22.",
    route: { kind: "pr", label: "PR #90", url: "https://github.com/acme/widgets/pull/90", thread: "w-9", link: null, id: null },
    coveredBy: [
      {
        kind: "pr",
        ticket: "widgets#22",
        ticketThread: "tt-1",
        worker: "widgets#22 PR 1/1",
        thread: "w-9",
        link: null,
        status: "running",
        pr: { url: "https://github.com/acme/widgets/pull/90", number: 90, state: "open" },
      },
    ],
  };
  const openMergedPr = {
    ...n3,
    reason: "coverageEnded",
    why: "PR #88 merged, but GitHub still shows the issue open, and nothing else covers it.",
    coveredBy: [
      {
        kind: "merged",
        ticket: "gizmo#7",
        ticketThread: "",
        worker: "gizmo#7 PR 1/1",
        thread: "w-7",
        link: null,
        status: "done",
        pr: { url: "https://github.com/acme/gizmo/pull/88", number: 88, state: "merged" },
      },
    ],
  };
  const unverified = issue("n8", "acme/gizmo", 14, {
    title: "Missing issue on GitHub",
    at: ago(70),
    reason: "unverified",
    why: "GitHub could not find the issue at the last check, so its state is unknown.",
    github: githubState("acme/gizmo", 14, "unknown", { since: ago(40), last: ago(5), reason: "notFound" }),
  });
  const closedNoPr = issue("n5", "acme/gizmo", 8, {
    title: "Retire the old gizmo",
    at: ago(90),
    disposition: "closed",
    reason: "closed",
    why: "Closed on GitHub.",
    coveredBy: [],
  });
  const closedWithPr = issue("n7", "acme/gizmo", 9, {
    title: "Fixed old gizmo",
    at: ago(95),
    disposition: "closed",
    reason: "closed",
    why: "Closed on GitHub.",
    coveredBy: [
      {
        kind: "merged",
        ticket: "gizmo#9",
        ticketThread: "",
        worker: "gizmo#9 PR 1/1",
        thread: "w-99",
        link: null,
        status: "done",
        pr: { url: "https://github.com/acme/gizmo/pull/1090", number: 1090, state: "merged" },
      },
    ],
  });
  const far = "a-much-longer-repository-name-for-widgets#2024";
  const ticketed = issue("n6", "acme/widgets", 23, {
    title: "Tidy the export copy",
    at: ago(100),
    disposition: "routed",
    reason: "ticket",
    why: `The flow holds it for ticket ${far}, which is open for its parent.`,
    route: { kind: "ticket", label: far, url: null, thread: "th-far", link: "https://app.t3.codes/threads/p/th-far", id: null },
  });
  return counted({ ...s, newIssues: [n1, routedPr, openMergedPr, unverified, closedNoPr, closedWithPr, ticketed] });
}

test("mixed coverage on touch and keyboard: closed without PR, open with merged PR, unverified, routed and no duplicate launch", async ({ page }, testInfo) => {
  const h = handled();
  await serveBoard(page, h);
  await page.goto("#issues");
  const p = pane(page, "newIssues");
  const which = p.getByRole("group", { name: "Triage views" });
  const pick = async (re: RegExp) => {
    const btn = which.getByRole("button", { name: re });
    if (testInfo.project.name === "phone") await btn.tap();
    else await btn.click();
  };

  await expect(page.getByRole("tablist", { name: "Board views" }).getByRole("tab", { name: "Triage, 3 to triage" })).toBeVisible();
  await expect(p.locator(".pane-count")).toHaveText("3");
  await expect(p.locator(".ni-row")).toHaveCount(3);
  await expect(which.getByRole("button", { name: "To triage, 3 reports" })).toHaveAttribute("aria-pressed", "true");

  // Open issue with merged PR -> Review status, no Launch button.
  await expect(row(page, "n3").locator(".ni-why")).toHaveText("PR #88 merged, but GitHub still shows the issue open, and nothing else covers it.");
  await expect(await reportAct(page, "n3", "Review status of", "gizmo#7")).toBeVisible();
  await expect(row(page, "n3").getByRole("button", { name: /^Launch/ })).toHaveCount(0);

  // Unverified -> isolated in Unverified view, Review status, no Launch/Relaunch.
  await pick(/^Unverified/);
  await expect(p.locator(".ni-row")).toHaveCount(1);
  const review = await reportAct(page, "n8", "Review status of", "gizmo#14");
  await expect(review).toBeVisible();
  await expect(row(page, "n8").getByRole("button", { name: /^Launch/ })).toHaveCount(0);
  await review.click();
  const unvDlg = page.getByRole("dialog", { name: "Missing issue on GitHub" });
  await expect(unvDlg.getByRole("button", { name: /^Launch|^Relaunch/ })).toHaveCount(0);
  await expect(unvDlg).toContainText("Relaunch requires a current open check on GitHub.");
  await page.keyboard.press("Escape");

  // Routed -> View PR / Follow work, never Launch.
  await pick(/^Routed/);
  await expect(p.locator(".ni-row")).toHaveCount(2);
  await expect(p.locator(".pane-count")).toHaveText("3");
  const list = p.locator(".ni-list");
  expect(await list.evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
  await focusReport(page, "n6");
  await expect(deck(page, "widgets#23").getByRole("link", { name: "Focused: Follow widgets#23 under ticket a-much-longer-repository-name-for-widgets#2024" })).toHaveText("Follow work");
  expect(await list.evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
  if (wide(page)) await expect(row(page, "n2").getByRole("link", { name: "View PR #90 for widgets#22 on GitHub" })).toHaveText("View PR #90");
  await focusReport(page, "n2");
  const follow = deck(page, "widgets#22").getByRole("link", { name: "Focused: View PR #90 for widgets#22 on GitHub" });
  await expect(follow).toHaveText("View PR #90");
  await expect(follow).toHaveAttribute("href", "https://github.com/acme/widgets/pull/90");
  await expect(row(page, "n2").getByRole("button", { name: /^Launch/ })).toHaveCount(0);
  expect(await contrast(row(page, "n2").locator(".ni-why-t"))).toBeGreaterThanOrEqual(4.5);
  expect(await contrast(follow)).toBeGreaterThanOrEqual(4.5);

  await row(page, "n2").locator(".ni-t").click();
  const insp = page.getByRole("dialog", { name: /Wire the export button/ });
  await expect(insp.getByRole("region", { name: "Where its work is" })).toContainText("PR #90 is open in worker widgets#22 PR 1/1 under widgets#22.");
  await expect(insp.getByRole("group", { name: "Actions" }).locator(":scope > *")).toHaveText(["View PR #90", "Dismiss", "Issue"]);
  await page.keyboard.press("Escape");

  // Closed -> closed without PR has only Dismiss; closed with PR has View PR + Dismiss; NEVER Launch.
  await pick(/^Closed/);
  await expect(p.locator(".ni-row")).toHaveCount(2);
  await expect(row(page, "n5").getByRole("button", { name: /^Launch/ })).toHaveCount(0);
  await focusReport(page, "n5");
  await expect(deck(page, "gizmo#8").getByRole("button", { name: /Launch/ })).toHaveCount(0);
  await expect(deck(page, "gizmo#8").getByRole("button", { name: "Dismiss focused report gizmo#8" })).toBeVisible();
  if (wide(page)) await expect(row(page, "n5").locator(".ni-acts > *")).toHaveText(["Dismiss"]);
  await row(page, "n5").locator(".ni-t").click();
  const closedDlg = page.getByRole("dialog", { name: "Retire the old gizmo" });
  await expect(closedDlg.getByRole("button", { name: /^Launch|^Relaunch/ })).toHaveCount(0);
  await expect(closedDlg.getByRole("group", { name: "Actions" }).locator(":scope > *")).toHaveText(["Dismiss", "Issue", "Filing thread"]);
  await page.keyboard.press("Escape");

  await focusReport(page, "n7");
  await expect(deck(page, "gizmo#9").getByRole("link", { name: "Focused: View PR #1090 for gizmo#9 on GitHub" })).toHaveText("View PR #1090");
  await expect(row(page, "n7").getByRole("button", { name: /^Launch/ })).toHaveCount(0);

  await pick(/^All/);
  await expect(p.locator(".ni-row")).toHaveCount(7);
  await expect(page.getByRole("tablist", { name: "Board views" }).getByRole("tab", { name: "Triage, 3 to triage" })).toBeVisible();
  const body = p.locator(".pane-body");
  expect(await body.evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
});

test("Workspace sidebar keeps Triage title and count consistent across refresh and restart", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name === "phone", "Workspace sidebar is desktop/tablet only");
  const s = handled();
  let current: Record<string, unknown> = s;
  await serveBoard(page, s);
  const layouts = await serveLayouts(page);
  await page.route("**/api/state", (route) => route.fulfill({ status: 200, json: current }));
  await page.route("**/api/events", (route) =>
    route.fulfill({ status: 200, contentType: "text/event-stream", body: `event: state\ndata: ${JSON.stringify(current)}\n\n` }),
  );
  await page.goto("#dispatch");
  await pickLayout(page, "workspace");
  await fromMenu(page, "Edit layout");
  await page.getByRole("group", { name: "Dock panes from other views" }).getByRole("button", { name: "Triage" }).click();
  const sidebar = page.getByRole("navigation", { name: "Workspace" });
  await expect(sidebar.getByRole("button", { name: "Triage, 3" })).toBeVisible();
  await expect(pane(page, "newIssues").locator(".pane-title")).toContainText("Triage");
  await expect(pane(page, "newIssues").locator(".pane-count")).toHaveText("3");
  await expect
    .poll(() => Object.keys((layouts.buckets.get("desktop")?.layout as { panels?: object } | undefined)?.panels ?? {}))
    .toContain("newIssues");

  // Simulate service restart (new modelsSession) and page refresh.
  current = { ...s, rev: 1, service: { ...s.service, modelsSession: "restarted-session" } };
  await page.reload();
  await expect(page.getByRole("navigation", { name: "Workspace" }).getByRole("button", { name: "Triage, 3" })).toBeVisible();
  await expect(pane(page, "newIssues").locator(".pane-count")).toHaveText("3");
  await expect(page.getByRole("tab", { name: "Triage, 3 to triage" })).toBeVisible();
});

test("rows keep AA contrast and fit the pane", async ({ page }) => {
  await openIssues(page);
  for (const sel of [".ni-t", ".ni-l", ".ni-when", ".ni-btn", ".ni-seg-btn", ".ni-hd-t"]) {
    expect(await contrast(pane(page, "newIssues").locator(sel).first())).toBeGreaterThanOrEqual(4.5);
  }
  const body = pane(page, "newIssues").locator(".pane-body");
  expect(await body.evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1)).toBe(true);
});

test("context menu launches and restores, and a dismissal updates the list", async ({ page }) => {
  const seen = await serveActions(page);
  const emit = await liveStream(page, state());
  await openIssues(page);
  await row(page, "n1").locator(".ni-sev-col").click({ button: "right" });
  await page.getByRole("menu").getByRole("menuitem", { name: "Launch a ticket for widgets#21" }).click();
  await expect.poll(() => seen.map((r) => new URL(r.url()).pathname)).toEqual(["/api/new-issues/n1/launch"]);
  await page.mouse.move(0, 0);
  await page.getByRole("tablist", { name: "Board views" }).getByRole("tab", { name: /Triage/ }).focus();
  const s = state();
  const [n1, n2, n3] = s.newIssues;
  const d3 = { ...n3, dismissed: true, dismissedAt: new Date().toISOString(), dismissedAtLocal: "10:30 MST", disposition: "dismissed", reason: "dismissed" };
  await emit(counted({ ...s, newIssues: [n2], dismissedIssues: [d3, ...s.dismissedIssues] }));
  await expect(pane(page, "newIssues").locator(".ni-row")).toHaveCount(1);
  void n1;
  const p = pane(page, "newIssues");
  await p.getByRole("button", { name: "Show 2 dismissed issues" }).click();
  await row(page, "n3").locator(".ni-sev-col").click({ button: "right" });
  const menu = page.getByRole("menu", { name: "Actions for gizmo#7" });
  await expect(menu.getByRole("menuitem")).toHaveText(["Inspect", "Open on GitHub", "Open filing thread", "Restore", "Copy reference"]);
  await menu.getByRole("menuitem", { name: "Restore gizmo#7" }).click();
  await expect.poll(() => seen.map((r) => new URL(r.url()).pathname)).toContain("/api/new-issues/n3/restore");
});

test("a live update holds the rows under the pointer so a click hits the row it aimed at", async ({ page }) => {
  const seen = await serveActions(page);
  const emit = await liveStream(page, state());
  await openIssues(page);
  const target = await reportAct(page, "n1", "Dismiss", "widgets#21");
  const box = await target.boundingBox();
  if (!box) throw new Error("no box");
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  const s = state();
  const newer = { ...s.newIssues[0], id: "n9", number: 30, label: "widgets#30", title: "Newer", url: "https://github.com/acme/widgets/issues/30", at: new Date().toISOString() };
  await emit(counted({ ...s, newIssues: [newer, ...s.newIssues] }));
  await expect(page.getByRole("tablist", { name: "Board views" }).getByRole("tab", { name: "Triage, 4 to triage" })).toBeVisible();
  await page.mouse.down();
  await page.mouse.up();
  await expect.poll(() => seen.map((r) => new URL(r.url()).pathname)).toEqual(["/api/new-issues/n1/dismiss"]);
  await page.mouse.move(0, 0);
  await page.locator("body").click({ position: { x: 2, y: 600 } });
  await expect(row(page, "n9")).toBeVisible();
  await expect(row(page, "n9")).toHaveAttribute("data-live", "");
});

test("each action moves its issue once the board catches up", async ({ page }) => {
  let s = state();
  const emit = await liveStream(page, s);
  const seen: string[] = [];
  await page.route(/\/api\/new-issues\/[^/]+\/(launch|dismiss|restore)$/, async (route) => {
    const [id, step] = new URL(route.request().url()).pathname.split("/").slice(-2) as [string, string];
    seen.push(`${step}:${id}`);
    const all = [...s.newIssues, ...s.dismissedIssues];
    const it = all.find((i) => i.id === id);
    const rest = (l: typeof all) => l.filter((i) => i.id !== id);
    if (it && step === "launch") s = { ...s, newIssues: rest(s.newIssues) };
    if (it && step === "dismiss") s = { ...s, newIssues: rest(s.newIssues), dismissedIssues: [{ ...it, dismissed: true, dismissedAt: new Date().toISOString(), dismissedAtLocal: "10:40 MST", disposition: "dismissed", reason: "dismissed" }, ...rest(s.dismissedIssues)] };
    if (it && step === "restore") s = { ...s, dismissedIssues: rest(s.dismissedIssues), newIssues: [{ ...it, dismissed: false, dismissedAt: null, dismissedAtLocal: null, disposition: "triage", reason: "open" }, ...rest(s.newIssues)] };
    s = counted(s);
    await route.fulfill({ status: 200, json: { ok: true } });
    await emit(s);
  });
  await openIssues(page);
  const p = pane(page, "newIssues");
  const away = async () => {
    await page.mouse.move(0, 0);
    await page.getByRole("tablist", { name: "Board views" }).getByRole("tab", { name: /Triage/ }).focus();
  };

  await (await reportAct(page, "n3", "Dismiss", "gizmo#7")).click();
  await away();
  await expect(row(page, "n3")).toHaveCount(0);
  await expect(p.locator(".ni-row")).toHaveCount(2);

  await row(page, "n1").locator(".ni-sev-col").click({ button: "right" });
  await page.getByRole("menu").getByRole("menuitem", { name: "Launch a ticket for widgets#21" }).click();
  await away();
  await expect(row(page, "n1")).toHaveCount(0);

  await p.getByRole("button", { name: "Show 2 dismissed issues" }).click();
  await expect(p.locator(".ni-row")).toHaveCount(2);
  await openReport(page, "n3");
  await page.getByRole("dialog", { name: "Document the gizmo API" }).getByRole("button", { name: "Restore gizmo#7" }).click();
  await page.keyboard.press("Escape");
  await away();
  await expect(row(page, "n3")).toHaveCount(0);
  await row(page, "n4").locator(".ni-sev-col").click({ button: "right" });
  await page.getByRole("menu").getByRole("menuitem", { name: "Restore ledger#3" }).click();
  await away();
  await expect(p.getByRole("button", { name: "Show triage" })).toHaveCount(0);
  await expect(p.locator(".ni-row")).toHaveCount(3);
  await expect(row(page, "n3")).toBeVisible();
  await expect(row(page, "n4")).toBeVisible();
  expect(seen).toEqual(["dismiss:n3", "launch:n1", "restore:n3", "restore:n4"]);
});

test("a row that leaves above the pointer keeps its height, so a click hits the row it aimed at", async ({ page }) => {
  const seen = await serveActions(page);
  const emit = await liveStream(page, state());
  await openIssues(page);
  const target = await reportAct(page, "n2", "Dismiss", "widgets#22");
  const box = await target.boundingBox();
  if (!box) throw new Error("no box");
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  const s = state();
  await emit(counted({ ...s, newIssues: s.newIssues.slice(1) }));
  await expect(row(page, "n1")).toHaveAttribute("data-gone", "");
  expect(await target.boundingBox()).toEqual(box);
  await page.mouse.down();
  await page.mouse.up();
  await expect.poll(() => seen.map((r) => new URL(r.url()).pathname)).toEqual(["/api/new-issues/n2/dismiss"]);
});

test("an arrival held behind focus shows as N new and appears on click with Live tag and unselected", async ({ page }) => {
  const emit = await liveStream(page, state());
  await openIssues(page);
  const p = pane(page, "newIssues");
  await p.getByRole("button", { name: "Repository" }).focus();
  const s = state();
  const newer = { ...s.newIssues[0]!, id: "n9", number: 30, label: "widgets#30", title: "Newer", url: "https://github.com/acme/widgets/issues/30", at: new Date().toISOString() };
  await emit(counted({ ...s, newIssues: [newer, ...s.newIssues] }));
  const more = p.getByRole("button", { name: "Show 1 live arrival in Triage" });
  await expect(more).toHaveText("1 new");
  await expect(row(page, "n9")).toHaveCount(0);
  await more.press("Enter");
  await expect(row(page, "n9")).toBeVisible();
  await expect(row(page, "n9")).toHaveAttribute("data-live", "");
  await expect(more).toHaveCount(0);
  await expect(p.locator(".ni-row .ni-t").first()).toBeFocused();
  await expect(await pickBox(page, "n9", "widgets#30")).not.toBeChecked();
});

test("a row that gains cover badges above the pointer does not move the row it aimed at", async ({ page }) => {
  const seen = await serveActions(page);
  const emit = await liveStream(page, state());
  await openIssues(page);
  const target = await reportAct(page, "n3", "Dismiss", "gizmo#7");
  await target.scrollIntoViewIfNeeded();
  const box = await target.boundingBox();
  if (!box) throw new Error("no box");
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  const s = state();
  const many = [90, 91, 92, 93, 94, 95].map((n) => ({
    kind: "pr",
    ticket: "widgets#21",
    ticketThread: "tt-2",
    worker: `widgets#21 PR ${n}`,
    thread: `w-${n}`,
    link: null,
    status: "running",
    pr: { url: `https://github.com/acme/widgets/pull/${n}`, number: n, state: "open" },
  }));
  await emit(counted({ ...s, newIssues: [{ ...s.newIssues[0]!, coveredBy: many }, ...s.newIssues.slice(1)] }));
  await expect(page.getByRole("tablist", { name: "Board views" }).getByRole("tab", { name: "Triage, 3 to triage" })).toBeVisible();
  expect(await target.boundingBox()).toEqual(box);
  await page.mouse.down();
  await page.mouse.up();
  await expect.poll(() => seen.map((r) => new URL(r.url()).pathname)).toEqual(["/api/new-issues/n3/dismiss"]);
});

test("the dismissed list stays put under the pointer when another client restores its last issue", async ({ page }) => {
  const seen = await serveActions(page);
  const emit = await liveStream(page, state());
  await openIssues(page);
  const p = pane(page, "newIssues");
  await p.getByRole("button", { name: "Show 1 dismissed issue" }).click();
  const target = await reportAct(page, "n4", "Restore", "ledger#3");
  const box = await target.boundingBox();
  if (!box) throw new Error("no box");
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  const s = state();
  await emit(
    counted({
      ...s,
      newIssues: [...s.newIssues, { ...s.dismissedIssues[0]!, dismissed: false, dismissedAt: null, dismissedAtLocal: null, disposition: "triage", reason: "open", why: "Open on GitHub, and nothing on the board covers it." }],
      dismissedIssues: [],
    }),
  );
  await expect(row(page, "n4")).toHaveAttribute("data-gone", "");
  await expect(p.getByRole("list", { name: "Dismissed issues" })).toBeVisible();
  await page.mouse.down();
  await page.mouse.up();
  await page.mouse.move(0, 0);
  await p.getByRole("button", { name: "Repository" }).focus();
  await page.getByRole("tablist", { name: "Board views" }).getByRole("tab", { name: /Triage/ }).focus();
  await expect(p.getByRole("list", { name: "Triage" })).toBeVisible();
  expect(seen).toEqual([]);
});

test("closing the only selected report during a pointer hold keeps the list stationary so Dismiss hits the aimed row", async ({ page }) => {
  const seen = await serveActions(page);
  const emit = await liveStream(page, state());
  await openIssues(page);
  await (await pickBox(page, "n1", "widgets#21")).click();
  await expect(pane(page, "newIssues").getByRole("region", { name: "Selection actions" })).toBeVisible();

  const target = await reportAct(page, "n2", "Dismiss", "widgets#22");
  await target.scrollIntoViewIfNeeded();
  const box = await target.boundingBox();
  if (!box) throw new Error("no box");
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);

  // Live update confirms n1 closed while pointer holds over n2's Dismiss button.
  const s = state();
  const closedN1 = {
    ...s.newIssues[0]!,
    disposition: "closed",
    reason: "closed",
    why: "Closed on GitHub.",
    github: { ...s.newIssues[0]!.github, state: "closed", closedAt: new Date().toISOString() },
  };
  await emit(counted({ ...s, newIssues: [closedN1, ...s.newIssues.slice(1)] }));
  await expect(row(page, "n1")).toHaveAttribute("data-gone", "");
  await expect(pane(page, "newIssues").getByRole("region", { name: "Selection actions" })).toHaveCount(0);
  expect(await target.boundingBox()).toEqual(box);

  await page.mouse.down();
  await page.mouse.up();
  await expect.poll(() => seen.map((r) => new URL(r.url()).pathname)).toEqual(["/api/new-issues/n2/dismiss"]);
});

test("prepared Relaunch stops immediately if the board confirms the issue closed before submit", async ({ page }) => {
  const seen = await serveActions(page);
  const emit = await liveStream(page, state());
  await openIssues(page);
  await (await reportAct(page, "n2", "Review status of", "widgets#22")).click();
  const dlg = page.getByRole("dialog", { name: "Wire the export button" });
  await dlg.getByRole("button", { name: "Relaunch acme/widgets#22" }).click();
  await expect(dlg.getByRole("button", { name: "Confirm relaunch acme/widgets#22" })).toBeVisible();

  const s = state();
  const closedN2 = {
    ...s.newIssues[1]!,
    disposition: "closed",
    reason: "closed",
    why: "Closed on GitHub.",
    github: { ...s.newIssues[1]!.github, state: "closed", closedAt: new Date().toISOString() },
  };
  await emit(counted({ ...s, newIssues: [s.newIssues[0]!, closedN2, s.newIssues[2]!] }));
  await expect(dlg.getByRole("button", { name: /^Confirm relaunch/ })).toHaveCount(0);
  await expect(dlg.getByText(/Relaunch stopped: acme\/widgets#22 was confirmed closed on GitHub\./)).toBeVisible();
  expect(seen).toEqual([]);
});

test("mixed live arrival and backlog update during a hold do not reflow the toolbar or shift Dismiss", async ({ page }, testInfo) => {
  if (testInfo.project.name === "desktop") {
    await page.setViewportSize({ width: 450, height: 800 });
  }
  const seen = await serveActions(page);
  const routed = issue("n6", "acme/widgets", 31, {
    title: "Routed backlog item",
    disposition: "routed",
    reason: "worker",
    why: "Worker widgets#31 PR 1/1 is on it.",
    route: { kind: "worker", label: "widgets#31 PR 1/1", url: null, thread: "w-31", link: "https://app.t3.codes/threads/p/w-31", id: null },
  });
  const s0 = state({ newIssues: [...state().newIssues, routed] });
  const emit = await liveStream(page, s0);
  await openIssues(page, s0);

  const target = await reportAct(page, "n2", "Dismiss", "widgets#22");
  await target.scrollIntoViewIfNeeded();
  const box = await target.boundingBox();
  if (!box) throw new Error("no box");
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);

  const brandNew = issue("n9", "acme/widgets", 99, { title: "Brand new live report", at: new Date().toISOString() });
  const entered = { ...routed, disposition: "triage", reason: "coverageEnded", why: "Worker finished.", route: null };
  await emit(counted({ ...s0, newIssues: [brandNew, ...state().newIssues, entered] }));

  const more = pane(page, "newIssues").getByRole("button", { name: "Show 1 live arrival and 1 updated report in Triage" });
  await expect(more).toHaveText("2 changes");
  expect(await target.boundingBox()).toEqual(box);

  await page.mouse.down();
  await page.mouse.up();
  await expect.poll(() => seen.map((r) => new URL(r.url()).pathname)).toEqual(["/api/new-issues/n2/dismiss"]);
});

test("changes waiting behind a hold never move the rows or the controls at any width", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name === "phone", "The phone width is covered by the test above");
  const emit = await liveStream(page, state());
  await openIssues(page);
  const p = pane(page, "newIssues");
  const s = state();
  const newer = issue("n9", "acme/widgets", 99, { title: "Brand new live report", at: new Date().toISOString() });
  for (const width of [390, 660, 720, 1000, 1120, 1280, 1600]) {
    await page.mouse.move(0, 0);
    await page.setViewportSize({ width, height: 800 });
    await emit(s);
    await expect(row(page, "n9")).toHaveCount(0);
    await row(page, "n3").hover();
    const places = () => p.locator(".ni-row, .ni-seg-btn, .lead-h").evaluateAll((els) => els.map((el) => [Math.round(el.getBoundingClientRect().left), Math.round(el.getBoundingClientRect().top)]));
    const before = await places();
    await emit(counted({ ...s, newIssues: [newer, ...s.newIssues] }));
    const more = p.getByRole("button", { name: "Show 1 live arrival in Triage" });
    await expect(more).toBeVisible();
    expect(await places(), `${width}px`).toEqual(before);
    const [pill, controls] = [(await more.boundingBox())!, await p.locator(".ni-seg-btn, .ni-row, .lead-h").evaluateAll((els) => els.map((el) => el.getBoundingClientRect().toJSON() as DOMRect))];
    expect(controls.filter((c) => c.left < pill.x + pill.width && c.right > pill.x && c.top < pill.y + pill.height && c.bottom > pill.y), `${width}px`).toEqual([]);
  }
});

test("a report waiting behind a hold on an empty list never covers the controls", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name === "phone", "Sets its own widths");
  const bare = counted({ ...state(), newIssues: [] });
  const emit = await liveStream(page, state());
  await openIssues(page);
  await page.mouse.move(0, 0);
  const p = pane(page, "newIssues");
  for (const width of [390, 720, 1280]) {
    await page.mouse.move(0, 0);
    await page.setViewportSize({ width, height: 800 });
    await emit(bare);
    await p.locator(".ni-ctl .ni-seg-btn").first().hover();
    const newer = issue("n9", "acme/widgets", 99, { title: "Brand new live report", at: new Date().toISOString() });
    await emit(counted({ ...bare, newIssues: [newer] }));
    const more = p.getByRole("button", { name: "Show 1 live arrival in Triage" });
    await expect(more, `${width}px`).toBeVisible();
    const pill = (await more.boundingBox())!;
    expect(pill.x + pill.width, `${width}px`).toBeLessThanOrEqual(width);
    const controls = await p.locator(".ni-seg-btn, .ni-flip, .lead-h, .ni-empty, .ni-empty button, .st-hd, .st-row .ni-btn").evaluateAll((els) => els.map((el) => el.getBoundingClientRect().toJSON() as DOMRect));
    expect(controls.filter((c) => c.left < pill.x + pill.width && c.right > pill.x && c.top < pill.y + pill.height && c.bottom > pill.y), `${width}px`).toEqual([]);
  }
});

const missedTaps = (p: Locator) =>
  p.locator(".ni-seg-btn, .ni-flip, .ni-chk, .ni-hd-next, .ni-more:not([data-off]), .nf-btn, .nf-icon, .nf-mini, .ni-empty button, .st-title, .st-row .ni-btn, .st-more").evaluateAll(async (els) => {
    const settling = document.getAnimations().filter((a) => Number.isFinite(a.effect?.getComputedTiming().endTime));
    await Promise.allSettled(settling.map((a) => a.finished));
    return els
      .filter((el) => el.getClientRects().length > 0)
      .flatMap((el) => {
        const r = el.getBoundingClientRect();
        const s = getComputedStyle(el);
        const top = r.top + parseFloat(s.borderTopWidth) + 1;
        const bottom = r.bottom - parseFloat(s.borderBottomWidth) - 1;
        const x = r.left + r.width / 2;
        const tall = Math.max((el.closest("label") ?? el).getBoundingClientRect().height, parseFloat(getComputedStyle(el, "::after").height) || 0);
        const small = Math.round(tall) < 44 ? [`${el.textContent || el.className} is ${tall}px tall`] : [];
        const hit = [top, bottom].filter((y) => y < innerHeight).map((y) => [y, document.elementFromPoint(x, y)] as const);
        return [...small, ...hit.filter(([, by]) => !el.contains(by)).map(([y, by]) => `${el.textContent || el.className} at ${Math.round(y)} gives ${by?.className}`)];
      });
  });

test("a tap on a control's visible face never lands on its neighbour", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone", "Touch only");
  await openIssues(page);
  const p = pane(page, "newIssues");
  await p.getByRole("button", { name: "Select", exact: true }).tap();
  expect(await missedTaps(p)).toEqual([]);
  await page.setViewportSize({ width: 820, height: 1000 });
  await p.locator(".ni-by .ni-seg-btn", { hasText: "Repo" }).tap();
  await expect(p.locator(".ni-hd-next").first()).toBeVisible();
  expect(await missedTaps(p)).toEqual([]);
});

test("a report waiting behind a touch on an empty list takes no tap from its neighbours", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone", "Touch only");
  const bare = counted({ ...state(), newIssues: [] });
  const emit = await liveStream(page, state());
  await openIssues(page);
  const p = pane(page, "newIssues");
  await emit(bare);
  await p.getByRole("button", { name: /^To triage/ }).tap();
  await emit(counted({ ...bare, newIssues: [issue("n9", "acme/widgets", 99, { title: "Brand new live report", at: new Date().toISOString() })] }));
  const more = p.getByRole("button", { name: "Show 1 live arrival in Triage" });
  await expect(more).toBeVisible();
  expect(await missedTaps(p)).toEqual([]);

  const open = counted({ ...state(), newIssues: state().newIssues.filter((i) => i.disposition === "triage") });
  await emit(open);
  await p.getByRole("button", { name: /^Closed/ }).tap();
  await expect(p.locator(".ni-empty").getByRole("button", { name: /^To triage/ })).toBeVisible();
  await emit(counted({ ...open, newIssues: [...open.newIssues, issue("n10", "acme/widgets", 100, { title: "Closed while you look", at: new Date().toISOString(), disposition: "closed", reason: "closed" })] }));
  await expect(more).toBeVisible();
  expect(await missedTaps(p)).toEqual([]);
});

test("a phone opens a sorted report from anywhere on its row, and nothing runs off a narrow screen", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone", "Touch only");
  const merged = { kind: "merged", ticket: "", ticketThread: "", worker: "", thread: "t-1", link: null, status: null, pr: { url: "https://github.com/acme/widgets/pull/88", number: 88, state: "merged" } };
  const repo = "acme/a-repository-with-quite-a-long-name";
  await serveBoard(
    page,
    counted(
      state({
        newIssues: [
          issue("n5", "acme/gizmo", 8, { title: "Closed bug", disposition: "closed", reason: "closed", why: "Closed on GitHub.", coveredBy: [merged] }),
          issue("n6", repo, 12345, {
            disposition: "routed",
            reason: "pr",
            route: { kind: "pr", label: "PR #123456", url: `https://github.com/${repo}/pull/123456`, thread: null, link: null, id: null },
          }),
          issue("n7", repo, 12346, {
            disposition: "routed",
            reason: "ticket",
            route: { kind: "ticket", label: `${repo}#12340`, url: null, thread: null, link: null, id: null },
          }),
        ],
      }),
    ),
  );
  await page.setViewportSize({ width: 320, height: 1100 });
  await page.goto("#issues");
  const p = pane(page, "newIssues");
  await expect(p.locator(".st-row")).toHaveCount(4);
  await expect(p.locator('.st-row[data-key="n7"]').getByText("#12340")).toHaveCount(1);
  expect(await missedTaps(p)).toEqual([]);
  const wide = await p.locator(".st-row, .st-row *").evaluateAll((els) => els.filter((el) => el.getBoundingClientRect().right > innerWidth).map((el) => el.className));
  expect(wide).toEqual([]);
  await p.locator('.st-row[data-key="n5"] .ni-cov-b').evaluate((el) => {
    el.scrollIntoView({ block: "center" });
    const r = el.getBoundingClientRect();
    return [r.x + r.width / 2, r.y + r.height / 2] as const;
  }).then(([x, y]) => page.touchscreen.tap(x, y));
  await expect(page.getByRole("dialog", { name: /Closed bug/ })).toBeVisible();
});

test("the phone keeps checkboxes behind Select, and Done puts them away with the selection", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone", "Wide panes show the checkbox on hover");
  await openIssues(page);
  const p = pane(page, "newIssues");
  const boxes = p.locator(".ni-chk");
  await expect(boxes.first()).toBeHidden();
  await p.getByRole("button", { name: "Select", exact: true }).tap();
  const n1 = row(page, "n1").getByRole("checkbox", { name: "Select widgets#21" });
  await n1.tap();
  await expect(n1).toBeChecked();
  await expect(p.getByRole("region", { name: "Selection actions" })).toBeVisible();
  await n1.tap();
  await expect(n1).toBeVisible();
  await n1.tap();
  await p.getByRole("button", { name: "Done", exact: true }).tap();
  await expect(boxes.first()).toBeHidden();
  await expect(p.getByRole("region", { name: "Selection actions" })).toHaveCount(0);
  await p.getByRole("button", { name: "Select", exact: true }).tap();
  await expect(n1).not.toBeChecked();
});

test("many batch dismissal errors scroll inside the alert and keep the report list, deselection, and Retry reachable", async ({ page }) => {
  const many = Array.from({ length: 24 }, (_, idx) =>
    issue(`n${idx + 1}`, "acme/widgets", 100 + idx, { title: `Batch failure report ${idx + 1}` }),
  );
  const s = counted({ ...state(), newIssues: many, dismissedIssues: [] });
  await serveBoard(page, s);
  await page.route("**/api/new-issues/*/dismiss", (route) =>
    route.fulfill({ status: 500, contentType: "application/json", body: JSON.stringify({ error: "store locked" }) }),
  );
  await page.goto("#issues");

  const root = pane(page, "newIssues");
  await expect(root.locator(".ni-row")).toHaveCount(24);
  await (await pickBox(page, "n1", "widgets#100")).click();
  await root.getByRole("button", { name: "Select visible (24)" }).click();
  const dismissBtn = root.getByRole("button", { name: "Dismiss 24 selected reports locally" });
  await dismissBtn.focus();
  await page.keyboard.press("Enter");

  const retryBtn = root.getByRole("button", { name: "Retry failed (24)" });
  await expect(retryBtn).toBeVisible();
  await expect(retryBtn).toBeFocused();

  const errList = root.locator(".ni-err-list");
  const errMetrics = await errList.evaluate((el) => ({ scrollH: el.scrollHeight, clientH: el.clientHeight }));
  expect(errMetrics.scrollH).toBeGreaterThan(errMetrics.clientH);

  const listBox = await root.locator(".ni-list").boundingBox();
  expect(listBox).not.toBeNull();
  expect(listBox!.height).toBeGreaterThanOrEqual(120);

  // Operator can still deselect a failed row directly in the report list while the alert is open.
  const chk1 = row(page, "n1").getByRole("checkbox", { name: "Select widgets#100" });
  await chk1.click();
  await expect(chk1).not.toBeChecked();
  await expect(root.getByRole("button", { name: "Dismiss 23 selected reports locally" })).toBeVisible();
});

test("closing an offscreen focused selected report during a pointer hold does not scroll the aimed Dismiss button away", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 600 });
  const seen = await serveActions(page);
  const emit = await liveStream(page, state());
  await openIssues(page);
  await (await pickBox(page, "n1", "widgets#21")).click();
  await expect(pane(page, "newIssues").getByRole("region", { name: "Selection actions" })).toBeVisible();

  const target = await reportAct(page, "n2", "Dismiss", "widgets#22");
  await target.scrollIntoViewIfNeeded();
  const box = await target.boundingBox();
  if (!box) throw new Error("no box");
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);

  const s = state();
  const closedN1 = {
    ...s.newIssues[0]!,
    disposition: "closed",
    reason: "closed",
    why: "Closed on GitHub.",
    github: { ...s.newIssues[0]!.github, state: "closed", closedAt: new Date().toISOString() },
  };
  await emit(counted({ ...s, newIssues: [closedN1, ...s.newIssues.slice(1)] }));
  await expect(row(page, "n1")).toHaveAttribute("data-gone", "");
  await expect(pane(page, "newIssues").getByRole("region", { name: "Selection actions" })).toHaveCount(0);
  expect(await target.boundingBox()).toEqual(box);

  await page.mouse.down();
  await page.mouse.up();
  await expect.poll(() => seen.map((r) => new URL(r.url()).pathname)).toEqual(["/api/new-issues/n2/dismiss"]);
});
