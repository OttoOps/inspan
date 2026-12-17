import { expect, test, type Page, type Request } from "@playwright/test";
import { boardState, contrast, liveStream, openFilters, pane, serveBoard, watchCsp } from "./board";
import { longPress } from "./touch";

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

function issue(id: string, repo: string, number: number, extra: Record<string, unknown> = {}) {
  const short = repo.split("/")[1];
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
    dismissed: false,
    dismissedAt: null as string | null,
    dismissedAtLocal: null as string | null,
    restoredAt: null,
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
    }),
    issue("n3", "acme/gizmo", 7, { title: "Document the gizmo API", at: ago(60), note: "Filed from **review**." }),
  ];
  const dismissedIssues = [
    issue("n4", "acme/ledger", 3, { title: "Old ledger cleanup", dismissed: true, dismissedAt: ago(10), dismissedAtLocal: "10:05 MST", disposition: "dismissed", reason: "dismissed", why: "Dismissed by hand; Restore puts it back." }),
  ];
  return counted({ ...boardState(), newIssues, dismissedIssues, counts: { cards: 0, tickets: 0, running: 0, settled: 0, newIssues: 0 }, ...over });
}

async function serveActions(page: Page, reply: (step: string) => unknown = () => ({ ok: true })): Promise<Request[]> {
  const seen: Request[] = [];
  await page.route(/\/api\/new-issues\/[^/]+\/(launch|dismiss|restore)$/, (route) => {
    seen.push(route.request());
    const step = route.request().url().split("/").pop() ?? "";
    return route.fulfill({ status: 200, json: reply(step) });
  });
  return seen;
}

async function openIssues(page: Page, s = state()): Promise<void> {
  await serveBoard(page, s);
  await page.goto("#issues");
  await expect(page.getByRole("tablist", { name: "Board views" }).getByRole("tab", { name: /New issues/ })).toHaveAttribute("aria-selected", "true");
  await expect(pane(page, "newIssues").locator(".ni-row")).toHaveCount(3);
  await expect(page.getByRole("tabpanel", { name: /^New issues/ })).toHaveAttribute("id", "view-issues");
}

const row = (page: Page, id: string) => pane(page, "newIssues").locator(`.ni-row[data-key="${id}"]`);
const status = (page: Page) => pane(page, "newIssues").locator(".ni-pane > [role=status]");

test("switches to New issues by tab, digit, g key and hash", async ({ page }) => {
  await serveBoard(page, state());
  await page.goto("");
  await expect(page.locator('[data-pane="needs"]')).toBeVisible();
  const tab = page.getByRole("tablist", { name: "Board views" }).getByRole("tab", { name: "New issues, 3 to triage" });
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

test("groups by repository, filing thread and newest", async ({ page }) => {
  await openIssues(page);
  const p = pane(page, "newIssues");
  const heads = p.locator(".ni-hd");
  await expect(heads).toHaveText(["acme/widgets2", "acme/gizmo1"]);
  await p.getByRole("button", { name: "Filing thread" }).click();
  await expect(heads).toHaveText(["Fix flaky sync2", "Export work1"]);
  await expect(status(page)).toHaveText("New issues grouped by filing thread.");
  await p.getByRole("button", { name: "Newest" }).click();
  await expect(heads).toHaveCount(0);
  await expect(p.locator(".ni-row .ni-l")).toHaveText(["widgets#21", "widgets#22", "gizmo#7"]);
  await page.reload();
  await expect(p.getByRole("button", { name: "Newest" })).toHaveAttribute("aria-pressed", "true");
});

test("launches, and shows a failed launch", async ({ page }) => {
  let fail = false;
  const seen = await serveActions(page, () => (fail ? { ok: false, error: "launch cap reached", card: "c7" } : { ok: true }));
  await openIssues(page);
  await row(page, "n1").getByRole("button", { name: "Launch a ticket for widgets#21" }).click();
  await expect.poll(() => seen.map((r) => new URL(r.url()).pathname)).toEqual(["/api/new-issues/n1/launch"]);
  await expect(status(page)).toHaveText("Launched widgets#21.");
  const covered = row(page, "n2").getByRole("button", { name: /^Launch another ticket for widgets#22, already covered: PR #90 is open/ });
  await expect(covered).toHaveText("Launch anyway");
  fail = true;
  await covered.click();
  await expect(pane(page, "newIssues").getByRole("alert")).toContainText("launch cap reached (card c7)");
  await pane(page, "newIssues").getByRole("alert").getByRole("button", { name: "Close" }).click();
  await expect(pane(page, "newIssues").getByRole("alert")).toHaveCount(0);
});

test("dismisses, shows dismissed and restores", async ({ page }) => {
  const seen = await serveActions(page);
  await openIssues(page);
  const p = pane(page, "newIssues");
  await row(page, "n3").getByRole("button", { name: "Dismiss gizmo#7" }).click();
  await expect.poll(() => seen.map((r) => new URL(r.url()).pathname)).toEqual(["/api/new-issues/n3/dismiss"]);
  await expect(status(page)).toHaveText("Dismissed gizmo#7.");
  const flip = p.getByRole("button", { name: "Show 1 dismissed issues" });
  await flip.click();
  await expect(p.getByRole("button", { name: "Show new issues" })).toHaveAttribute("aria-pressed", "true");
  await expect(p.locator(".ni-row")).toHaveCount(1);
  await expect(row(page, "n4")).toContainText("dismissed");
  await expect(row(page, "n4").getByRole("button", { name: /^Launch/ })).toHaveCount(0);
  await row(page, "n4").getByRole("button", { name: "Restore ledger#3" }).click();
  await expect.poll(() => seen.map((r) => new URL(r.url()).pathname)).toContain("/api/new-issues/n4/restore");
  await expect(status(page)).toHaveText("Restored ledger#3.");
  await p.getByRole("button", { name: "Show new issues" }).click();
  await expect(p.locator(".ni-row")).toHaveCount(3);
});

test("offers the dismissed list when nothing is new", async ({ page }) => {
  await serveBoard(page, state({ newIssues: [] }));
  await page.goto("#issues");
  const p = pane(page, "newIssues");
  await expect(p.getByText("No new issues.")).toBeVisible();
  await p.locator(".ni-route").click();
  await expect(row(page, "n4")).toBeVisible();
});

test("row context menu runs each action by mouse and keyboard", async ({ page }) => {
  const seen = await serveActions(page);
  await openIssues(page);
  await row(page, "n1").locator(".ni-when").click({ button: "right" });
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
  await expect(m2.getByRole("menuitem", { name: /Launch another ticket/ })).toHaveText("Launch anyway");
  await expect(m2.getByRole("menuitem", { name: /filing thread/ })).toHaveCount(0);
  await page.keyboard.press("d");
  await expect(m2.getByRole("menuitem", { name: "Dismiss widgets#22" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(m2).toHaveCount(0);
  await expect(title).toBeFocused();
  await expect.poll(() => seen.map((r) => new URL(r.url()).pathname)).toEqual(["/api/new-issues/n2/dismiss"]);

  await row(page, "n3").locator(".ni-when").click({ button: "right" });
  await page.getByRole("menu").getByRole("menuitem", { name: "Inspect gizmo#7" }).click();
  await expect(page.getByRole("dialog", { name: "Document the gizmo API" })).toBeVisible();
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

test("inspector shows the issue and runs Launch, Dismiss and Restore", async ({ page }) => {
  const seen = await serveActions(page);
  await openIssues(page);
  await row(page, "n3").locator(".ni-when").click();
  const dlg = page.getByRole("dialog", { name: "Document the gizmo API" });
  await expect(dlg).toBeVisible();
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

  await row(page, "n2").locator(".ni-when").click();
  const d2 = page.getByRole("dialog", { name: "Wire the export button" });
  await expect(d2.getByRole("heading", { name: /Already covered/ })).toBeVisible();
  await expect(d2.getByRole("button", { name: /^Launch another ticket for widgets#22/ })).toHaveText("Launch anyway");
  await page.keyboard.press("Escape");

  await pane(page, "newIssues").getByRole("button", { name: "Show 1 dismissed issues" }).click();
  await row(page, "n4").locator(".ni-when").click();
  const d4 = page.getByRole("dialog", { name: "Old ledger cleanup" });
  await expect(d4.getByRole("button", { name: /^Launch/ })).toHaveCount(0);
  await d4.getByRole("button", { name: "Restore ledger#3" }).click();
  await expect.poll(() => seen.map((r) => new URL(r.url()).pathname)).toContain("/api/new-issues/n4/restore");
});

test("search filters New issues and counts the matches", async ({ page }) => {
  await openIssues(page);
  await page.locator("body").press("/");
  await page.keyboard.type("gizmo");
  const p = pane(page, "newIssues");
  await expect(p.locator(".ni-row")).toHaveCount(1);
  await expect(p.locator(".pane-count")).toHaveText("1/3");
  await page.keyboard.type("zzz");
  await expect(p.getByText("No new issues match the filter.")).toBeVisible();
});

test("search finds an issue by its full owner/repo#N ref or its URL", async ({ page }) => {
  await openIssues(page);
  const p = pane(page, "newIssues");
  for (const q of ["acme/gizmo#7", "https://github.com/acme/gizmo/issues/7"]) {
    await page.locator("body").press("/");
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.type(q);
    await expect(p.locator(".ni-row")).toHaveCount(1);
    await expect(row(page, "n3")).toBeVisible();
    await page.keyboard.press("Escape");
  }
});

test("the Project picker offers repos seen only in New issues, open or dismissed", async ({ page }) => {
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
  const extra = issue("n5", "acme/gizmo", 9, { title: "Retire the gizmo", dismissed: true, dismissedAt: ago(20), dismissedAtLocal: "09:55 MST" });
  await openIssues(page, state({ dismissedIssues: [...state().dismissedIssues, extra] }));
  const p = pane(page, "newIssues");
  await p.getByRole("button", { name: "Show 2 dismissed issues" }).click();
  await expect(p.locator(".pane-bar")).toContainText("2 dismissed");
  await page.locator("body").press("/");
  await page.keyboard.type("ledger");
  await expect(p.locator(".ni-row")).toHaveCount(1);
  await expect(p.locator(".pane-count")).toHaveText("1/2");
  await expect(p.locator(".pane-bar")).toContainText("1 dismissed");
});

function handled() {
  const s = state();
  const [n1, n2, n3] = s.newIssues as [Issue, Issue, Issue];
  const routed = {
    ...n2,
    disposition: "routed",
    reason: "pr",
    why: "PR #90 is open in worker widgets#22 PR 1/1 under widgets#22.",
    route: { kind: "pr", label: "PR #90", url: "https://github.com/acme/widgets/pull/90", thread: "w-9", link: null, id: null },
  };
  const back = { ...n3, reason: "coverageEnded", why: "PR #88 merged, but GitHub still shows the issue open, and nothing else covers it." };
  const closed = issue("n5", "acme/gizmo", 8, { title: "Retire the old gizmo", at: ago(90), disposition: "closed", reason: "closed", why: "Closed on GitHub." });
  const far = "a-much-longer-repository-name-for-widgets#2024";
  const ticketed = issue("n6", "acme/widgets", 23, {
    title: "Tidy the export copy",
    at: ago(100),
    disposition: "routed",
    reason: "ticket",
    why: `The flow holds it for ticket ${far}, which is open for its parent.`,
    route: { kind: "ticket", label: far, url: null, thread: "th-far", link: "https://app.t3.codes/threads/p/th-far", id: null },
  });
  return counted({ ...s, newIssues: [n1, routed, back, closed, ticketed] });
}

test("the tab counts only issues to triage, and a routed or closed issue shows its route with no launch", async ({ page }) => {
  await serveBoard(page, handled());
  await page.goto("#issues");
  const p = pane(page, "newIssues");
  const which = p.getByRole("group", { name: "Which new issues" });
  await expect(page.getByRole("tablist", { name: "Board views" }).getByRole("tab", { name: "New issues, 2 to triage" })).toBeVisible();
  await expect(p.locator(".pane-count")).toHaveText("2");
  await expect(p.locator(".ni-row")).toHaveCount(2);
  await expect(which.getByRole("button", { name: "To triage, 2 issues" })).toHaveAttribute("aria-pressed", "true");
  await expect(row(page, "n3").locator(".ni-why")).toHaveText("PR #88 merged, but GitHub still shows the issue open, and nothing else covers it.");
  await expect(row(page, "n1").locator(".ni-why")).toHaveCount(0);

  await which.getByRole("button", { name: "Routed, 2 issues" }).click();
  await expect(p.locator(".ni-row")).toHaveCount(2);
  await expect(p.locator(".pane-count")).toHaveText("2");
  await expect(which.getByRole("button", { name: "Routed, 2 issues" })).toHaveText("Routed2");
  const list = p.locator(".ni-list");
  expect(await list.evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
  await expect(row(page, "n6").getByRole("link", { name: "Follow widgets#23 under ticket a-much-longer-repository-name-for-widgets#2024" })).toBeVisible();
  const follow = row(page, "n2").getByRole("link", { name: "Follow widgets#22 in PR #90 on GitHub" });
  await expect(follow).toHaveText("Open PR #90");
  await expect(follow).toHaveAttribute("href", "https://github.com/acme/widgets/pull/90");
  await expect(row(page, "n2").getByRole("button", { name: /^Launch/ })).toHaveCount(0);
  await expect(row(page, "n2").locator(".ni-why")).toHaveText("PR #90 is open in worker widgets#22 PR 1/1 under widgets#22.");
  expect(await contrast(row(page, "n2").locator(".ni-why-t"))).toBeGreaterThanOrEqual(4.5);
  expect(await contrast(follow)).toBeGreaterThanOrEqual(4.5);

  await row(page, "n2").locator(".ni-t").click();
  const insp = page.getByRole("dialog", { name: /Wire the export button/ });
  await expect(insp.getByRole("region", { name: "Where its work is" })).toContainText("PR #90 is open in worker widgets#22 PR 1/1 under widgets#22.");
  await expect(insp.getByRole("group", { name: "Actions" }).locator(":scope > *")).toHaveText(["Open issue on GitHub", "Open PR #90", "Dismiss", "Launch anyway"]);
  await page.keyboard.press("Escape");

  await which.getByRole("button", { name: "Closed, 1 issue" }).click();
  await expect(p.locator(".ni-row")).toHaveCount(1);
  await expect(p.locator(".pane-count")).toHaveText("2");
  await expect(row(page, "n5").getByRole("button", { name: /^Launch/ })).toHaveCount(0);
  await expect(row(page, "n5").locator(".ni-acts > *")).toHaveText(["Dismiss"]);

  await which.getByRole("button", { name: "All, 5 issues" }).click();
  await expect(p.locator(".ni-row")).toHaveCount(5);
  await expect(p.locator(".pane-count")).toHaveText("2");
  await expect(page.getByRole("tablist", { name: "Board views" }).getByRole("tab", { name: "New issues, 2 to triage" })).toBeVisible();
  const body = p.locator(".pane-body");
  expect(await body.evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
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
  await row(page, "n1").locator(".ni-when").click({ button: "right" });
  await page.getByRole("menu").getByRole("menuitem", { name: "Launch a ticket for widgets#21" }).click();
  await expect.poll(() => seen.map((r) => new URL(r.url()).pathname)).toEqual(["/api/new-issues/n1/launch"]);
  await page.mouse.move(0, 0);
  await page.getByRole("tablist", { name: "Board views" }).getByRole("tab", { name: /New issues/ }).focus();
  const s = state();
  const [n1, n2, n3] = s.newIssues;
  const d3 = { ...n3, dismissed: true, dismissedAt: new Date().toISOString(), dismissedAtLocal: "10:30 MST" };
  await emit(counted({ ...s, newIssues: [n2], dismissedIssues: [d3, ...s.dismissedIssues] }));
  await expect(pane(page, "newIssues").locator(".ni-row")).toHaveCount(1);
  void n1;
  const p = pane(page, "newIssues");
  await p.getByRole("button", { name: "Show 2 dismissed issues" }).click();
  await row(page, "n3").locator(".ni-when").click({ button: "right" });
  const menu = page.getByRole("menu", { name: "Actions for gizmo#7" });
  await expect(menu.getByRole("menuitem")).toHaveText(["Inspect", "Open on GitHub", "Open filing thread", "Restore", "Copy reference"]);
  await menu.getByRole("menuitem", { name: "Restore gizmo#7" }).click();
  await expect.poll(() => seen.map((r) => new URL(r.url()).pathname)).toContain("/api/new-issues/n3/restore");
});

test("a live update holds the rows under the pointer so a click hits the row it aimed at", async ({ page }) => {
  const seen = await serveActions(page);
  const emit = await liveStream(page, state());
  await openIssues(page);
  const target = row(page, "n1").getByRole("button", { name: "Dismiss widgets#21" });
  const box = await target.boundingBox();
  if (!box) throw new Error("no box");
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  const s = state();
  const newer = { ...s.newIssues[0], id: "n9", number: 30, label: "widgets#30", title: "Newer", url: "https://github.com/acme/widgets/issues/30", at: new Date().toISOString() };
  await emit(counted({ ...s, newIssues: [newer, ...s.newIssues] }));
  await expect(page.getByRole("tablist", { name: "Board views" }).getByRole("tab", { name: "New issues, 4 to triage" })).toBeVisible();
  await page.mouse.down();
  await page.mouse.up();
  await expect.poll(() => seen.map((r) => new URL(r.url()).pathname)).toEqual(["/api/new-issues/n1/dismiss"]);
  await page.mouse.move(0, 0);
  await page.locator("body").click({ position: { x: 2, y: 600 } });
  await expect(row(page, "n9")).toBeVisible();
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
    await page.getByRole("tablist", { name: "Board views" }).getByRole("tab", { name: /New issues/ }).focus();
  };

  await row(page, "n3").getByRole("button", { name: "Dismiss gizmo#7" }).click();
  await away();
  await expect(row(page, "n3")).toHaveCount(0);
  await expect(p.locator(".ni-row")).toHaveCount(2);

  await row(page, "n1").locator(".ni-when").click({ button: "right" });
  await page.getByRole("menu").getByRole("menuitem", { name: "Launch a ticket for widgets#21" }).click();
  await away();
  await expect(row(page, "n1")).toHaveCount(0);

  await p.getByRole("button", { name: "Show 2 dismissed issues" }).click();
  await expect(p.locator(".ni-row")).toHaveCount(2);
  await row(page, "n3").locator(".ni-when").click();
  await page.getByRole("dialog", { name: "Document the gizmo API" }).getByRole("button", { name: "Restore gizmo#7" }).click();
  await page.keyboard.press("Escape");
  await away();
  await expect(row(page, "n3")).toHaveCount(0);
  await row(page, "n4").locator(".ni-when").click({ button: "right" });
  await page.getByRole("menu").getByRole("menuitem", { name: "Restore ledger#3" }).click();
  await away();
  await expect(p.getByRole("button", { name: "Show new issues" })).toHaveCount(0);
  await expect(p.locator(".ni-row")).toHaveCount(3);
  await expect(row(page, "n3")).toBeVisible();
  await expect(row(page, "n4")).toBeVisible();
  expect(seen).toEqual(["dismiss:n3", "launch:n1", "restore:n3", "restore:n4"]);
});

test("a row that leaves above the pointer keeps its height, so a click hits the row it aimed at", async ({ page }) => {
  const seen = await serveActions(page);
  const emit = await liveStream(page, state());
  await openIssues(page);
  const target = row(page, "n2").getByRole("button", { name: "Dismiss widgets#22" });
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

test("an arrival held behind focus shows as N new and appears on click", async ({ page }) => {
  const emit = await liveStream(page, state());
  await openIssues(page);
  const p = pane(page, "newIssues");
  await p.getByRole("button", { name: "Repository" }).focus();
  const s = state();
  const newer = { ...s.newIssues[0]!, id: "n9", number: 30, label: "widgets#30", title: "Newer", url: "https://github.com/acme/widgets/issues/30", at: new Date().toISOString() };
  await emit(counted({ ...s, newIssues: [newer, ...s.newIssues] }));
  const more = p.getByRole("button", { name: "Show 1 new in New issues" });
  await expect(more).toHaveText("1 new");
  await expect(row(page, "n9")).toHaveCount(0);
  await more.press("Enter");
  await expect(row(page, "n9")).toBeVisible();
  await expect(more).toHaveCount(0);
  await expect(p.locator(".ni-row .ni-t").first()).toBeFocused();
});

test("a row that gains cover badges above the pointer does not move the row it aimed at", async ({ page }) => {
  const seen = await serveActions(page);
  const emit = await liveStream(page, state());
  await openIssues(page);
  const target = row(page, "n3").getByRole("button", { name: "Dismiss gizmo#7" });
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
  await expect(page.getByRole("tablist", { name: "Board views" }).getByRole("tab", { name: "New issues, 3 to triage" })).toBeVisible();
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
  await p.getByRole("button", { name: "Show 1 dismissed issues" }).click();
  const target = row(page, "n4").getByRole("button", { name: "Restore ledger#3" });
  const box = await target.boundingBox();
  if (!box) throw new Error("no box");
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  const s = state();
  await emit(counted({ ...s, newIssues: [...s.newIssues, { ...s.dismissedIssues[0]!, dismissed: false, dismissedAt: null, dismissedAtLocal: null, disposition: "triage", reason: "open", why: "Open on GitHub, and nothing on the board covers it." }], dismissedIssues: [] }));
  await expect(row(page, "n4")).toHaveAttribute("data-gone", "");
  await expect(p.getByRole("list", { name: "Dismissed issues" })).toBeVisible();
  await page.mouse.down();
  await page.mouse.up();
  await page.mouse.move(0, 0);
  await p.getByRole("button", { name: "Repository" }).focus();
  await page.getByRole("tablist", { name: "Board views" }).getByRole("tab", { name: /New issues/ }).focus();
  await expect(p.getByRole("list", { name: "New issues" })).toBeVisible();
  expect(seen).toEqual([]);
});
