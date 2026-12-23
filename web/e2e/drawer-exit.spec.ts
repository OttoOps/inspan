import { expect, test, type Locator, type Page } from "@playwright/test";
import { boardState, gateCards, holdStream, phoneSection, serveBoard, serveLayouts, watchCsp } from "./board";

interface Frame {
  left: number;
  top: number;
  dim: number;
  inert: boolean;
  held: boolean;
  back: boolean;
  blocked: boolean;
  dialogs: number;
}

interface Step {
  left: number;
  top: number;
  dim: number;
}

interface Return {
  left: number;
  top: number;
  clipped: boolean;
  sliding: boolean;
}

interface Watched {
  frames: Frame[];
  path: Step[];
  returns: Return[];
  cover: number[];
  leaving: number;
}

type Hooks = { __watched: Watched; __opener: Element | null; __hold: boolean };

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

const card = (page: Page, id: string) => page.locator(`article.nc[data-card="${id}"]`);
const panel = (page: Page) => page.locator(".insp, .cmp:not([hidden])");
const scrim = (page: Page) => page.locator(".insp-scrim, .cmp-scrim");
const composerButton = (page: Page, mode: "launch" | "ask") => page.locator(`.top [data-composer="${mode}"]`);

async function open(page: Page) {
  const state = boardState(gateCards(4));
  await serveBoard(page, state);
  await serveLayouts(page);
  await holdStream(page, state);
  await page.goto("./");
  await expect(card(page, "c0")).toBeVisible();
}

async function watch(opener: Locator) {
  await opener.evaluate((el) => {
    const w = window as unknown as Hooks;
    const watched: Watched = { frames: [], path: [], returns: [], cover: [], leaving: 0 };
    w.__watched = watched;
    w.__opener = el;
    w.__hold = false;
    const going = () => document.querySelector<HTMLElement>(":is(.insp, .cmp)[data-leaving]");
    const clearing = () => document.querySelector<HTMLElement>(":is(.insp-scrim, .cmp-scrim)[data-leaving]");
    const look = () => {
      const [layer, dimmer] = [going(), clearing()];
      if (!layer || !dimmer) return;
      const r = layer.getBoundingClientRect();
      const hits = [document.elementFromPoint(20, innerHeight / 2), document.elementFromPoint(innerWidth - 20, innerHeight / 2)];
      watched.frames.push({
        left: r.left,
        top: r.top,
        dim: Number(getComputedStyle(dimmer).opacity),
        inert: layer.inert && dimmer.inert,
        held: layer.contains(document.activeElement),
        back: document.activeElement === w.__opener,
        blocked: hits.some((el) => !!el?.closest(".insp, .cmp, .insp-scrim, .cmp-scrim")),
        dialogs: document.querySelectorAll('[aria-modal="true"]:not([hidden]), [role="dialog"]:not([hidden]), dialog[open]').length,
      });
    };
    const lookBack = () => {
      const shown = document.querySelector<HTMLElement>(":is(.insp, .cmp):not([data-leaving], [hidden])");
      if (!shown || !watched.leaving) return;
      const r = shown.getBoundingClientRect();
      watched.returns.push({ left: r.left, top: r.top, clipped: getComputedStyle(shown).clipPath !== "none", sliding: shown.getAnimations().some((a) => a instanceof CSSTransition && a.transitionProperty === "translate") });
    };
    const trace = () => {
      const [layer, dimmer] = [going(), clearing()];
      if (!layer || !dimmer) return;
      const moving = [...layer.getAnimations(), ...dimmer.getAnimations()].filter((a) => a instanceof CSSTransition);
      for (const a of moving) a.pause();
      for (let i = 0; i < 10; i++) {
        for (const a of moving) a.currentTime = (Number(a.effect!.getComputedTiming().endTime) * i) / 9.01;
        const r = layer.getBoundingClientRect();
        watched.path.push({ left: r.left, top: r.top, dim: Number(getComputedStyle(dimmer).opacity) });
      }
      for (const a of moving) {
        a.currentTime = w.__hold ? 60 : 0;
        if (!w.__hold) a.play();
      }
    };
    new MutationObserver((changes) => {
      const started = changes.filter(({ target }) => target instanceof HTMLElement && target.matches("[data-leaving]")).length;
      watched.leaving += started;
      if (!started) return lookBack();
      look();
      trace();
    }).observe(document.body, { subtree: true, attributeFilter: ["data-leaving"] });
    const tick = () => {
      look();
      lookBack();
      const clear = [...document.querySelectorAll(".insp-scrim, .cmp-scrim")].reduce((left, el) => left * (1 - Number(getComputedStyle(el).opacity)), 1);
      watched.cover.push(1 - clear);
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  });
}

const watched = (page: Page) => page.evaluate(() => (window as unknown as Hooks).__watched);
const hold = (page: Page) => page.evaluate(() => void ((window as unknown as Hooks).__hold = true));
const letGo = (page: Page) =>
  page.evaluate(() => {
    (window as unknown as Hooks).__hold = false;
    for (const el of document.querySelectorAll("[data-leaving]")) for (const a of el.getAnimations()) a.play();
  });

async function settled(page: Page) {
  await expect(scrim(page)).toHaveCSS("opacity", "1");
  await panel(page).evaluate((el) => Promise.allSettled(el.getAnimations().map((a) => a.finished)));
}

async function gone(page: Page) {
  await expect(panel(page)).toHaveCount(0);
  await expect(scrim(page)).toHaveCount(0);
}

function falls(values: number[]) {
  return values.every((v, i) => i === 0 || v <= values[i - 1]! + 0.01);
}

function quiet({ frames, path }: Watched) {
  expect(frames.length).toBeGreaterThan(0);
  expect(frames.filter((f) => !f.inert || f.held || !f.back || f.blocked || f.dialogs > 0)).toEqual([]);
  expect(falls(path.map((p) => p.dim))).toBe(true);
  expect(path[0]!.dim).toBe(1);
  expect(path.some((p) => p.dim > 0.1 && p.dim < 0.9)).toBe(true);
  expect(path.at(-1)!.dim).toBeLessThan(0.1);
}

function slides(path: Step[], side: "left" | "top", from: number, edge: number) {
  const at = path.map((p) => Math.min(p[side], edge));
  expect(at[0]!).toBeCloseTo(from, 0);
  expect(falls(at.map((x) => -x))).toBe(true);
  expect(at.some((x) => x > from + 20 && x < edge - 20)).toBe(true);
  expect(at.at(-1)!).toBeGreaterThan(edge - 20);
  const still = side === "left" ? "top" : "left";
  expect(path.filter((p) => p[still] !== path[0]![still])).toEqual([]);
}

const WAYS = {
  Close: (page: Page) => page.getByRole("dialog").getByRole("button", { name: /^Close (details|Launch and Ask)$/ }).click(),
  Escape: (page: Page) => page.keyboard.press("Escape"),
  "a click outside": (page: Page) => page.mouse.click(60, 600),
};

const DRAWERS = {
  "the inspector": {
    opener: (page: Page) => card(page, "c0"),
    async show(page: Page) {
      await card(page, "c0").focus();
      await page.keyboard.press("Enter");
    },
  },
  "Launch and Ask": {
    opener: (page: Page) => composerButton(page, "launch"),
    show: (page: Page) => composerButton(page, "launch").click(),
  },
};

test.describe("desktop", () => {
  test.skip(({ isMobile }) => isMobile, "the drawers sit on the right edge above phone width");

  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
  });

  for (const [name, d] of Object.entries(DRAWERS)) {
    for (const [way, close] of Object.entries(WAYS)) {
      test(`${name} leaves by the right edge with its backdrop on ${way}`, async ({ page }) => {
        await open(page);
        await d.show(page);
        await expect(page.getByRole("dialog")).toBeVisible();
        await settled(page);
        const from = (await panel(page).boundingBox())!;
        expect(from.x + from.width).toBe(1400);
        await watch(d.opener(page));
        await close(page);
        await gone(page);
        await expect(d.opener(page)).toBeFocused();
        const seen = await watched(page);
        quiet(seen);
        slides(seen.path, "left", from.x, 1400);
      });
    }

    test(`${name} opens and closes with no animation under reduced motion`, async ({ page }) => {
      await page.emulateMedia({ reducedMotion: "reduce" });
      await open(page);
      await watch(d.opener(page));
      for (const close of Object.values(WAYS)) {
        await d.show(page);
        await expect(page.getByRole("dialog")).toBeVisible();
        const still = await page.evaluate(() => {
          const [layer, dimmer] = [document.querySelector(".insp, .cmp:not([hidden])")!, document.querySelector(".insp-scrim, .cmp-scrim")!];
          return { running: [...layer.getAnimations(), ...dimmer.getAnimations()].length, right: layer.getBoundingClientRect().right, dim: getComputedStyle(dimmer).opacity };
        });
        expect(still).toEqual({ running: 0, right: 1400, dim: "1" });
        await close(page);
        await gone(page);
        await expect(d.opener(page)).toBeFocused();
      }
      expect(await watched(page)).toMatchObject({ frames: [], leaving: 0 });
    });
  }

  test("another card picked while the inspector leaves shows that card and takes focus", async ({ page }) => {
    await open(page);
    await DRAWERS["the inspector"].show(page);
    await settled(page);
    const rest = (await panel(page).boundingBox())!.x;
    const before = (await page.locator(".insp-body").elementHandle())!;
    await watch(card(page, "c0"));
    await hold(page);
    await page.keyboard.press("Escape");
    await expect(page.locator(".insp[data-leaving]")).toHaveCount(1);
    await expect(card(page, "c0")).toBeFocused();
    await expect(page.getByRole("dialog")).toHaveCount(0);

    await card(page, "c1").focus();
    await page.keyboard.press("Enter");
    const d = page.getByRole("dialog");
    await expect(d.getByRole("heading", { level: 2 })).toHaveText(/PR #81 /);
    await expect(d.getByRole("heading", { level: 2 })).toBeFocused();
    await expect(page.locator("[data-leaving], .insp[inert]")).toHaveCount(0);
    await expect(d).toHaveAttribute("aria-modal", "true");
    expect(await before.evaluate((el) => el.isConnected)).toBe(false);
    await expect.poll(() => d.evaluate((el) => el.getBoundingClientRect().right)).toBe(1400);
    await settled(page);
    const { returns } = await watched(page);
    expect(returns[0]!.left).toBeGreaterThan(rest);
    expect(returns[0]!.sliding).toBe(true);
    expect(falls(returns.map((f) => Math.max(f.left, rest)))).toBe(true);
    expect(returns.filter((f) => f.clipped)).toEqual([]);

    await letGo(page);
    await page.mouse.click(60, 600);
    await gone(page);
    await expect(card(page, "c1")).toBeFocused();
  });

  test("the same card reopened twice in a row stays open", async ({ page }) => {
    await open(page);
    await DRAWERS["the inspector"].show(page);
    const d = page.getByRole("dialog");
    for (let i = 0; i < 2; i++) {
      await page.keyboard.press("Escape");
      await expect(card(page, "c0")).toBeFocused();
      await page.keyboard.press("Enter");
      await expect(d.getByRole("heading", { level: 2 })).toBeFocused();
    }
    await settled(page);
    await expect(d.getByRole("heading", { level: 2 })).toHaveText(/PR #80 /);
    await expect(d).toHaveCount(1);
    await expect.poll(() => d.evaluate((el) => el.getBoundingClientRect().right)).toBe(1400);
  });

  test("Ask opened while Launch leaves takes over the drawer and keeps the draft", async ({ page }) => {
    await open(page);
    await composerButton(page, "launch").click();
    await page.locator("#issues").fill("acme/widgets#41");
    await settled(page);
    await watch(composerButton(page, "launch"));
    await hold(page);
    await page.keyboard.press("Escape");
    await expect(page.locator(".cmp[data-leaving]")).toHaveCount(1);
    await expect(composerButton(page, "launch")).toBeFocused();

    await page.keyboard.press("a");
    const d = page.getByRole("dialog", { name: "Ask your agent" });
    await expect(d).toBeVisible();
    await expect(page.locator("#question")).toBeFocused();
    await expect(page.locator("[data-leaving], .cmp[inert]")).toHaveCount(0);
    await settled(page);
    await expect.poll(() => d.evaluate((el) => el.getBoundingClientRect().right)).toBe(1400);

    await letGo(page);
    await page.keyboard.press("Escape");
    await gone(page);
    await composerButton(page, "launch").click();
    await expect(page.locator("#issues")).toHaveValue("acme/widgets#41");
  });

  for (const [name, going, coming] of [
    ["Launch opened while the inspector leaves", "the inspector", "Launch and Ask"],
    ["the inspector opened while Launch leaves", "Launch and Ask", "the inspector"],
  ] as const) {
    test(`${name} slides in over it without the backdrop flashing`, async ({ page }) => {
      await open(page);
      await DRAWERS[going].show(page);
      await settled(page);
      await watch(DRAWERS[going].opener(page));
      await hold(page);
      await page.keyboard.press("Escape");
      const old = page.locator(":is(.insp, .cmp)[data-leaving]");
      await expect(old).toHaveCount(1);
      if (coming === "Launch and Ask") await page.keyboard.press("l");
      else await DRAWERS[coming].show(page);
      await expect(page.getByRole("dialog")).toBeVisible();
      const level = (l: Locator) => l.evaluate((el) => Number(getComputedStyle(el).zIndex));
      expect(await level(old)).toBeLessThan(await level(page.getByRole("dialog")));
      expect(await level(page.locator(":is(.insp-scrim, .cmp-scrim)[data-leaving]"))).toBeLessThan(await level(page.locator(":is(.insp-scrim, .cmp-scrim):not([data-leaving])")));
      await letGo(page);
      await expect(page.locator("[data-leaving]")).toHaveCount(0);
      await settled(page);
      expect(Math.min(...(await watched(page)).cover)).toBeGreaterThan(0.6);
    });
  }

  test("Focus entered while the inspector leaves docks it without a slide", async ({ page }) => {
    await open(page);
    await DRAWERS["the inspector"].show(page);
    await settled(page);
    await watch(card(page, "c0"));
    await hold(page);
    await page.keyboard.press("Escape");
    await expect(page.locator(".insp[data-leaving]")).toHaveCount(1);
    await page.keyboard.press("f");
    const docked = page.locator(".insp[data-docked]");
    await expect(docked.getByRole("heading", { level: 2 })).toBeVisible();
    const rest = (await docked.boundingBox())!.x;
    const { returns } = await watched(page);
    expect(returns.length).toBeGreaterThan(0);
    expect(returns.filter((f) => f.sliding || f.left !== rest)).toEqual([]);
  });

  test("docking the inspector for Focus, and leaving it, slides nothing", async ({ page }) => {
    await open(page);
    await DRAWERS["the inspector"].show(page);
    await settled(page);
    await watch(card(page, "c0"));
    await page.keyboard.press("f");
    const docked = page.locator(".insp[data-docked]");
    await expect(docked).toBeVisible();
    await expect(scrim(page)).toHaveCount(0);
    await docked.getByRole("button", { name: "Back to overview" }).click();
    await expect(page.getByRole("dialog")).toBeVisible();
    expect((await watched(page)).leaving).toBe(0);

    await page.keyboard.press("Escape");
    await gone(page);
    const slid = (await watched(page)).leaving;
    expect(slid).toBeGreaterThan(0);
    await card(page, "c0").focus();
    await page.keyboard.press("f");
    await expect(docked).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(docked).toHaveCount(0);
    await gone(page);
    expect((await watched(page)).leaving).toBe(slid);
  });
});

const SHEETS = {
  "the inspector": {
    ...DRAWERS["the inspector"],
    grip: ".insp-top",
    async ready(page: Page) {
      await phoneSection(page, /^Needs you/);
    },
  },
  "Launch and Ask": { ...DRAWERS["Launch and Ask"], grip: ".cmp-top", ready: async () => {} },
};

test.describe("phone", () => {
  test.skip(({ isMobile }) => !isMobile, "the drawers are sheets on a phone");

  for (const [name, d] of Object.entries(SHEETS)) {
    async function begin(page: Page) {
      await open(page);
      await d.ready(page);
      await d.show(page);
      await expect(page.getByRole("dialog")).toBeVisible();
      await settled(page);
      await watch(d.opener(page));
      return (await panel(page).boundingBox())!.y;
    }

    async function pull(page: Page, by: number) {
      const grip = (await page.locator(d.grip).boundingBox())!;
      const from = (await panel(page).boundingBox())!.y;
      await page.mouse.move(180, grip.y + 5);
      await page.mouse.down();
      await page.mouse.move(180, grip.y + 5 + by, { steps: 5 });
      await expect.poll(async () => (await panel(page).boundingBox())!.y).toBeCloseTo(from + by, 0);
      await page.mouse.up();
    }

    test(`${name} goes back down with its backdrop`, async ({ page }) => {
      const rest = await begin(page);
      await WAYS.Close(page);
      await gone(page);
      const seen = await watched(page);
      quiet(seen);
      slides(seen.path, "top", rest, 844);
    });

    test(name + " closes when you tap the handle", async ({ page }) => {
      await begin(page);
      const grip = (await page.locator(d.grip).boundingBox())!;
      await page.touchscreen.tap(grip.x + grip.width / 2, grip.y + 8);
      await gone(page);
      await expect(d.opener(page)).toBeFocused();
    });

    test(`${name} pulled down leaves from where the finger let go`, async ({ page }) => {
      const rest = await begin(page);
      await pull(page, 200);
      await gone(page);
      slides((await watched(page)).path, "top", rest + 200, 844);
    });

    test(`${name} closed under a finger still slides down`, async ({ page }) => {
      const rest = await begin(page);
      const grip = (await page.locator(d.grip).boundingBox())!;
      await page.mouse.move(180, grip.y + 5);
      await page.mouse.down();
      await page.mouse.move(180, grip.y + 45, { steps: 3 });
      await page.locator(d.grip).getByRole("button").last().press("Escape");
      await gone(page);
      await page.mouse.up();
      slides((await watched(page)).path, "top", rest + 40, 844);
    });

    test(`${name} pulled a little slides back up and stays`, async ({ page }) => {
      const rest = await begin(page);
      await pull(page, 40);
      await expect.poll(async () => (await panel(page).boundingBox())!.y).toBe(rest);
      await expect(page.getByRole("dialog")).toBeVisible();
      expect((await watched(page)).leaving).toBe(0);
    });

    test(`${name} reopened while it leaves slides back up from there`, async ({ page }) => {
      const rest = await begin(page);
      await hold(page);
      await page.keyboard.press("Escape");
      await expect(page.locator(":is(.insp, .cmp)[data-leaving]")).toHaveCount(1);
      await expect(d.opener(page)).toBeFocused();
      await page.keyboard.press("Enter");
      await expect(page.getByRole("dialog")).toBeVisible();
      await expect(page.locator("[data-leaving]")).toHaveCount(0);
      await expect.poll(async () => (await panel(page).boundingBox())!.y).toBe(rest);
      const { returns } = await watched(page);
      const tops = returns.map((f) => f.top);
      expect(tops[0]!).toBeGreaterThan(rest);
      expect(returns[0]!.sliding).toBe(true);
      expect(falls(tops.map((y) => Math.max(y, rest)))).toBe(true);
    });

    test(`${name} closes at once under reduced motion`, async ({ page }) => {
      await page.emulateMedia({ reducedMotion: "reduce" });
      await begin(page);
      await WAYS.Close(page);
      await gone(page);
      expect(await watched(page)).toMatchObject({ frames: [], leaving: 0 });
    });
  }
});
