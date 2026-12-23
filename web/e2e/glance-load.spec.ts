import { expect, test, type Locator, type Page } from "@playwright/test";
import { contrast, FakeLayouts, fromMenu, liveStream, pane, phoneSection, pinFonts, searchBox, serveBoard, serveLayouts, watchCsp } from "./board";
import { asksFor, INITIATIVES, loadBoard, loadFlow, loadHistory, MOVEMENT, OPEN_PRS, SNOOZED_ON, STALLED, URGENT, type DueCount } from "./load";
import { setPrefs } from "./parity";

const SHOTS = process.env.EVIDENCE_SHOTS;
const DEMO = process.env.GLANCE_DEMO;

const LAPTOP = [1280, 800] as const;
const TALL = [1440, 2560] as const;
const PHONE = [390, 844] as const;
const DUES: DueCount[] = [0, 1, 6];
const THEMES = ["dark", "light"] as const;

let violations: (() => Promise<string[]>) | null = null;
const fullMessage = (c: { ticket: string }) => `The sync tests on ${c.ticket} passed on the release branch, so this merge can land.`;
const CARDS = new Map((asksFor(6, [URGENT]) as { id: string; handle: string; ticket: string }[]).map((c) => [c.id, c]));

test.beforeEach(async ({ page }) => {
  await pinFonts(page);
});

test.afterEach(async ({}, info) => {
  if (!violations || info.status === "skipped") return;
  const seen = await violations();
  violations = null;
  expect(seen).toEqual([]);
});

interface Open {
  size?: readonly [number, number];
  zoom?: number;
  due?: DueCount;
  theme?: (typeof THEMES)[number];
  saved?: string | null;
  state?: object;
}

async function open(page: Page, { size = LAPTOP, zoom = 100, due = 0, theme = "dark", saved = null, state }: Open = {}) {
  violations = await watchCsp(page);
  await page.setViewportSize({ width: Math.round((size[0] * 100) / zoom), height: Math.round((size[1] * 100) / zoom) });
  await setPrefs(page, theme, "dispatch");
  const board = state ?? loadBoard(asksFor(due));
  const layouts = new FakeLayouts(saved);
  await serveBoard(page, board, layouts);
  await page.route(/\/api\/flow$/, (route) => route.fulfill({ status: 200, json: loadFlow() }));
  await page.route(/\/api\/msg\/[^/]+$/, (route) => {
    const handle = decodeURIComponent(new URL(route.request().url()).pathname.split("/").at(-1) ?? "");
    return [...CARDS.values()].some((c) => c.handle === handle) ? route.fulfill({ status: 200, json: { body: fullMessage([...CARDS.values()].find((c) => c.handle === handle)!) } }) : route.fulfill({ status: 404, json: { error: "no such message" } });
  });
  await page.route(/\/api\/cards\/[^/]+\/context$/, (route) => {
    const c = CARDS.get(decodeURIComponent(new URL(route.request().url()).pathname.split("/").at(-2) ?? ""));
    return c ? route.fulfill({ status: 200, json: { handle: c.handle, thread: c.ticket, message: fullMessage(c) } }) : route.fulfill({ status: 404, json: { error: "no such card" } });
  });
  await serveLayouts(page, layouts);
  let rev = 1;
  const emit = await liveStream(page, board);
  await page.goto("./");
  await expect(pane(page, "needs")).toBeVisible();
  await page.evaluate(() => document.fonts.ready);
  if (page.viewportSize()!.width > 720 && (!saved || saved === "glance")) await page.getByRole("button", { name: /Board details/ }).click();
  await away(page);
  return { layouts, emit: (next: object) => emit({ ...next, rev: (rev += 1) }) };
}

async function away(page: Page) {
  await page.mouse.move(2, 2);
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
}

async function shoot(page: Page, name: string) {
  if (!SHOTS) return;
  await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
  await page.screenshot({ path: `${SHOTS}/${name}.png`, scale: "css" });
}

const line = (page: Page) => pane(page, "needs").locator(".nc-glance");
const tiles = (page: Page) => pane(page, "needs").locator("article.nc");
const ini = (page: Page) => pane(page, "initiatives");
const rows = (page: Page) => ini(page).locator("tbody tr[data-init]");
const effort = (page: Page, id: string) => ini(page).locator(`tr[data-init="${id}"]`);
const moveHead = (page: Page) => ini(page).getByRole("region", { name: "Last hour" }).locator(".mv-head");
const drawer = (page: Page) => page.getByRole("dialog");
const settled = (l: Locator) => l.evaluate((el) => Promise.allSettled(el.getAnimations().map((a) => a.finished)));
const tab = (page: Page, name: string) => page.getByRole("tab", { name, exact: true });
const lastHour = `Last hour · ${MOVEMENT.merges} PRs merged · ${MOVEMENT.starts} tickets started`;

async function noSideways(page: Page) {
  const wide = await page.evaluate(() => {
    const out: string[] = [];
    if (document.documentElement.scrollWidth > window.innerWidth) out.push(`page ${document.documentElement.scrollWidth} > ${window.innerWidth}`);
    for (const body of document.querySelectorAll<HTMLElement>("[data-pane] .pane-body")) {
      if (body.offsetParent !== null && body.scrollWidth > body.clientWidth + 1) out.push(`${body.closest("[data-pane]")?.getAttribute("data-pane")} ${body.scrollWidth} > ${body.clientWidth}`);
    }
    return out;
  });
  expect(wide, "no sideways scroll on the page or in a pane").toEqual([]);
}

async function noEmptyFooters(page: Page) {
  const empty = await page.evaluate(() =>
    [...document.querySelectorAll<HTMLElement>('[data-pane] tfoot, [data-pane] [class*="foot"]')]
      .filter((el) => el.offsetParent !== null && el.getBoundingClientRect().height > 0 && !el.textContent?.trim())
      .map((el) => `${el.closest("[data-pane]")?.getAttribute("data-pane")} ${el.tagName.toLowerCase()}.${el.className}`),
  );
  expect(empty, "every footer shown has something in it").toEqual([]);
}

async function inferenceOff(page: Page) {
  await expect(ini(page).locator(".ini-g-wait[data-inferred], .ini-g-phase")).toHaveCount(0);
  await expect(ini(page)).not.toContainText("Likely");
  await expect(effort(page, "track:billing").locator('.ini-g-wait[data-wait="ci"]')).toContainText("Waiting for CI");
}

async function readable(l: Locator, what: string, theme: string) {
  await whole(l, what);
  expect(await contrast(l), `${theme} ${what}`).toBeGreaterThanOrEqual(4.5);
}

async function unobscured(row: Locator) {
  return row.evaluate((el) => {
    const body = el.closest(".pane-body")!.getBoundingClientRect();
    const r = el.getBoundingClientRect();
    const top = Math.max(r.top, body.top);
    const bottom = Math.min(r.bottom, body.bottom);
    if (bottom - top < 8) return false;
    const hit = document.elementFromPoint(r.left + 24, (top + bottom) / 2);
    return !!hit && el.contains(hit);
  });
}

async function whole(l: Locator, what: string) {
  await expect(l, what).toBeInViewport({ ratio: 1 });
}

async function still(l: Locator) {
  let was = "";
  await expect
    .poll(async () => {
      const now = JSON.stringify(await l.boundingBox());
      const same = now === was;
      was = now;
      return same;
    })
    .toBe(true);
  return JSON.parse(was) as { x: number; y: number; width: number; height: number };
}

async function shownIn(row: Locator) {
  return row.evaluate((el) => {
    const body = el.closest(".pane-body")!.getBoundingClientRect();
    const pin = el.closest(".pane-body")!.querySelector(".ini-inv-pin")?.getBoundingClientRect();
    const r = el.getBoundingClientRect();
    return r.top >= Math.max(body.top, pin && pin.bottom <= r.bottom ? pin.bottom : body.top) - 1 && r.bottom <= body.bottom + 1;
  });
}

async function glanceReads(page: Page, due: DueCount) {
  await expect(page.locator(".bench")).toHaveAttribute("data-preset", "glance");
  await expect(line(page)).toContainText(due ? `${due} due` : "Nothing needs you now");
  await expect(line(page).getByRole("button", { name: "2 snoozed" })).toBeVisible();
  await expect(rows(page)).toHaveCount(INITIATIVES.length);
  await expect(ini(page).locator("tfoot")).toHaveCount(0);
  await expect(moveHead(page)).toContainText(lastHour);
  await expect(effort(page, STALLED).locator(".ini-g-health")).toContainText("Stalled 6h");
  await expect(effort(page, STALLED).getByRole("button", { name: /in Needs you$/ })).toHaveCount(0);
  await expect(effort(page, SNOOZED_ON).locator(".ini-g-state")).toContainText("2 snoozed");
  await expect(effort(page, "run-sync").locator(".ini-g-done")).toContainText("5/12 done");
  const inv = ini(page).locator(".ini-inv-row[data-inv]");
  await expect(inv).toHaveCount(2);
  await expect(inv.filter({ hasText: "Silent 6h" })).toContainText("Docs refresh");
  await expect(inv.filter({ hasText: "Worker failed" })).toContainText("Search reindex");
  await inferenceOff(page);
}

test.describe("Glance under a realistic load at desktop sizes", () => {
  test.skip(({ isMobile }) => isMobile, "Glance is the default for desktop-class widths");

  for (const size of [LAPTOP, TALL]) {
    const [w, h] = size;
    for (const theme of THEMES) {
      for (const due of DUES) {
        test(`opens Glance with ${due} due at ${w} by ${h} in ${theme}: what needs you, movement, the stall and progress on the first screen`, async ({ page }) => {
          const { layouts } = await open(page, { size, due, theme });
          await glanceReads(page, due);
          await whole(line(page), "the decision line");
          if (due) {
            await expect(tiles(page)).toHaveCount(1);
            await readable(tiles(page).first().locator(".nc-target"), "the top ask's target", theme);
            const answers = tiles(page).first().getByRole("button", { name: /, reply to c\d+ / });
            await expect(answers).toHaveCount(2);
            for (const answer of await answers.all()) await readable(answer, "each answer of the top ask", theme);
          }
          await whole(moveHead(page), "the last hour");
          await whole(ini(page).locator(".ini-inv-pin"), "the Needs investigation heading");
          await whole(ini(page).locator(".ini-inv-row[data-inv]").first(), "the first stop");
          await whole(ini(page).locator(".ini-inv-row[data-inv]").filter({ hasText: "Silent 6h" }), "the stall");
          await whole(rows(page).first(), "the first initiative");
          if (h > 2000) for (const row of await rows(page).all()) await whole(row, "every initiative on a tall desktop");
          expect(await contrast(line(page).locator(".nc-glance-say")), `${theme} decision line`).toBeGreaterThanOrEqual(4.5);
          expect(await contrast(moveHead(page).locator(".mv-n").first()), `${theme} last hour`).toBeGreaterThanOrEqual(4.5);
          expect(await contrast(rows(page).first().locator(".ini-name")), `${theme} initiative name`).toBeGreaterThanOrEqual(4.5);
          await noSideways(page);
          await noEmptyFooters(page);
          expect(layouts.puts, "opening Glance saves nothing").toEqual([]);
          if (w === LAPTOP[0] ? theme === "dark" || due === 1 : theme === "dark" && due === 6) await shoot(page, `after-glance-${w}x${h}-${due}-due-${theme}`);
        });
      }
    }

    test(`Show all lists all six asks with no cap at ${w} by ${h}, and Initiatives keeps its rows in reach`, async ({ page }) => {
      await open(page, { size, due: 6 });
      const dock = (await page.locator(".bench-dock .workbench").boundingBox())?.height ?? 0;
      const all = pane(page, "needs").getByRole("button", { name: "Show all 6" });
      await all.focus();
      await page.keyboard.press("Enter");
      await expect(tiles(page)).toHaveCount(6);
      await away(page);
      if (h > 2000) {
        for (const t of await tiles(page).all()) await whole(t.locator(".nc-target"), "every ask's target on a tall desktop");
        await expect.poll(() => pane(page, "needs").locator(".pane-body").evaluate((el) => el.scrollHeight <= el.clientHeight + 1), "Needs you shows every ask without a scroll").toBe(true);
        for (const row of await rows(page).all()) await whole(row, "every initiative on a tall desktop");
        await expect.poll(() => ini(page).locator(".pane-body").evaluate((el) => el.scrollHeight <= el.clientHeight + 1), "Initiatives shows every row without a scroll").toBe(true);
      } else {
        await expect.poll(async () => (await page.locator(".dv-groupview").filter({ has: ini(page) }).boundingBox())?.height ?? 0).toBeGreaterThan(dock * 0.35);
      }
      await whole(rows(page).first(), "the first initiative");
      await expect(rows(page)).toHaveCount(INITIATIVES.length);
      await noSideways(page);
      await noEmptyFooters(page);
      if (h > 2000) await shoot(page, `after-glance-${w}x${h}-show-all`);
    });
  }

  test("every issue and all 17 pull requests are a tab away, and each initiative opens its full details", async ({ page }) => {
    await open(page, { due: 1 });
    await tab(page, "PRs in progress").click();
    const prs = pane(page, "prs");
    await expect(prs).toBeVisible();
    await expect(prs.locator(".pane-count, .count").first()).toHaveText(String(OPEN_PRS.length));
    await tab(page, "Issues in progress").click();
    await expect(pane(page, "issues").locator(".pane-count, .count").first()).toHaveText("23");
    await tab(page, "Initiatives").click();
    for (const { id, name } of INITIATIVES) {
      await effort(page, id).locator(".ini-go").click();
      await expect(drawer(page).getByRole("heading", { level: 2 })).toHaveText(name);
      await expect(drawer(page).getByRole("region", { name: /Open tickets/ }).locator("li")).toHaveCount(INITIATIVES.find((i) => i.id === id)!.threads.length);
      await page.keyboard.press("Escape");
      await expect(drawer(page)).toHaveCount(0);
      await expect(effort(page, id).locator(".ini-go")).toBeFocused();
    }
    await effort(page, SNOOZED_ON).locator(".ini-go").click();
    const asks = drawer(page).getByRole("region", { name: /^Needs you/ }).locator("[data-ask-item]");
    await expect(asks).toHaveCount(2);
    await expect(asks.nth(0)).toContainText(/Snoozed, wakes in 4\dm, at (?:\d{4}-\d{2}-\d{2} )?\d{2}:\d{2} · ready when after the release branch is cut/);
    await expect(asks.nth(1)).toContainText(/Snoozed, wakes in (2h 5\dm|3h 0m)/);
    await page.keyboard.press("Escape");
    await tiles(page).first().getByRole("button", { name: "Open full message" }).click();
    await expect(tiles(page).first()).toHaveAttribute("data-card", "c1");
    await expect(page.getByRole("dialog")).toContainText(fullMessage(CARDS.get("c1")!));
    await expect(page.getByRole("dialog")).toContainText("The thread's last message is the message above.");
    await expect(page.getByRole("dialog")).not.toContainText("has changed since it was shown");
  });

  test("a first ask that arrives while the pointer rests on an initiative is named in the line, and nothing in Initiatives moves", async ({ page }) => {
    const { emit } = await open(page, { due: 0 });
    const go = effort(page, "run-sync").locator(".ini-go");
    await go.hover();
    const box = await still(go);
    await emit(loadBoard(asksFor(0, [URGENT])));
    await expect(line(page)).toContainText("1 due");
    const jump = line(page).getByRole("button", { name: /^Go to / });
    await whole(jump, "the new ask's target in the line");
    await expect(jump).toContainText("acme/console#991");
    expect(await go.boundingBox()).toEqual(box);
    await jump.hover();
    await whole(tiles(page).first().locator(".nc-target"), "the new ask's target once the pointer moves to its name");
    await jump.focus();
    await page.keyboard.press("Tab");
    await expect(jump).not.toBeFocused();
    const at = await still(jump);
    await expect(jump).toBeVisible();
    await page.mouse.click(at.x + at.width / 2, at.y + at.height / 2);
    await expect(tiles(page).first()).toBeFocused();
    await expect(tiles(page).first()).toHaveAttribute("data-card", "c9");
    await away(page);
    await expect(jump).toHaveCount(0);
  });

  test("from the keyboard, the line's name for a first ask brings it into view while the pointer still rests on an initiative", async ({ page }) => {
    const { emit } = await open(page, { due: 0 });
    const go = effort(page, "run-sync").locator(".ini-go");
    await go.hover();
    const box = await still(go);
    await emit(loadBoard(asksFor(0, [URGENT])));
    const jump = line(page).getByRole("button", { name: /^Go to / });
    await jump.focus();
    await page.keyboard.press("Enter");
    await expect(tiles(page).first()).toBeFocused();
    await whole(tiles(page).first().locator(".nc-target"), "the new ask's target");
    expect(await go.boundingBox()).toEqual(box);
  });

  test("the two snoozes on one initiative wake apart, each into the due count", async ({ page }) => {
    await page.clock.install();
    await open(page, { due: 1 });
    await expect(line(page).getByRole("button", { name: "2 snoozed" })).toBeVisible();
    await page.clock.fastForward("46:00");
    await expect(line(page)).toContainText("2 due");
    await expect(line(page).getByRole("button", { name: "1 snoozed" })).toBeVisible();
    await page.clock.fastForward("02:15:00");
    await expect(line(page)).toContainText("3 due");
    await expect(line(page).getByRole("button", { name: /snoozed$/ })).toHaveCount(0);
  });

  for (const listed of [false, true]) {
    test(`a snooze that wakes while the pointer rests on the top ask joins the list behind it, with the snoozed list ${listed ? "open" : "closed"}`, async ({ page }) => {
      await page.clock.install();
      const soon = new Date(Date.now() + 30_000).toISOString();
      const asks = (asksFor(1) as { id: string }[]).map((c) => (c.id === "s1" ? { ...c, snoozedUntil: soon } : c));
      await open(page, { state: loadBoard(asks) });
      await expect(line(page)).toContainText("1 due");
      if (listed) {
        await line(page).getByRole("button", { name: /snoozed$/ }).click();
        await expect(line(page).locator(".nc-snz")).toHaveCount(2);
      }
      const merge = tiles(page).first().getByRole("button", { name: /^merge, reply to c1/ });
      await merge.hover();
      const box = await still(merge);
      await page.clock.runFor("00:31");
      await expect(line(page)).toContainText("2 due");
      await expect(line(page)).not.toContainText("offline");
      await expect(tiles(page).first()).toHaveAttribute("data-card", "c1");
      await expect(pane(page, "needs").getByRole("button", { name: "Show all 2" })).toBeVisible();
      await expect(pane(page, "needs").getByRole("button", { name: /Show 1 new/ })).toHaveCount(0);
      expect(await merge.boundingBox()).toEqual(box);
      if (listed) {
        await expect(line(page).locator(".nc-snz")).toHaveCount(2);
        await expect(line(page).getByRole("button", { name: /is awake and back in Needs you$/ })).toHaveAttribute("aria-disabled", "true");
        await away(page);
        await expect(line(page).locator(".nc-snz")).toHaveCount(1);
      }
    });
  }

  test("details open on first use after the background load of the inspector failed", async ({ page }) => {
    let blocked = true;
    await page.addInitScript(() => window.addEventListener("vite:preloadError", () => document.documentElement.setAttribute("data-warm-failed", "")));
    await page.route(/\/inspector-[^/]+\.(js|css)$/, (route) => (blocked ? route.abort() : route.continue()));
    await open(page, { due: 1 });
    await expect(page.locator("html[data-warm-failed]"), "the background load ran and failed").toHaveCount(1);
    blocked = false;
    await effort(page, "run-search").locator(".ini-go").click();
    await expect(drawer(page).getByRole("heading", { level: 2 })).toHaveText("Search reindex");
    await expect(page.getByText("did not load")).toHaveCount(0);
  });

  test("a newly urgent request arrives while a row's details are open and while the pointer rests on an answer, and nothing moves under either", async ({ page }) => {
    const { emit } = await open(page, { due: 1 });
    await effort(page, "track:billing").locator(".ini-go").click();
    const d = drawer(page);
    await expect(d.getByRole("heading", { level: 2 })).toHaveText("Billing");
    await expect(d.getByRole("button", { name: "Go to Needs you, 1 card" })).toBeVisible();
    await page.mouse.move(2, 2);
    const heading = await still(d.getByRole("heading", { level: 2 }));

    await emit(loadBoard(asksFor(1, [URGENT])));
    await expect(d.getByRole("button", { name: "Go to Needs you, 2 cards" })).toBeVisible();
    await expect(d.getByRole("heading", { level: 2 })).toHaveText("Billing");
    expect(await d.getByRole("heading", { level: 2 }).boundingBox()).toEqual(heading);
    await expect(d.getByRole("region", { name: /^Needs you/ }).locator('[data-ask-item="c9"]')).toContainText("Retry the run, or revert #991?");
    await expect(line(page)).toContainText("2 due");
    await shoot(page, "after-glance-1280x800-urgent-while-inspecting");
    await page.keyboard.press("Escape");
    await expect(drawer(page)).toHaveCount(0);
    await expect(effort(page, "track:billing").locator(".ini-go")).toBeFocused();
    await away(page);
    await ini(page).locator(".pane-body").evaluate((el) => (el.scrollTop = 0));
    await expect(effort(page, "track:billing").locator(".ini-g-health")).toContainText("Blocked on you", { timeout: 10_000 });
    await expect(tiles(page).first()).toHaveAttribute("data-card", "c9");
    await whole(tiles(page).first().locator(".nc-target"), "the urgent ask's target");

    await emit(loadBoard(asksFor(1)));
    await expect(line(page)).toContainText("1 due");
    const merge = tiles(page).first().getByRole("button", { name: /^merge, reply to c1/ });
    await merge.hover();
    const box = await merge.boundingBox();
    await emit(loadBoard(asksFor(1, [URGENT])));
    await expect(pane(page, "needs").getByRole("button", { name: /Show 1 new/ })).toBeVisible();
    await expect(line(page)).toContainText("2 due");
    expect(await merge.boundingBox()).toEqual(box);
    await expect(tiles(page).first()).toHaveAttribute("data-card", "c1");
    await away(page);
    await expect(tiles(page).first()).toHaveAttribute("data-card", "c9");
    await whole(tiles(page).first().locator(".nc-target"), "the urgent ask's target once the pointer leaves");
  });

  test("offline, Glance says so rather than nothing due, holds the answers and still opens every detail", async ({ page }) => {
    await open(page, { due: 1 });
    await expect.poll(() => page.evaluate(() => performance.getEntriesByType("resource").some((e) => /\/inspector-[^/]+\.js$/.test(e.name))), "the details load while online").toBe(true);
    await page.context().setOffline(true);
    await expect(line(page)).toContainText("Board offline");
    await expect(line(page)).not.toContainText("Nothing needs you now");
    await expect(tiles(page).first().getByRole("button", { name: /^merge, reply to/ })).toHaveAttribute("aria-disabled", "true");
    await expect(rows(page)).toHaveCount(INITIATIVES.length);
    await expect(effort(page, STALLED).locator(".ini-g-health")).toContainText("Stalled 6h");
    await moveHead(page).click();
    await expect(ini(page).getByRole("region", { name: "Last hour" })).toContainText(/offline/i);
    await effort(page, "run-search").locator(".ini-go").click();
    await expect(drawer(page).getByRole("heading", { level: 2 })).toHaveText("Search reindex");
    await expect(drawer(page).getByRole("region", { name: /Needs investigation/ })).toContainText("Worker failed");
    await page.keyboard.press("Escape");
    await noSideways(page);
    await shoot(page, "after-glance-1280x800-offline");
  });

  test("a filter narrows the asks, the last hour and the rows together, and never says nothing needs you while it hides an ask", async ({ page }) => {
    await open(page, { due: 1 });
    const box = await searchBox(page);
    await box.fill("atlas");
    await expect(line(page)).toContainText("1 due, hidden by the filter");
    await expect(line(page)).not.toContainText("Nothing needs you now");
    await expect(rows(page)).toHaveCount(2);
    await expect(effort(page, "run-search")).toBeVisible();
    await expect(effort(page, "run-graph")).toBeVisible();
    await expect(moveHead(page)).toContainText("Last hour · 1 PR merged · 2 tickets started");
    await away(page);
    await shoot(page, "after-glance-1280x800-filtered");

    await box.fill("docs refresh");
    await expect(rows(page)).toHaveCount(1);
    await expect(effort(page, STALLED).locator(".ini-g-health")).toContainText("Stalled 6h");
    await expect(moveHead(page)).toContainText("No changes match the filter");

    await box.fill("jobs#14");
    await expect(rows(page)).toHaveCount(1);
    await expect(effort(page, SNOOZED_ON).locator(".ini-g-state")).toContainText("2 snoozed");
    await box.fill("");
    await expect(line(page)).toContainText("1 due");
    await expect(rows(page)).toHaveCount(INITIATIVES.length);
  });

  test("the keyboard reaches the asks, every stop and row, their details, the snoozed asks and the other lists", async ({ page }) => {
    await open(page, { due: 6 });
    const more = line(page).getByRole("button", { name: "2 snoozed" });
    await more.focus();
    await page.keyboard.press("Enter");
    await expect(pane(page, "needs").getByRole("list", { name: "Snoozed" }).getByRole("button", { name: /^Wake / })).toHaveCount(2);
    await page.keyboard.press("Enter");
    await expect(more).toHaveAttribute("aria-expanded", "false");

    await page.getByRole("link", { name: "Skip to Initiatives" }).focus();
    await page.keyboard.press("Enter");
    const inv = ini(page).locator(".ini-inv-row[data-inv]");
    await expect(inv.first()).toBeFocused();
    await page.keyboard.press("j");
    await expect(inv.nth(1)).toBeFocused();
    for (let i = 0; i < INITIATIVES.length; i++) {
      await page.keyboard.press("j");
      await expect(rows(page).nth(i)).toBeFocused();
      await expect(rows(page).nth(i)).toBeInViewport();
    }
    await page.keyboard.press("Enter");
    const name = await rows(page).last().locator(".ini-name").innerText();
    const project = page.getByRole("region", { name: name + " details" });
    const inspect = project.getByRole("button", { name: "Open full inspector" });
    await expect(inspect).toBeInViewport();
    await expect(rows(page).last()).toBeInViewport();
    await inspect.press("Enter");
    await expect(drawer(page).getByRole("heading", { level: 2 })).toContainText(name);
    await page.keyboard.press("Escape");
    await expect(inspect).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(rows(page).last().locator(".ini-summary")).toBeFocused();

    await tab(page, "Initiatives").focus();
    await page.keyboard.press("ArrowRight");
    await page.keyboard.press("ArrowRight");
    await expect(tab(page, "PRs in progress")).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(pane(page, "prs")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(tab(page, "Initiatives")).toHaveAttribute("aria-selected", "true");
    await expect(tab(page, "PRs in progress")).toBeFocused();
  });

  for (const zoom of [125, 150, 200]) {
    test.describe(`at ${zoom}% browser zoom`, () => {
    test.use({ deviceScaleFactor: zoom / 100 });
    test(`at ${zoom}% zoom of 1280 by 800 the top ask, the stall and full details stay in reach with no sideways scroll`, async ({ page }) => {
      await open(page, { zoom, due: 1 });
      expect(await page.evaluate(() => [window.innerWidth, window.devicePixelRatio])).toEqual([Math.round(128000 / zoom), zoom / 100]);
      const phone = zoom === 200;
      await whole(tiles(page).first().locator(".nc-target"), "the top ask's target");
      await whole(tiles(page).first().getByRole("button", { name: /^merge, reply to/ }), "the top ask's first answer");
      if (phone) {
        await expect(line(page)).toHaveCount(0);
        await whole(tiles(page).first().getByRole("button", { name: /^hold, reply to/ }), "the top ask's second answer");
        await phoneSection(page, /^Initiatives/);
      } else {
        await glanceReads(page, 1);
        await shoot(page, `after-glance-1280x800-zoom-${zoom}`);
      }
      const inv = ini(page).locator(".ini-inv-row[data-inv]");
      const stall = inv.filter({ hasText: phone ? "Stalled 6h" : "Silent 6h" });
      if (phone) {
        await stall.scrollIntoViewIfNeeded();
        await expect.poll(() => shownIn(stall), "the stall row shows whole on the Initiatives tab").toBe(true);
        await stall.getByRole("button", { name: /^Inspect/ }).click();
      } else {
        await page.getByRole("link", { name: "Skip to Initiatives" }).focus();
        await page.keyboard.press("Enter");
        await expect(inv.first()).toBeFocused();
        await page.keyboard.press("j");
        await expect(stall).toBeFocused();
        if (zoom <= 125) await expect.poll(() => shownIn(stall), "the stall row shows whole in Initiatives once the keyboard reaches it").toBe(true);
        await expect.poll(() => unobscured(stall), "the focused stall row is not hidden under the heading").toBe(true);
        await page.keyboard.press("Enter");
      }
      await noSideways(page);
      await expect(drawer(page).getByRole("heading", { level: 2 })).toContainText(/Docs refresh|jobs#50/);
      await noSideways(page);
      await page.keyboard.press("Escape");
    });
    });
  }

  test("Stacked Dispatch is one pick away under Edit layout, stays picked through a reload, and Glance comes back the same way", async ({ page }) => {
    const { layouts } = await open(page, { due: 1 });
    await fromMenu(page, "Edit layout");
    const presets = page.getByLabel("Presets");
    await expect(presets).toHaveValue("glance");
    await presets.selectOption({ label: "Stacked Dispatch" });
    await page.getByRole("button", { name: "Done", exact: true }).click();
    await expect(page.locator(".bench")).toHaveAttribute("data-preset", "stacked-dispatch");
    for (const id of ["needs", "initiatives", "issues", "prs"]) await expect(pane(page, id)).toBeVisible();
    await expect.poll(() => layouts.buckets.get("desktop")?.active).toBe("stacked-dispatch");
    await page.reload();
    await expect(page.locator(".bench")).toHaveAttribute("data-preset", "stacked-dispatch");
    await expect(pane(page, "prs")).toBeVisible();
    await fromMenu(page, "Edit layout");
    await page.getByLabel("Presets").selectOption({ label: "Glance" });
    await page.getByRole("button", { name: "Done", exact: true }).click();
    await expect(page.locator(".bench")).toHaveAttribute("data-preset", "glance");
    await expect.poll(() => layouts.buckets.get("desktop")?.active).toBe("glance");
  });

  test("captures Stacked Dispatch, where a width class with nothing saved opened before Glance became the default", async ({ page }) => {
    test.skip(!SHOTS, "captures need EVIDENCE_SHOTS");
    for (const [size, due] of [...DUES.map((d) => [LAPTOP, d] as const), [TALL, 6] as const]) {
      await open(page, { size, due, saved: "stacked-dispatch" });
      await expect(page.locator(".bench")).toHaveAttribute("data-preset", "stacked-dispatch");
      await shoot(page, `before-stacked-${size[0]}x${size[1]}-${due}-due-dark`);
    }
  });

  test("a running build for the timed human check", async ({ page }) => {
    test.skip(!DEMO, "set GLANCE_DEMO to 0, 1 or 6 and run headed");
    test.setTimeout(0);
    const due = Number(DEMO) as DueCount;
    await open(page, { due: DUES.includes(due) ? due : 1 });
    violations = null;
    await page.waitForEvent("close", { timeout: 0 }).catch(() => undefined);
  });
});

test.describe("the phone keeps Stacked Dispatch under the same load", () => {
  test.skip(({ isMobile }) => !isMobile, "the phone tab bar runs at 390 px");

  for (const theme of THEMES) {
    for (const due of DUES) {
      test(`shows each section's first row, reaches full details and never scrolls sideways with ${due} due in ${theme}`, async ({ page }) => {
        const { layouts } = await open(page, { size: PHONE, due, theme });
        await expect(page.locator("#vtab-dispatch")).toHaveAccessibleName(/^Dispatch, Needs you/);
        await expect(line(page)).toHaveCount(0);
        for (const [name, id] of [["Needs you", "needs"], ["Initiatives", "initiatives"], ["Issues in progress", "issues"], ["PRs in progress", "prs"]] as const) {
          await phoneSection(page, new RegExp(`^${name}`));
          await expect(page.locator("[role=tabpanel][data-pane]")).toHaveAttribute("data-pane", id);
          const first = pane(page, id).locator("[data-fit-row]:not([data-fit-row=head]), .nc-list > .nc-item, .all-clear, .nc-none").first();
          await whole(first, `${name} first row`);
          if (id === "needs" && due) {
            await readable(tiles(page).first().locator(".nc-target"), "the top ask's target", theme);
            const answers = tiles(page).first().getByRole("button", { name: /, reply to c\d+ / });
            await expect(answers).toHaveCount(2);
            for (const answer of await answers.all()) await readable(answer, "each answer of the top ask", theme);
          }
          await noSideways(page);
          if (theme === "dark" && due === 1 && (id === "needs" || id === "initiatives")) await shoot(page, `phone-390x844-1-due-${id}`);
        }
        await phoneSection(page, /^Initiatives/);
        const stalled = ini(page).locator(`[data-init="${STALLED}"]`);
        await expect(stalled).toBeVisible();
        await expect(stalled).toContainText("Stalled 6h");
        await stalled.getByRole("button", { name: /^Inspect .+ in Docs refresh/ }).tap();
        await expect(drawer(page).getByRole("heading", { level: 2 })).toHaveText("Docs refresh");
        await noSideways(page);
        await settled(drawer(page));
        await drawer(page).getByRole("button", { name: "Close details" }).tap();
        await expect(drawer(page)).toHaveCount(0);
        expect(layouts.puts).toEqual([]);
      });
    }
  }

  test("a newly urgent request shows on the Needs you tab while the details of a row are open", async ({ page }) => {
    const { emit } = await open(page, { size: PHONE, due: 1 });
    await phoneSection(page, /^Initiatives/);
    await effort(page, "track:billing").locator(".ini-name").tap();
    await expect(drawer(page).getByRole("heading", { level: 2 })).toHaveText("Billing");
    await emit(loadBoard(asksFor(1, [URGENT])));
    await expect(drawer(page).getByRole("region", { name: /^Needs you/ }).locator('[data-ask-item="c9"]')).toContainText("Retry the run, or revert #991?");
    await settled(drawer(page));
    await drawer(page).getByRole("button", { name: "Close details" }).tap();
    await phoneSection(page, /^Needs you/);
    await expect(tiles(page).first()).toHaveAttribute("data-card", "c9");
    await whole(tiles(page).first().locator(".nc-target"), "the urgent ask's target");
    await noSideways(page);
  });
});

test("the fixture keeps the load the issue names", () => {
  const board = loadBoard(asksFor(0));
  expect(INITIATIVES).toHaveLength(8);
  expect(board.tree).toHaveLength(23);
  expect(new Set(OPEN_PRS).size).toBe(17);
  const snoozed = asksFor(0) as { snoozedUntil?: string; ticket: string }[];
  const on = INITIATIVES.find((i) => i.id === SNOOZED_ON)!;
  expect(snoozed.filter((c) => c.snoozedUntil && on.threads.includes(c.ticket))).toHaveLength(2);
  expect(new Set(snoozed.map((c) => c.snoozedUntil)).size).toBe(2);
  const stalled = INITIATIVES.find((i) => i.id === STALLED)!;
  for (const due of DUES) expect((asksFor(due) as { ticket: string }[]).some((c) => stalled.threads.includes(c.ticket))).toBe(false);
  const history = loadHistory();
  expect(history.merges.total).toBe(MOVEMENT.merges);
  expect(history.starts.total).toBe(MOVEMENT.starts);
  const flow = loadFlow();
  expect(flow.running).toHaveLength(flow.maxTickets);
  const covered = new Set(flow.queue.map((q) => q.repo));
  expect(flow.running.map((r) => r.label).sort()).toEqual((board.tree as { repo: string; label: string }[]).filter((t) => covered.has(t.repo)).map((t) => t.label).sort());
  expect(flow.capacity.room).toBe(Math.min(flow.capacity.tickets.free, flow.capacity.execution.free));
  expect(flow.queue.every((q) => q.wait.kind === "flowFull")).toBe(true);
  const tree = board.tree as { inferredWait?: unknown; latest?: { activity?: unknown } }[];
  expect(tree.some((t) => t.inferredWait || t.latest?.activity)).toBe(false);
});
