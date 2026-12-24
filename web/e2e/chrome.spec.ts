import { expect, test, type Locator, type Page } from "@playwright/test";
import { boardState, contrast, fromMenu, gateCards, holdStream, menuItem, pickLayout, serveBoard, watchCsp } from "./board";
import { loadTree } from "./load";

const SERVICE = {
  version: "0.35.0",
  t3: { connected: true, lastError: null },
  tokenExpiresAt: null,
  tokenExpiresIso: null,
  watcher: { alive: true, lastPass: "10:00", lastPassAt: null },
  openLinks: "tab",
  undoSecs: 5,
  update: { current: "0.35.0", latest: "0.36.0", available: true, notes: "https://example.test/releases/tag/v0.36.0", command: "inspan update" },
  skills: { present: true, release: "0.35.0", installed: "0.34.0", fix: "inspan skills update", fixes: ["inspan skills update"], missingSteps: [] },
  modelsRev: 0,
  modelsSession: "s",
};

const ROUTING = {
  mode: "pool",
  pool: "claude",
  strategy: "weighted",
  shareBasis: "picks",
  picks: 12,
  window: "24h",
  error: null,
  runningError: null,
  members: [
    { instanceId: "claude-b", status: "ready", share: 0.5, reason: "", running: 2 },
    { instanceId: "claude-a", status: "limited", share: 0.25, reason: "limited until 21:00", running: 0, limitedUntilLocal: "21:00 UTC", limitReason: "5h window" },
    { instanceId: "claude-c", status: "reserve", share: 0.15, reason: "held at its reserve", running: 1 },
    { instanceId: "claude-d", status: "disabled", share: 0.1, reason: "disabled in the pool", running: 0 },
  ],
};

function state(routing: object = ROUTING) {
  return {
    ...boardState(gateCards(6, 1)),
    service: SERVICE,
    routing,
    capacity: {
      slotsUsed: 2,
      slotsCap: 2,
      slotsFree: 0,
      activeWorkUsed: 3,
      activeWorkCap: 4,
      activeWorkFree: 1,
      activeRunningWorkers: 3,
      waitingPersonOpenTickets: 2,
      waitingPersonLaunchOffers: 0,
    },
  };
}

let violations: (() => Promise<string[]>) | null = null;

async function open(page: Page, prefs: { theme?: string; layout?: string } = {}, board: object = state()) {
  violations = await watchCsp(page);
  await page.addInitScript((p: { theme?: string; layout?: string }) => {
    if (p.theme) localStorage.setItem("t3board.theme", p.theme);
    if (p.layout) localStorage.setItem("t3board.layout", p.layout);
  }, prefs);
  await serveBoard(page, board);
  await page.goto("./");
  await expect(page.getByRole("button", { name: /^Launch routing/ })).toBeVisible();
}

test.afterEach(async () => {
  if (!violations) return;
  const seen = await violations();
  violations = null;
  expect(seen).toEqual([]);
});

async function box(l: Locator) {
  const b = await l.boundingBox();
  if (!b) throw new Error("not laid out");
  return b;
}

const onPhone = (page: Page) => (page.viewportSize()?.width ?? 0) <= 720;

async function fitsTopBar(page: Page) {
  const top = page.locator(onPhone(page) ? "nav.phone-bar" : "header.top");
  const bar = await box(top);
  const width = page.viewportSize()?.width ?? 0;
  expect(await top.evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  const controls = top.locator("button:visible, a:visible");
  const n = await controls.count();
  expect(n).toBeGreaterThan(3);
  for (let i = 0; i < n; i++) {
    const c = controls.nth(i);
    const b = await box(c);
    expect(b.x).toBeGreaterThanOrEqual(0);
    expect(b.x + b.width).toBeLessThanOrEqual(width + 0.5);
    expect(b.y).toBeGreaterThanOrEqual(bar.y - 0.5);
    expect(b.y + b.height).toBeLessThanOrEqual(bar.y + bar.height + 0.5);
    expect(await c.evaluate((el) => (el.getAttribute("aria-label") ?? el.textContent ?? "").trim().length > 0)).toBe(true);
  }
}

async function onTop(page: Page, pop: Locator) {
  await pop.evaluate((el) => Promise.all(el.getAnimations().map((a) => a.finished)));
  const b = await box(pop);
  const width = page.viewportSize()?.width ?? 0;
  const height = page.viewportSize()?.height ?? 0;
  expect(b.x).toBeGreaterThanOrEqual(0);
  expect(b.x + b.width).toBeLessThanOrEqual(width + 0.5);
  expect(b.y + b.height).toBeLessThanOrEqual(height + 0.5);
  const points = [
    [b.x + 6, b.y + 6],
    [b.x + b.width - 6, b.y + 6],
    [b.x + b.width / 2, b.y + b.height / 2],
    [b.x + 6, b.y + b.height - 6],
    [b.x + b.width - 6, b.y + b.height - 6],
  ];
  for (const [x, y] of points) {
    expect(await pop.evaluate((el, [px, py]) => el.contains(document.elementFromPoint(px!, py!)), [x, y])).toBe(true);
  }
}

test("the top bar keeps every control on screen with a name", async ({ page }) => {
  await open(page);
  await expect(page.getByRole("button", { name: "Update to 0.36.0" })).toBeVisible();
  await expect(page.getByRole("button", { name: /^Skills out of date/ })).toBeVisible();
  await fitsTopBar(page);
  await expect(page.getByRole("button", { name: "Compact rows" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: /^Layout:/ })).toHaveCount(0);
  await pickLayout(page, "workspace");
  await expect(page.locator("html")).toHaveAttribute("data-layout", "workspace");
  await fitsTopBar(page);
});

test("the top bar fits at 1024 and 700 px wide", async ({ page, isMobile }) => {
  test.skip(isMobile, "desktop widths");
  await open(page);
  for (const width of [1024, 700]) {
    await page.setViewportSize({ width, height: 800 });
    await fitsTopBar(page);
  }
});

test("the top bar fits Reload, skill drift and the menu from 360 to 1920 px", async ({ page }) => {
  await page.route(/:\d+\/$/, async (route) => {
    const res = await route.fetch();
    await route.fulfill({ response: res, body: (await res.text()).replace("{{VERSION}}", "0.34.0") });
  });
  await page.addInitScript(() => sessionStorage.setItem("t3board.update.reloaded", "0.35.0"));
  await open(page);
  await expect(page.getByRole("button", { name: /Reload/ })).toBeVisible();
  await expect(page.getByRole("button", { name: /^Skills out of date/ })).toBeVisible();
  for (const width of [360, 390, 640, 700, 1024, 1150, 1440, 1920]) {
    await page.setViewportSize({ width, height: 800 });
    await expect(page.getByRole("button", { name: "Menu", exact: true })).toBeVisible();
    await fitsTopBar(page);
  }
});

test("the routing popover lists every member over the panes", async ({ page, isMobile }) => {
  await holdStream(page, state());
  await open(page);
  const btn = page.getByRole("button", { name: /^Launch routing/ });
  await expect(btn).toContainText("claude-b 50%");
  if (isMobile) await btn.tap();
  else await btn.hover();
  const pop = page.getByRole("group", { name: "Launch routing" });
  await expect(pop).toBeVisible();
  for (const id of ["claude-a", "claude-b", "claude-c", "claude-d"]) await expect(pop).toContainText(id);
  await expect(pop).toContainText("Limit resets 21:00 (5h window)");
  await onTop(page, pop);
  if (isMobile) {
    await page.locator('[data-pane]:visible').first().tap({ position: { x: 20, y: 300 } });
  } else {
    await page.mouse.move(5, 700);
    await expect(pop).toBeHidden();
    await btn.focus();
    await expect(pop).toBeVisible();
    await page.keyboard.press("Escape");
  }
  await expect(pop).toBeHidden();
});

test("a reserve warning keeps its figures in view on a narrow strip", async ({ page }) => {
  const member = { instanceId: "claude-agent-on-the-shared-build-host", status: "reserve", share: 1, reason: "inside its 10% reserve with 6% left", running: 0, reserve: 10, usageLeft: 6 };
  await open(page, {}, state({ ...ROUTING, mode: "single", pool: null, members: [member] }));
  const btn = page.getByRole("button", { name: /^Launch routing/ });
  const note = btn.locator(".route-note");
  await expect(note).toHaveText("· 6% left, 10% reserve");
  const fits = (el: Element) => el.scrollWidth <= el.clientWidth && el.getBoundingClientRect().right <= document.documentElement.clientWidth;
  expect(await note.evaluate(fits)).toBe(true);
  expect(await btn.evaluate(fits)).toBe(true);
});

test("the routing popover stays on screen at 860 px", async ({ page, isMobile }) => {
  test.skip(isMobile, "desktop width");
  await page.setViewportSize({ width: 860, height: 800 });
  await open(page);
  await page.getByRole("button", { name: /^Launch routing/ }).click();
  await onTop(page, page.getByRole("group", { name: "Launch routing" }));
});

test("a large pool's routing popover fits the screen and scrolls", async ({ page, isMobile }) => {
  const members = Array.from({ length: 30 }, (_, i) => ({ instanceId: `claude-${i}`, status: "ready", share: 1 / 30, reason: "", running: 0 }));
  await open(page, {}, state({ ...ROUTING, members }));
  const btn = page.getByRole("button", { name: /^Launch routing/ });
  if (isMobile) await btn.tap();
  else await btn.click();
  const pop = page.getByRole("group", { name: "Launch routing" });
  await expect(pop).toContainText("claude-29");
  const box = await pop.boundingBox();
  const height = page.viewportSize()?.height ?? 0;
  expect((box?.y ?? 0) + (box?.height ?? 0)).toBeLessThanOrEqual(height);
  expect(await pop.evaluate((el) => el.scrollHeight > el.clientHeight)).toBe(true);
});

test("the update and skills popovers sit over the strip and panes", async ({ page }) => {
  await open(page);
  await page.getByRole("button", { name: "Update to 0.36.0" }).click();
  const upd = page.getByRole("group", { name: "inspan update" });
  await expect(upd).toBeVisible();
  await onTop(page, upd);
  await page.keyboard.press("Escape");
  await expect(upd).toBeHidden();
  await page.getByRole("button", { name: /^Skills out of date/ }).click();
  const drift = page.getByRole("group", { name: "Inspan workflow skills" });
  await onTop(page, drift);
});

test("the capacity line counts workers and open issues and opens its details from the keyboard", async ({ page, isMobile }) => {
  const pool = "organizationManagedCodingAssistantFallbackPoolWithAVeryLongName";
  await open(page, {}, { ...state({ ...ROUTING, pool }), tree: loadTree().slice(0, 2) });
  const cap = page.getByRole("button", { name: /^Capacity:/ });
  await expect(cap).toHaveAccessibleName("Capacity: 3 workers running · 2 issues in progress · cap full");
  await expect(cap).toHaveAccessibleDescription("Capacity: 3 of 4 execution slots used, 3 workers running, ticket cap full at 2 of 2 open tickets");
  await expect(cap.locator(".dot")).toHaveAttribute("data-tone", "warn");
  expect(await cap.locator(".dot").evaluate((el) => getComputedStyle(el).borderTopWidth)).toBe("2px");
  await expect(cap.locator(".t-full")).toBeVisible();
  await expect(page.getByRole("group", { name: "Waiting: 2 on a person" })).toBeVisible({ visible: !isMobile });
  await expect(page.locator(".tele")).not.toContainText("merged");
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);

  await cap.focus();
  await page.keyboard.press("Enter");
  const details = page.getByRole("group", { name: "Capacity details" });
  await expect(details).toBeVisible();
  await expect(cap).toHaveAttribute("aria-expanded", "true");
  await expect(details.locator(".cap-row", { hasText: "Ticket cap" })).toHaveText(/2 of 2 open tickets, 0 free/);
  await expect(details.locator(".cap-row", { hasText: "Waiting" })).toHaveText(/2 on a person/);
  await expect(details.locator(".cap-row", { hasText: "Launch pool" })).toHaveText(/1 ready, 1 limited, 1 at reserve, 1 disabled/);
  const b = await box(details);
  const vw = page.viewportSize()!.width;
  expect(b.x).toBeGreaterThanOrEqual(0);
  expect(b.x + b.width).toBeLessThanOrEqual(vw);
  expect(await details.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  for (const t of [details.locator("dt").first(), details.locator("dd").first(), details.locator(".cap-row[data-full] dd"), details.locator(".why"), details.locator(".pop-link")]) {
    expect(await contrast(t)).toBeGreaterThanOrEqual(4.5);
  }
  await page.keyboard.press("Escape");
  await expect(details).toBeHidden();
  await expect(cap).toBeFocused();

  await page.setViewportSize({ width: vw, height: 320 });
  await cap.click();
  await expect(details).toBeVisible();
  const short = await box(details);
  expect(short.y).toBeGreaterThanOrEqual(0);
  expect(short.y + short.height).toBeLessThanOrEqual(320);
  expect(short.height).toBeGreaterThanOrEqual(80);
  expect(short.y).toBeGreaterThanOrEqual((await box(cap)).y + (await box(cap)).height);
  await cap.click();
  await expect(details).toBeHidden();
});

test("the running count says workers in view at every width", async ({ page, isMobile }) => {
  await open(page);
  const wordWidth = (l: Locator) =>
    l.evaluate((el) => {
      const texts = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
      while (texts.nextNode()) {
        const at = texts.currentNode.textContent!.indexOf("workers");
        if (at < 0) continue;
        const word = document.createRange();
        word.setStart(texts.currentNode, at);
        word.setEnd(texts.currentNode, at + "workers".length);
        const hidden = getComputedStyle(texts.currentNode.parentElement!).clipPath !== "none";
        return hidden ? 0 : word.getBoundingClientRect().width;
      }
      return 0;
    });
  if (isMobile) {
    const readings = page.getByRole("group", { name: "Whole board" });
    for (const width of [320, 390, 430]) {
      await page.setViewportSize({ width, height: 844 });
      await expect(readings).toContainText(/3 workers running$/);
      expect(await wordWidth(readings), `${width}`).toBeGreaterThan(30);
      expect(await readings.evaluate((el) => new Set([...el.children].map((c) => c.getBoundingClientRect().top)).size), `${width}`).toBe(1);
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
    }
    return;
  }
  const running = page.locator(".tele .t-running");
  for (const width of [1440, 1181, 1024, 760]) {
    await page.setViewportSize({ width, height: 800 });
    await expect(running).toHaveText("3 workers running ·");
    expect(await wordWidth(running), `${width}`).toBeGreaterThan(30);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  }
});

test("Open Queue moves focus into the Queue view", async ({ page }) => {
  await open(page);
  await page.getByRole("button", { name: /^Capacity:/ }).click();
  await page.getByRole("group", { name: "Capacity details" }).getByRole("link", { name: "Open Queue" }).press("Enter");
  await expect(page.getByRole("tab", { name: /^Queue/ })).toHaveAttribute("aria-selected", "true");
  expect(await page.evaluate(() => document.activeElement !== document.body && !!document.activeElement?.closest("main"))).toBe(true);
});

const THEMES = ["dark", "light"] as const;

for (const theme of THEMES) {
  test(`chrome text meets AA in ${theme}`, async ({ page, isMobile }) => {
    await holdStream(page, state());
    await open(page, { theme });
    await expect(page.locator(".tele .conn-short")).toHaveText("Live");
    const texts = [
      page.locator(".conn-short"),
      page.locator(".t-slots .num"),
      page.locator(".t-full"),
      page.locator(".route-label"),
      page.locator(".t-wait b").first(),
    ];
    if (!isMobile) texts.push(page.locator(".top h1"), page.locator(".top .hl").first(), page.locator(".drift-btn .hl"));
    for (const t of texts) if (await t.isVisible()) expect(await contrast(t), await t.evaluate((el) => el.className)).toBeGreaterThanOrEqual(4.5);
    const btn = page.getByRole("button", { name: /^Launch routing/ });
    if (isMobile) await btn.tap();
    else await btn.click();
    const pop = page.getByRole("group", { name: "Launch routing" });
    for (const t of [pop.locator("p").first(), pop.locator(".rrow > span:not(.rdot)").first(), pop.locator(".why").first(), pop.locator(".pop-link")]) {
      expect(await contrast(t)).toBeGreaterThanOrEqual(4.5);
    }
    await page.getByRole("button", { name: "Update to 0.36.0" }).click();
    const upd = page.getByRole("group", { name: "inspan update" });
    for (const t of [upd.locator("p").first(), upd.locator("code"), upd.getByRole("link", { name: "Release notes" }), upd.getByRole("button", { name: "Hide until the next release" }), upd.getByRole("button", { name: "Update now" })]) {
      expect(await contrast(t)).toBeGreaterThanOrEqual(4.5);
    }
  });

  test(`the shortcuts dialog meets AA in ${theme}`, async ({ page, isMobile }) => {
    await open(page, { theme });
    await fromMenu(page, "Keyboard shortcuts");
    const dialog = page.getByRole("dialog", { name: "Keyboard shortcuts" });
    await expect(dialog).toBeVisible();
    const switches = dialog.locator(".keys-switch");
    const haptics = isMobile && await page.evaluate(() => typeof navigator.vibrate === "function");
    await expect(switches).toHaveText(haptics ? ["Single-key shortcuts", "Haptic feedback"] : ["Single-key shortcuts"]);
    for (const t of [dialog.locator("h2"), dialog.locator("dt").first(), dialog.locator("dd").first(), ...await switches.all()]) {
      expect(await contrast(t)).toBeGreaterThanOrEqual(4.5);
    }
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden();
  });

  test(`the Workspace sidebar and chrome meet AA in ${theme}`, async ({ page, isMobile }) => {
    test.skip(isMobile, "the sidebar shows above 720 px");
    await open(page, { theme, layout: "workspace" });
    const nav = page.getByRole("navigation", { name: "Workspace" });
    await expect(nav.getByRole("button", { name: "Overview" })).toHaveAttribute("aria-current", "page");
    expect((await box(page.locator(".top .brand"))).width).toBeLessThanOrEqual(1);
    for (const t of [nav.locator(".side-brand .side-label"), nav.locator(".side-label").nth(1), nav.locator(".side-label").nth(2), nav.locator(".side-count").first()]) {
      expect(await contrast(t)).toBeGreaterThanOrEqual(4.5);
    }
    for (const t of [page.locator(".conn-short"), page.locator(".conn-facts"), page.locator(".t-slots .num"), page.locator(".route-label"), page.locator(".top .hl").first(), page.locator(".drift-btn .hl")]) {
      expect(await contrast(t)).toBeGreaterThanOrEqual(4.5);
    }
    await nav.getByRole("button", { name: /^Needs you, 6 waiting/ }).click();
    await expect(nav.getByRole("button", { name: /^Needs you/ })).toHaveAttribute("aria-current", "page");
    expect(await contrast(nav.locator('[aria-current="page"] .side-label'))).toBeGreaterThanOrEqual(4.5);
  });
}

test.describe("icon toolbar", () => {
  const tools = ["Ask", "Launch", "Menu"] as const;

  test("draws Ask, Launch and the menu as icons with a tooltip that names the shortcut", async ({ page, isMobile }) => {
    test.skip(isMobile, "hovers with a mouse");
    await open(page);
    for (const name of tools) {
      const b = page.locator(".top").getByRole("button", { name, exact: true });
      await expect(b.locator(".icon-btn-text")).toBeHidden();
      expect((await b.boundingBox())!.width).toBeLessThanOrEqual(34);
    }
    const ask = page.locator(".top").getByRole("button", { name: "Ask", exact: true });
    await ask.hover();
    const tip = ask.locator("xpath=..").locator(".icon-btn-tip");
    await expect(tip).toBeVisible();
    await expect(tip).toHaveText("Aska");
    const t = (await tip.boundingBox())!;
    expect(t.y).toBeGreaterThanOrEqual((await ask.boundingBox())!.y);
    expect(t.x + t.width).toBeLessThanOrEqual(page.viewportSize()!.width);
  });

  test("keeps an open tooltip inside the viewport at the right edge", async ({ page, isMobile }) => {
    test.skip(isMobile, "uses a desktop keyboard");
    await page.setViewportSize({ width: 1280, height: 900 });
    await open(page);
    const menu = page.locator(".top").getByRole("button", { name: "Menu", exact: true });
    await menu.focus();
    await page.keyboard.press("Shift+Tab");
    await page.keyboard.press("Tab");
    await expect(menu).toBeFocused();
    const tip = page.locator(".top .icon-btn-tip", { hasText: "Menu" });
    await expect(tip).toBeVisible();
    const t = (await tip.boundingBox())!;
    expect(t.x + t.width).toBeLessThanOrEqual(1280);
  });

  test("shows the toolbar words with text labels on, at every width and after a reload", async ({ page }) => {
    await open(page);
    await fromMenu(page, "Show text labels");
    for (const width of [1800, 1600, 1150, 1100, 800, 700, 390]) {
      await page.setViewportSize({ width, height: 900 });
      for (const name of tools.filter((tool) => tool !== "Ask" || !onPhone(page))) {
        const text = page.locator(".top").getByRole("button", { name, exact: true }).locator(".icon-btn-text");
        await expect(text, `${name} at ${width}`).toBeVisible();
        expect((await text.boundingBox())!.width, `${name} at ${width}`).toBeGreaterThan(8);
      }
      if (onPhone(page)) {
        await expect(await menuItem(page, "Ask")).toBeVisible();
        await page.keyboard.press("Escape");
        await expect(page.getByRole("menu", { name: "Menu" })).toBeHidden();
      }
      const words = page.locator(".top .hbtn .hl");
      expect(await words.count()).toBeGreaterThan(0);
      for (const w of await words.all()) expect((await w.boundingBox())!.width, `${await w.textContent()} at ${width}`).toBeGreaterThan(8);
      expect(await page.evaluate(() => document.documentElement.scrollWidth), `page width at ${width}`).toBeLessThanOrEqual(width);
      for (const b of await page.locator(".top button:visible").all()) {
        const r = (await b.boundingBox())!;
        expect(r.x, `${await b.getAttribute("aria-label")} left at ${width}`).toBeGreaterThanOrEqual(0);
        expect(r.x + r.width, `${await b.getAttribute("aria-label")} right at ${width}`).toBeLessThanOrEqual(width);
      }
    }
    await page.reload();
    await expect(page.locator(".top").getByRole("button", { name: "Launch", exact: true }).locator(".icon-btn-text")).toBeVisible();
  });
});

test.describe("top bar menu", () => {
  const moved = ["Edit layout", "Show text labels", "Themes", "Settings", "Keyboard shortcuts"];

  for (const width of [1280, 390]) {
    test(`keeps a, l, t and ? on the keyboard and every moved control named in the menu at ${width} px`, async ({ page }) => {
      await page.setViewportSize({ width, height: 844 });
      await open(page);
      const top = page.locator(".top");
      const phone = onPhone(page);
      for (const name of [...(phone ? [] : ["Ask"]), "Launch", "Update to 0.36.0", "Menu"]) await expect(top.getByRole("button", { name, exact: true })).toBeVisible();
      await expect(top.getByRole("button", { name: /^Skills out of date/ })).toBeVisible();
      for (const name of moved) await expect(top.getByRole("button", { name, exact: true })).toHaveCount(0);
      await expect(top.getByRole("button", { name: /^Theme: / })).toHaveCount(0);
      await fitsTopBar(page);

      const drawerGone = () => page.waitForFunction(() => !(history.state as Record<string, unknown> | null)?.inspanDrawer);
      await page.locator("body").press("a");
      await expect(page.locator("#composer")).toBeVisible();
      await expect(page.locator("#composer").getByRole("heading", { level: 2 })).toHaveText(/^Ask/);
      if (!phone) await expect(top.getByRole("button", { name: "Ask", exact: true })).toHaveAttribute("aria-expanded", "true");
      await page.keyboard.press("Escape");
      await expect(page.locator("#composer")).toBeHidden();
      await drawerGone();
      await page.locator("body").press("l");
      await expect(top.getByRole("button", { name: "Launch", exact: true })).toHaveAttribute("aria-expanded", "true");
      await page.keyboard.press("Escape");
      await expect(page.locator("#composer")).toBeHidden();
      await drawerGone();
      await page.locator("body").press("t");
      await expect.poll(() => page.evaluate(() => localStorage.getItem("t3board.theme"))).toBe("system");
      await page.locator("body").press("?");
      const keys = page.getByRole("dialog", { name: "Keyboard shortcuts" });
      await expect(keys).toBeVisible();
      await page.keyboard.press("Escape");
      await expect(keys).toBeHidden();

      const button = top.getByRole("button", { name: "Menu", exact: true });
      await button.focus();
      await page.keyboard.press("Enter");
      const menu = page.getByRole("menu", { name: "Menu" });
      await expect(menu).toBeVisible();
      await expect(button).toHaveAttribute("aria-expanded", "true");
      await onTop(page, menu);
      const names = await menu.locator('[role^="menuitem"]').evaluateAll((els) => els.map((el) => el.getAttribute("aria-label")));
      const wanted = phone ? ["Ask", ...moved.filter((n) => n !== "Edit layout")] : moved;
      for (const name of wanted) expect(names).toContain(name);
      expect(names).toContain("Theme: System. Switch to Light");
      expect(names.some((n) => /^(Notify me|Notifications )/.test(n ?? ""))).toBe(true);
      await expect(menu.locator('[role^="menuitem"]').first()).toBeFocused();
      await page.keyboard.press("t");
      await expect(menu).toBeHidden();
      await expect(button).toBeFocused();
      await expect.poll(() => page.evaluate(() => localStorage.getItem("t3board.theme"))).toBe("light");
      await page.keyboard.press("ArrowUp");
      await expect(menu.getByRole("menuitem", { name: "Keyboard shortcuts" })).toBeFocused();
      await page.keyboard.press("Enter");
      await expect(keys).toBeVisible();
      await page.keyboard.press("Escape");
      await expect(button).toBeFocused();

      await page.keyboard.press("ArrowDown");
      await expect(phone ? menu.getByRole("menuitem", { name: "Ask" }) : menu.getByRole("menuitemcheckbox", { name: "Edit layout" })).toBeFocused();
      await page.keyboard.press("ArrowDown");
      const labels = menu.getByRole("menuitemcheckbox", { name: "Show text labels" });
      await expect(labels).toBeFocused();
      await expect(labels).toHaveAttribute("aria-checked", "false");
      await page.keyboard.press("Enter");
      await expect(page.locator("html")).toHaveAttribute("data-labels", "on");
      await expect(button.locator(".icon-btn-text")).toHaveText("Menu");
      await expect(button.locator(".icon-btn-text")).toBeVisible();
      await fitsTopBar(page);
      await button.click();
      await expect(labels).toHaveAttribute("aria-checked", "true");
      await page.keyboard.press("Escape");
      await expect(menu).toBeHidden();

      await page.keyboard.press("ArrowDown");
      await expect(menu).toBeVisible();
      await page.keyboard.press("Shift+Tab");
      await expect(menu).toBeHidden();
      expect(await button.evaluate((el) => el.compareDocumentPosition(document.activeElement!) & Node.DOCUMENT_POSITION_PRECEDING)).toBeTruthy();
    });
  }
});

test.describe("phone header", () => {
  test.skip(({ isMobile }) => !isMobile, "the phone header runs at phone widths");

  async function headerFits(page: Page) {
    const width = page.viewportSize()!.width;
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
    for (const part of [page.locator("nav.phone-bar"), page.locator(".tele")]) {
      expect(await part.evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
      for (const c of await part.locator("button:visible").all()) {
        const b = await box(c);
        expect(b.x).toBeGreaterThanOrEqual(0);
        expect(b.x + b.width).toBeLessThanOrEqual(width + 0.5);
      }
    }
  }

  for (const width of [320, 390, 430]) {
    test(`keeps a connection problem and the status in a short header at ${width} px`, async ({ page }) => {
      await page.setViewportSize({ width, height: 800 });
      await open(page);
      const problem = page.locator(".tele .conn-short");
      await expect(problem).toHaveText("Offline, reconnecting");
      await expect(problem).toBeVisible();
      await expect(page.locator(".tele .stale")).toBeVisible();
      await expect(page.getByRole("button", { name: /^Capacity:/ })).toBeVisible();
      await expect(page.getByRole("searchbox", { name: "Search the board" })).toBeHidden();
      await headerFits(page);
      const content = await box(page.locator("[role=tabpanel][data-pane]:visible"));
      expect(content.y).toBeLessThan(width === 320 ? 260 : 220);
    });
  }

  test("keeps the search handle and Done under the finger as the query takes effect", async ({ page }) => {
    await open(page);
    await page.getByRole("button", { name: "Search and filters", exact: true }).tap();
    const sheet = page.getByRole("dialog", { name: "Search and filters" });
    await sheet.evaluate(el => Promise.allSettled(el.getAnimations().map(a => a.finished)));
    const done = sheet.getByRole("button", { name: "Done" });
    const before = await box(done);
    await sheet.getByRole("searchbox").fill("widgets#10");
    await expect(sheet.getByRole("button", { name: /^Clear filters/ })).toBeVisible();
    expect(await box(done)).toEqual(before);
    await page.touchscreen.tap(before.x + before.width / 2, before.y + before.height / 2);
    await expect(sheet).toBeHidden();
  });

  test("folds search and filters behind one button and keeps an active search or filter in view", async ({ page }) => {
    await open(page);
    const search = page.getByRole("searchbox", { name: "Search the board" });
    const toggle = page.getByRole("button", { name: /^Search and filters/ });
    const sheet = page.getByRole("dialog", { name: "Search and filters" });
    const done = sheet.getByRole("button", { name: "Done", exact: true });
    const kind = page.getByRole("button", { name: /^Card kind filter/ });
    await expect(search).toBeHidden();
    await expect(kind).toBeHidden();
    await expect(toggle).toHaveAttribute("aria-haspopup", "dialog");
    const t = await box(toggle);
    expect(t.width).toBeGreaterThanOrEqual(44);
    expect(t.height).toBeGreaterThanOrEqual(44);

    await toggle.tap();
    await expect(sheet).toBeVisible();
    await expect(search).toBeFocused();
    await expect(kind).toBeVisible();
    await headerFits(page);
    await search.fill("widgets#10");
    await done.tap();
    await expect(sheet).toBeHidden();
    await expect(toggle).toHaveAccessibleName("Search and filters, 1 on");
    await expect(toggle).toHaveText("Filter · 1");
    await expect(toggle).toBeInViewport({ ratio: 1 });
    await toggle.tap();
    await expect(search).toHaveValue("widgets#10");
    await expect(search).toBeFocused();
    await search.press("Escape");
    await expect(search).toHaveValue("");
    await expect(search).toBeFocused();
    await expect(sheet).toBeVisible();
    await search.press("Escape");
    await expect(sheet).toBeHidden();
    await expect(toggle).toHaveAccessibleName("Search and filters");

    await toggle.tap();
    await kind.tap();
    await page.getByRole("group", { name: "Card kind filter" }).getByRole("checkbox").first().check();
    await done.tap();
    await expect(sheet).toBeHidden();
    await expect(page.getByRole("group", { name: "Card kind filter" })).toBeHidden();
    await expect(toggle).toHaveAccessibleName("Search and filters, 1 on");
    await expect(toggle).toHaveText("Filter · 1");
    await headerFits(page);
    await page.setViewportSize({ width: 320, height: 640 });
    await headerFits(page);
    await page.locator("#vtab-dispatch").tap();
    const sections = page.getByRole("tablist", { name: "Board sections" });
    await expect(sections.getByRole("tab", { name: /^Needs you, \d+ of \d+/ })).toBeVisible();
    expect(await sections.evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
    await page.getByRole("dialog", { name: "Dispatch", exact: true }).getByRole("button", { name: "Done", exact: true }).tap();
    await toggle.tap();
    await expect(page.getByRole("button", { name: /^Card kind filter, 1 selected/ })).toBeVisible();
    await page.getByRole("button", { name: /^Clear filters/ }).tap();
    await expect(page.getByRole("button", { name: "Card kind filter", exact: true })).toBeVisible();
    await expect(search).toBeFocused();
    await done.tap();
    await expect(toggle).toBeFocused();
    await expect(toggle).toHaveAccessibleName("Search and filters");
  });

  test("opens the search from the slash key on a phone", async ({ page }) => {
    await open(page);
    await page.locator("main").click({ position: { x: 5, y: 5 } });
    await page.keyboard.press("/");
    await expect(page.getByRole("searchbox", { name: "Search the board" })).toBeFocused();
  });

  test("names the views in full words with nothing clipped from 320 to 430 px", async ({ page }) => {
    for (const width of [320, 390, 430]) {
      await page.setViewportSize({ width, height: 800 });
      if (width === 320) await open(page);
      const tabs = page.getByRole("tablist", { name: "Board views" }).getByRole("tab");
      await expect(tabs).toHaveCount(4);
      for (const tab of await tabs.all()) {
        await expect(tab.locator(".vtab-t")).toBeVisible();
        expect(await tab.locator(".vtab-t").evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
        const b = await box(tab);
        expect(b.x + b.width).toBeLessThanOrEqual(width + 0.5);
        expect(b.height).toBeGreaterThanOrEqual(40);
      }
      await expect(tabs.first()).toHaveAccessibleName(/^Dispatch, Needs you/);
      await expect(tabs.first()).toContainText("Needs you");
      await expect(tabs.nth(1)).toContainText("Triage");
      await tabs.nth(1).tap();
      await expect(tabs.first()).toContainText("Dispatch");
      await tabs.first().tap();
      await expect(tabs.first()).toContainText("Needs you");
      await headerFits(page);
    }
  });
});
