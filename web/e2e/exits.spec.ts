import { expect, test, type Locator, type Page } from "@playwright/test";
import { boardState, fromMenu, gateCards, holdStream, openFilters, pane, phoneSection, serveBoard, showEveryDecision, watchCsp } from "./board";
import { QUAY, FakeThemes } from "./themes";

interface Step {
  left: number;
  top: number;
  opacity: number;
  dim: number;
}

interface Start {
  inert: boolean;
  named: boolean;
  modal: number;
  held: boolean;
  blocked: boolean;
}

interface Watched {
  starts: Start[];
  paths: Step[][];
  returns: Step[];
}

type Hooks = { __watched: Watched; __hold: boolean };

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

const id = (n: number) => `acme/widgets#${n}`;
const ago = (mins: number) => new Date(Date.now() - mins * 60000).toISOString();

const node = (n: number, extra: Record<string, unknown> = {}) => ({
  id: id(n),
  repo: "acme/widgets",
  number: n,
  label: `widgets#${n}`,
  url: `https://github.com/acme/widgets/issues/${n}`,
  title: `Widget issue ${n}`,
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
  ticket: null,
  warnings: [],
  ...extra,
});

const rollup = (rid: string) => ({
  id: rid,
  name: `Initiative ${rid}`,
  kind: "epic_run",
  repo: "acme/widgets",
  runId: rid,
  epicId: null,
  progress: { done: 0, total: 3, running: 0, blocked: 0, failed: 0, needsYou: 0, idle: 0, paused: 0, waiting: 1, ready: 1, skipped: 0, graphWaiting: [], graphReady: [], graphDone: [], graphSkipped: [] },
  slots: { used: 0, activeWork: 0, activeWorkers: 0, includesWatcher: false },
  health: { state: "idle", reason: "" },
});

const FLOW = {
  enabled: true,
  launch: "ask",
  maxTickets: 2,
  maxTicketsTotal: 4,
  free: 1,
  running: [],
  queue: [],
  blocked: [],
  skipped: [],
  runs: [],
  initiatives: [rollup("run-a"), rollup("run-b")],
  topBottleneck: null,
  graph: {
    nodes: [
      node(1, { initiativeId: "run-a", unlocks: [id(2)] }),
      node(2, { initiativeId: "run-a", blockedBy: [id(1)] }),
      node(3, { initiativeId: "run-b", ready: true }),
    ],
    edges: [],
    warnings: [],
  },
};

const MODEL = { mode: "model", instanceId: "codex-a", provider: "codex-a", model: "gpt-5", source: "default" };
const MODELS = {
  instanceLabels: { "codex-a": "Codex A" },
  providers: [{ id: "codex-a", driver: "codex", models: [{ id: "gpt-5", efforts: ["low", "high"] }] }],
  pools: [],
  ticket: { ...MODEL, effort: "high" },
  worker: null,
  ask: MODEL,
};

const news = (handle: string, head: string, mins: number) => ({ handle, label: "widgets#12 PR 1/2", ticket: "th-12", ticketLabel: "widgets#12", head, kind: "note", iso: ago(mins), at: "10:00", repo: "acme/widgets" });

function board() {
  const [first, ...rest] = gateCards(3);
  return {
    ...boardState([{ ...first, label: "widgets#5", run: { epic: id(5) } }, ...rest]),
    flow: true,
    feed: [news("m3", "checks green", 2), news("m2", "review started", 5), { ...news("m1", "GitHub push confirmed. acme/widgets main", 8), label: "board", ticket: null }],
    service: {
      version: "0.35.0",
      t3: { connected: true, lastError: null },
      tokenExpiresAt: null,
      tokenExpiresIso: null,
      watcher: { alive: true, lastPass: "10:00", lastPassAt: null },
      openLinks: "tab",
      undoSecs: 1,
      update: { current: "0.35.0", latest: "0.36.0", available: true, notes: "https://example.test/notes", command: "inspan update" },
      skills: { present: true, release: "0.35.0", installed: "0.34.0", fix: "inspan skills update", fixes: ["inspan skills update"], missingSteps: [] },
      modelsRev: 0,
      modelsSession: "s",
    },
    routing: {
      mode: "pool",
      pool: "claude",
      strategy: "weighted",
      shareBasis: "picks",
      picks: 12,
      window: "24h",
      error: null,
      runningError: null,
      members: [{ instanceId: "claude-b", status: "ready", share: 1, reason: "", running: 2 }],
    },
  };
}

async function open(page: Page, at = "") {
  const state = board();
  await page.addInitScript(() => localStorage.setItem("t3board.layout", "dispatch"));
  await serveBoard(page, state);
  await holdStream(page, state);
  await new FakeThemes(null).serve(page);
  await page.route(/\/api\/flow$/, (route) => route.fulfill({ status: 200, json: FLOW }));
  await page.route(/\/api\/usage-stats/, (route) => route.fulfill({ status: 200, json: { mode: "off", members: [], former: [], recent: [], warnings: [], window: "24h" } }));
  await page.route(/\/api\/models(\/\w+)?$/, (route) => route.fulfill({ status: 200, json: MODELS }));
  await page.route(/\/api\/flow\/runs\/preview$/, (route) => route.fulfill({ status: 200, json: { slots: 1, free: 1, optIn: [], start: [], wait: [], skipped: [] } }));
  await page.route(/\/api\/msg\/\w+$/, (route) => route.fulfill({ status: 200, json: { body: "The whole ask, word for word.", from: "worker-0" } }));
  await page.route(/\/api\/cards\/[^/]+\/answer$/, (route) => route.fulfill({ status: 200, json: { ok: true, asked: false } }));
  await page.goto(`./${at}`);
  await expect(page.locator(".top")).toBeVisible();
}

const card = (page: Page, cid: string) => page.locator(`article.nc[data-card="${cid}"]`);
const menuButton = (page: Page) => page.getByRole("button", { name: "Menu", exact: true });

async function decisions(page: Page, isMobile: boolean) {
  if (isMobile) await phoneSection(page, /^Needs you/);
  await expect(card(page, "c0")).toBeVisible();
}

interface Surface {
  at?: string;
  only?: "desktop" | "phone";
  layer: string;
  says: string | RegExp;
  way: "fades" | "right" | "down";
  backdrop?: boolean;
  grows?: boolean;
  ready?: (page: Page, isMobile: boolean) => Promise<void>;
  opener: (page: Page) => Locator;
  show?: (page: Page) => Promise<void>;
  hide?: (page: Page) => Promise<void>;
}

const modelToggle = (page: Page) => page.getByRole("region", { name: "Ticket launches" }).locator("button[aria-expanded]").first();
const escape = (page: Page) => page.keyboard.press("Escape");

const SURFACES: Record<string, Surface> = {
  Settings: {
    layer: ".settings-dlg",
    says: "Settings",
    way: "fades",
    backdrop: true,
    opener: menuButton,
    show: (page) => fromMenu(page, "Settings"),
  },
  "Keyboard shortcuts": {
    layer: ".keys-dlg",
    says: "Keyboard shortcuts",
    way: "fades",
    backdrop: true,
    opener: menuButton,
    show: (page) => fromMenu(page, "Keyboard shortcuts"),
  },
  "the Run dialog": {
    layer: ".run-dlg",
    says: "Launch epic acme/widgets#5",
    way: "fades",
    backdrop: true,
    ready: decisions,
    opener: (page) => page.getByRole("button", { name: "Preview the run over widgets#5's sub-issues" }),
  },
  "Plan work": {
    at: "#queue",
    layer: ".plan-dlg",
    says: "Plan work",
    way: "right",
    backdrop: true,
    opener: (page) => page.locator("main [data-lead]").getByRole("button", { name: /^Plan work/ }),
  },
  "the full message": {
    layer: ".fm-dlg",
    says: "The whole ask, word for word.",
    way: "fades",
    backdrop: true,
    ready: decisions,
    opener: (page) => card(page, "c0").getByRole("button", { name: "More for c0 widgets#5" }),
    async show(page) {
      await this.opener(page).click();
      await page.getByRole("menuitem", { name: "Full message for c0 widgets#5" }).click();
    },
  },
  "the Dispatch sheet": {
    only: "phone",
    layer: ".phone-sheet[aria-label='Dispatch']",
    says: "Needs you",
    way: "down",
    backdrop: true,
    opener: (page) => page.locator("#vtab-dispatch"),
    hide: (page) => page.getByRole("dialog", { name: "Dispatch" }).getByRole("button", { name: "Done" }).click(),
  },
  "the search sheet": {
    only: "phone",
    layer: ".phone-sheet[aria-label='Search and filters']",
    says: "Status",
    way: "down",
    backdrop: true,
    opener: (page) => page.getByRole("button", { name: /^Search and filters/ }),
    hide: (page) => page.getByRole("dialog", { name: "Search and filters" }).getByRole("button", { name: "Done" }).click(),
  },
  "the header menu": { layer: ".hmenu-pop", says: "Settings", way: "fades", grows: true, opener: menuButton },
  "a card's menu": {
    layer: ".rmenu:not(.hmenu-pop)",
    says: "Full message",
    way: "fades",
    ready: decisions,
    opener: (page) => card(page, "c0").locator('a[href], button:not([disabled]), [tabindex="0"]').first(),
    show: (page) => card(page, "c0").click({ button: "right", position: { x: 5, y: 5 } }),
  },
  "the routing popover": { layer: ".route-pop", says: "claude-b", way: "fades", grows: true, opener: (page) => page.getByRole("button", { name: /^Launch routing/ }) },
  "the capacity popover": { layer: ".cap-pop", says: "Room for 2 more tickets", way: "fades", grows: true, opener: (page) => page.getByRole("button", { name: /^Capacity:/ }) },
  "the update popover": { layer: ".upd-pop:not(.drift-pop)", says: "0.36.0", way: "fades", grows: true, opener: (page) => page.getByRole("button", { name: "Update to 0.36.0" }) },
  "the skills popover": { layer: ".drift-pop", says: "inspan skills update", way: "fades", grows: true, opener: (page) => page.getByRole("button", { name: /^Skills out of date/ }) },
  "the version popover": { only: "desktop", layer: ".ver-pop", says: "0.35.0", way: "fades", grows: true, opener: (page) => page.getByRole("button", { name: "Inspan version" }) },
  "the theme picker": {
    layer: ".tp-pop:not(.te)",
    says: QUAY.name,
    way: "fades",
    grows: true,
    opener: menuButton,
    show: (page) => fromMenu(page, "Themes"),
  },
  "the theme editor": {
    layer: ".te",
    says: "Cancel",
    way: "fades",
    grows: true,
    opener: menuButton,
    async show(page) {
      await fromMenu(page, "Themes");
      await page.locator(".tp-pop:not(.te, [data-leaving])").getByRole("button", { name: /^(Customize|Edit) .*…$/ }).click();
    },
    hide: (page) => page.locator(".te:not([data-leaving])").getByRole("button", { name: "Cancel" }).click(),
  },
  "a filter's options": {
    layer: ".fb-pop[aria-label='Card kind filter']",
    says: "gate",
    way: "fades",
    ready: (page) => openFilters(page),
    opener: (page) => page.locator(".fb-btn[aria-label^='Card kind filter']"),
  },
  "the saved filters": {
    layer: ".fb-pop[aria-label='Contexts']",
    says: "All",
    way: "fades",
    ready: (page) => openFilters(page),
    opener: (page) => page.getByRole("button", { name: /^Context:/ }),
  },
  "Plan work's rules": {
    at: "#queue",
    layer: ".pl-rules",
    says: "Launch is ask",
    way: "fades",
    ready: async (page) => {
      await page.locator("main [data-lead]").getByRole("button", { name: /^Plan work/ }).click();
      await expect(page.locator(".plan-dlg")).toHaveCSS("translate", "none");
    },
    opener: (page) => page.getByRole("button", { name: /Rules$/ }),
    hide: (page) => page.getByRole("button", { name: /Rules$/ }).click(),
  },
  "an expanded graph group": {
    at: "#queue",
    layer: ".gzexp",
    says: "Initiative run-a expanded",
    way: "fades",
    ready: async (page) => {
      await pane(page, "graph").getByRole("button", { name: /^Grouped/ }).click();
    },
    opener: (page) => pane(page, "graph").locator(".gzn").first(),
    hide: (page) => page.getByRole("button", { name: "Collapse group" }).click(),
  },
  "earlier activity": {
    at: "#activity",
    layer: ".af-earlier",
    says: "Review started",
    way: "fades",
    opener: (page) => pane(page, "activity").locator(".af-row").first().getByRole("button", { name: /^(Show|Hide) .*earlier/ }),
    hide: (page) => pane(page, "activity").locator(".af-row").first().getByRole("button", { name: /^Hide .*earlier/ }).click(),
  },
  "the board log": {
    at: "#activity",
    layer: ".af-log .af-earlier",
    says: /push confirmed/i,
    way: "fades",
    opener: (page) => pane(page, "activity").getByRole("button", { name: /^(Show|Hide) board log/ }),
    hide: (page) => pane(page, "activity").getByRole("button", { name: /^Hide board log/ }).click(),
  },
  "a model's settings": {
    layer: ".md-drawer",
    says: "Effort",
    way: "fades",
    ready: async (page) => {
      await page.locator('.top [data-composer="launch"]').click();
      await page.getByRole("button", { name: "Change the launch model in Settings" }).click();
      const drawer = page.locator(".md-drawer");
      await expect(drawer.getByRole("button", { name: "Specific model" })).toBeFocused();
      await modelToggle(page).click();
      await expect(drawer).toHaveCount(0);
      await expect(page.locator(".cmp[data-leaving]")).toHaveCount(0);
    },
    opener: modelToggle,
    hide: (page) => modelToggle(page).click(),
  },
};

async function watch(page: Page, layer: string) {
  await page.evaluate((sel) => {
    const w = window as unknown as Hooks;
    const watched: Watched = { starts: [], paths: [], returns: [] };
    w.__watched = watched;
    w.__hold = false;
    const seen = new WeakSet<Element>();
    const look = (el: HTMLElement) => {
      const r = el.getBoundingClientRect();
      return { left: Math.min(r.left, innerWidth), top: Math.min(r.top, innerHeight), opacity: Number(getComputedStyle(el).opacity), dim: Number(getComputedStyle(el, "::backdrop").opacity) };
    };
    new MutationObserver((changes) => {
      for (const { target } of changes) {
        if (!(target instanceof HTMLElement) || !target.matches(sel)) continue;
        if (!target.matches("[data-leaving]")) {
          if (seen.delete(target) && target.matches("[open]")) watched.returns.push(look(target));
          continue;
        }
        if (seen.has(target)) continue;
        seen.add(target);
        const r = target.getBoundingClientRect();
        const spots = [0.1, 0.5, 0.9].map((at) => document.elementFromPoint(r.left + r.width * at, r.top + r.height / 2));
        const beside = document.elementFromPoint(2, innerHeight / 2);
        watched.starts.push({
          inert: target.inert,
          named: target.matches("[role=dialog], [role=menu], [aria-modal]"),
          modal: document.querySelectorAll(`${sel}:modal`).length,
          held: target.contains(document.activeElement),
          blocked: [...spots, beside].some((el) => !!el && (target.contains(el) || el === target)),
        });
        const moving = target.getAnimations({ subtree: true }).filter((a) => a instanceof CSSTransition && (a.effect as KeyframeEffect).target === target);
        for (const a of moving) a.pause();
        const path: Step[] = [];
        for (let i = 0; i < 10; i++) {
          for (const a of moving) a.currentTime = (Number(a.effect!.getComputedTiming().endTime) * i) / 9.01;
          path.push(look(target));
        }
        watched.paths.push(path);
        for (const a of moving) {
          a.currentTime = w.__hold ? 30 : 0;
          if (!w.__hold) a.play();
        }
      }
    }).observe(document.body, { subtree: true, attributeFilter: ["data-leaving"] });
  }, layer);
}

const watched = (page: Page) => page.evaluate(() => (window as unknown as Hooks).__watched);
const hold = (page: Page) => page.evaluate(() => void ((window as unknown as Hooks).__hold = true));
const letGo = (page: Page) =>
  page.evaluate(() => {
    (window as unknown as Hooks).__hold = false;
    for (const a of document.getAnimations()) if (a.playState === "paused") a.play();
  });

const up = (page: Page, s: Surface) => page.locator(`${s.layer}:not([data-leaving]):visible`);

async function settled(page: Page, s: Surface) {
  await expect(up(page, s)).toHaveCount(1);
  await expect(up(page, s)).toContainText(s.says);
  await up(page, s).evaluate((el) => Promise.allSettled(el.getAnimations({ subtree: true }).map((a) => (a.effect?.getComputedTiming().endTime === Infinity ? null : a.finished))));
}

const gone = (page: Page, s: Surface) => expect(page.locator(`${s.layer}:visible`)).toHaveCount(0);
const focused = (page: Page) =>
  page.evaluate(() => {
    const el = document.activeElement!;
    return `${el.tagName} ${el.id && !/^[_«:]/.test(el.id) ? el.id : ""} ${el.className} ${el.getAttribute("aria-label") ?? el.textContent?.slice(0, 40)}`;
  });

const reach = async (page: Page, s: Surface) => {
  const from = (await s.opener(page).boundingBox())!;
  const at = await up(page, s).evaluate((el) => {
    const r = el.getBoundingClientRect();
    const [x, y] = getComputedStyle(el).transformOrigin.split(" ").map(parseFloat);
    return { x: r.left + x!, y: r.top + y! };
  });
  return Math.max(from.x - at.x, at.x - from.x - from.width, from.y - at.y, at.y - from.y - from.height);
};

const falls = (values: number[]) => values.every((v, i) => i === 0 || v <= values[i - 1]! + 0.02);

function moves(path: Step[], s: Surface) {
  const edge = s.way === "right" ? "left" : "top";
  if (s.way === "fades") {
    const at = path.map((p) => p.opacity);
    expect(at[0]).toBeGreaterThan(0.95);
    expect(falls(at)).toBe(true);
    expect(at.some((o) => o > 0.05 && o < 0.95)).toBe(true);
    expect(at.at(-1)).toBeLessThan(0.1);
  } else {
    const at = path.map((p) => p[edge]);
    expect(falls(at.map((x) => -x))).toBe(true);
    expect(at.at(-1)! - at[0]!).toBeGreaterThan(200);
    expect(path.every((p) => p.opacity === 1)).toBe(true);
  }
  if (!s.backdrop) return;
  const dim = path.map((p) => p.dim);
  expect(dim[0]).toBeGreaterThan(0.95);
  expect(falls(dim)).toBe(true);
  expect(dim.some((o) => o > 0.05 && o < 0.95)).toBe(true);
  expect(dim.at(-1)).toBeLessThan(0.1);
}

for (const [name, s] of Object.entries(SURFACES)) {
  test.describe(name, () => {
    test.skip(({ isMobile }) => s.only === (isMobile ? "desktop" : "phone"), "this surface belongs to the other screen size");
    const show = (page: Page) => (s.show ? s.show(page) : s.opener(page).click());
    const hide = s.hide ?? escape;

    test("closes with motion, out of the way, and opens again while it leaves", async ({ page, isMobile }) => {
      await open(page, s.at);
      await s.ready?.(page, isMobile);
      await show(page);
      await settled(page, s);
      if (s.grows) expect(await reach(page, s)).toBeLessThanOrEqual(10);
      const first = await focused(page);
      await watch(page, s.layer);
      await hide(page);
      await gone(page, s);
      await expect(s.opener(page)).toBeFocused();
      const once = await watched(page);
      expect(once.starts).toEqual([{ inert: true, named: false, modal: 0, held: false, blocked: false }]);
      moves(once.paths[0]!, s);

      for (let i = 0; i < 2; i++) {
        await show(page);
        await settled(page, s);
        await hold(page);
        await hide(page);
        await expect(page.locator(`${s.layer}[data-leaving]`)).toHaveCount(1);
        await expect(s.opener(page)).toBeFocused();
        await show(page);
        await expect(up(page, s)).toHaveCount(1);
        await letGo(page);
        await settled(page, s);
        await expect(page.locator("[data-leaving]")).toHaveCount(0);
        await expect(page.locator(`${s.layer}[inert]`)).toHaveCount(0);
        await expect(up(page, s)).toHaveCSS("opacity", "1");
        expect(await focused(page)).toBe(first);
        expect(
          await up(page, s).evaluate((el) => {
            const r = el.getBoundingClientRect();
            const top = document.elementFromPoint(r.left + r.width / 2, Math.min(r.top + r.height / 2, innerHeight - 90));
            return !!top && (el === top || el.contains(top));
          }),
        ).toBe(true);
        await hide(page);
        await gone(page, s);
        await expect(s.opener(page)).toBeFocused();
      }
      for (const back of (await watched(page)).returns) expect(back.dim).toBeGreaterThan(0.3);
    });

    test("closes at once under reduced motion", async ({ page, isMobile }) => {
      await page.emulateMedia({ reducedMotion: "reduce" });
      await open(page, s.at);
      await s.ready?.(page, isMobile);
      await watch(page, s.layer);
      for (let i = 0; i < 2; i++) {
        await show(page);
        await expect(up(page, s)).toHaveCount(1);
        expect(await up(page, s).evaluate((el) => el.getAnimations({ subtree: true }).filter((a) => (a.effect as KeyframeEffect).target === el).length)).toBe(0);
        await hide(page);
        await gone(page, s);
        await expect(s.opener(page)).toBeFocused();
      }
      expect(await watched(page)).toEqual({ starts: [], paths: [], returns: [] });
    });
  });
}

const toasts = (page: Page) => page.locator(".nc-toast:not([data-leaving])");

async function twoNotices(page: Page, isMobile: boolean) {
  await open(page);
  await decisions(page, isMobile);
  await showEveryDecision(page);
  for (const c of ["c1", "c2"]) await card(page, c).getByRole("button", { name: /^merge, reply to / }).evaluate((el: HTMLButtonElement) => el.click());
  await expect(toasts(page)).toHaveCount(2, { timeout: 8000 });
  await toasts(page).last().hover();
  await toasts(page).last().getByRole("button", { name: "Dismiss this notice" }).focus();
  await page.locator(".done-dock").evaluate((el) => Promise.allSettled(el.getAnimations({ subtree: true }).map((a) => (a instanceof CSSTransition ? a.finished : null))));
}

test("a dismissed notice leaves the way it came and the other one stays", async ({ page, isMobile }) => {
  await twoNotices(page, isMobile);
  await watch(page, ".nc-toast");
  await page.keyboard.press("Enter");
  await expect(toasts(page)).toHaveCount(1);
  await expect(page.locator(".nc-toast")).toHaveCount(1);
  await expect(page.locator(":focus")).toHaveCount(1);
  await toasts(page).getByRole("button", { name: "Dismiss this notice" }).press("Enter");
  await expect(page.locator(".done-dock")).toHaveCount(0);
  await expect(page.locator(":focus")).toHaveCount(1);
  const { starts, paths } = await watched(page);
  expect(starts).toEqual(Array(2).fill({ inert: true, named: false, modal: 0, held: false, blocked: false }));
  for (const path of paths) {
    expect(path[0]!.opacity).toBeGreaterThan(0.95);
    expect(falls(path.map((p) => p.opacity))).toBe(true);
    expect(falls(path.map((p) => p.top))).toBe(true);
    expect(path[0]!.top - path.at(-1)!.top).toBeGreaterThan(10);
    expect(path.at(-1)!.opacity).toBeLessThan(0.1);
  }
});

test("a dismissed notice goes at once under reduced motion", async ({ page, isMobile }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await twoNotices(page, isMobile);
  await watch(page, ".nc-toast");
  await page.keyboard.press("Enter");
  await expect(page.locator(".nc-toast")).toHaveCount(1);
  await toasts(page).getByRole("button", { name: "Dismiss this notice" }).press("Enter");
  await expect(page.locator(".done-dock")).toHaveCount(0);
  expect(await watched(page)).toEqual({ starts: [], paths: [], returns: [] });
});

test("the theme editor takes the picker's place, and both leave", async ({ page }) => {
  await open(page);
  const picker = page.locator(".tp-pop:not(.te):not([data-leaving])");
  const editor = page.locator(".te:not([data-leaving])");
  await watch(page, ".tp-pop");
  await hold(page);
  for (let i = 0; i < 2; i++) {
    await fromMenu(page, "Themes");
    await expect(picker).toBeVisible();
    await expect(picker.locator(":focus")).toHaveCount(1);
    await picker.getByRole("button", { name: /^(Customize|Edit) .*…$/ }).click();
    const name = editor.getByRole("textbox", { name: "Name", exact: true });
    await expect(name).toBeFocused();
    await expect(name).not.toHaveValue("Dropped");
    await expect(picker).toHaveCount(0);
    await name.fill("Dropped");
    await editor.getByRole("button", { name: "Cancel" }).click();
    await expect(editor).toHaveCount(0);
    await expect(menuButton(page)).toBeFocused();
    await expect(page.locator(".te[inert]")).toHaveCount(i + 1);
  }
  await letGo(page);
  await expect(page.locator(".tp-pop")).toHaveCount(0);
  const { starts } = await watched(page);
  expect(starts.length).toBeGreaterThanOrEqual(3);
  expect(starts.filter((s) => !s.inert || s.named || s.held || s.blocked)).toEqual([]);
});

test("a filter's options give way to the next filter's", async ({ page, isMobile }) => {
  await open(page);
  await openFilters(page);
  const pop = (name: string) => page.locator(`.fb-pop[aria-label='${name} filter']`);
  const button = (name: string) => page.locator(`.fb-btn[aria-label^='${name} filter']`);
  await button("Card kind").click();
  await expect(pop("Card kind")).toHaveCSS("opacity", "1");
  const top = (await button("Card kind").boundingBox())!.y;
  await watch(page, ".fb-pop");
  await hold(page);
  await button("Status").click();
  await expect(pop("Status")).toBeVisible();
  if (isMobile) await expect(pop("Card kind")).toBeHidden();
  else await expect(pop("Card kind")).toHaveAttribute("inert");
  await button("Card kind").click();
  await expect(pop("Card kind")).not.toHaveAttribute("inert");
  await expect(pop("Card kind").getByRole("textbox")).toBeFocused();
  await letGo(page);
  await expect(page.locator("[data-leaving]")).toHaveCount(0);
  await expect(page.locator(".fb-pop:visible")).toHaveCount(1);
  await expect(pop("Card kind")).toHaveCSS("opacity", "1");
  expect((await button("Card kind").boundingBox())!.y).toBeCloseTo(top, 0);
});

const EARLY: Record<string, { layer: string; way: (isMobile: boolean) => "fades" | "right" | "down"; only?: "phone"; show: (page: Page) => Promise<void>; opener: (page: Page) => Locator; backdrop?: boolean }> = {
  "a dialog": { layer: ".settings-dlg", way: () => "fades", backdrop: true, show: (page) => fromMenu(page, "Settings"), opener: menuButton },
  "a phone sheet": { layer: ".phone-sheet[aria-label='Dispatch']", way: () => "down", only: "phone", backdrop: true, show: (page) => page.locator("#vtab-dispatch").click({ noWaitAfter: true }), opener: (page) => page.locator("#vtab-dispatch") },
  "the Launch drawer": { layer: ".cmp", way: (isMobile) => (isMobile ? "down" : "right"), show: (page) => page.locator('.top [data-composer="launch"]').click(), opener: (page) => page.locator('.top [data-composer="launch"]') },
};

for (const [name, s] of Object.entries(EARLY)) {
  test(`${name} closed while it opens turns back from where it is`, async ({ page, isMobile }) => {
    test.skip(s.only === "phone" && !isMobile, "this surface belongs to the other screen size");
    await open(page);
    await watch(page, s.layer);
    await page.evaluate((sel) => {
      new MutationObserver((_, me) => {
        const el = document.querySelector<HTMLElement>(`${sel}:not([hidden], dialog:not([open]))`);
        if (!el) return;
        me.disconnect();
        requestAnimationFrame(() => {
          const moving = el.getAnimations({ subtree: true }).filter((a) => a instanceof CSSTransition && (a.effect as KeyframeEffect).target === el);
          for (const a of moving) {
            a.pause();
            a.currentTime = Number(a.effect!.getComputedTiming().endTime) / 4;
          }
          const r = el.getBoundingClientRect();
          el.dataset.paused = JSON.stringify({ left: r.left, top: r.top, opacity: Number(getComputedStyle(el).opacity), dim: Number(getComputedStyle(el, "::backdrop").opacity) });
        });
      }).observe(document.body, { subtree: true, childList: true, attributeFilter: ["open", "hidden"] });
    }, s.layer);
    await s.show(page);
    const layer = page.locator(`${s.layer}[data-paused]`);
    await expect(layer).toBeVisible();
    const from = JSON.parse((await layer.getAttribute("data-paused"))!) as Step;
    await escape(page);
    await expect(page.locator(s.layer)).toBeHidden();
    await expect(s.opener(page)).toBeFocused();
    const [path] = (await watched(page)).paths;
    const part = s.way(isMobile) === "fades" ? "opacity" : s.way(isMobile) === "right" ? "left" : "top";
    const at = path!.map((p) => (part === "opacity" ? p.opacity : -p[part]));
    expect(falls(at)).toBe(true);
    expect(path![0]![part]).toBeCloseTo(from[part], 0);
    expect(at[0]! - at.at(-1)!).toBeGreaterThan(part === "opacity" ? 0.05 : 50);
    if (part === "opacity") expect(from.opacity).toBeLessThan(0.95);
    if (!s.backdrop) return;
    expect(from.dim).toBeGreaterThan(0.02);
    expect(from.dim).toBeLessThan(0.95);
    expect(path![0]!.dim).toBeCloseTo(from.dim, 1);
    expect(falls(path!.map((p) => p.dim))).toBe(true);
  });
}

test("leaving Focus shows the inspector in place without a slide", async ({ page, isMobile }) => {
  test.skip(isMobile, "Focus needs a wide window");
  await page.setViewportSize({ width: 600, height: 900 });
  await open(page);
  await decisions(page, true);
  await card(page, "c0").focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("dialog")).toBeVisible();
  await page.setViewportSize({ width: 1400, height: 900 });
  await expect(page.locator(".phone-bar")).toHaveCount(0);
  await page.keyboard.press("f");
  const docked = page.locator(".insp[data-docked]");
  await expect(docked).toBeVisible();
  await page.evaluate(() => {
    const w = window as unknown as { __slid: number[] };
    w.__slid = [];
    const tick = () => {
      const el = document.querySelector(".insp:not([data-docked])");
      if (el) w.__slid.push(Math.round(el.getBoundingClientRect().right));
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  });
  await docked.getByRole("button", { name: "Back to overview" }).click();
  await expect(page.getByRole("dialog")).toBeVisible();
  const slid = () => page.evaluate(() => (window as unknown as { __slid: number[] }).__slid);
  await expect.poll(async () => (await slid()).length).toBeGreaterThan(20);
  expect([...new Set(await slid())]).toEqual([1400]);
});

test("the Launch drawer keeps its model choices open while it leaves", async ({ page }) => {
  await open(page);
  const launch = page.locator('.top [data-composer="launch"]');
  const choices = page.locator("#launch-once");
  const toggle = page.locator("#launch-once-btn");
  await launch.click();
  await toggle.click();
  await expect(choices).toBeVisible();
  await watch(page, ".cmp");
  await hold(page);
  await page.getByRole("button", { name: "Close Launch and Ask" }).click();
  await expect(page.locator(".cmp[data-leaving]")).toHaveCount(1);
  await expect(choices).toBeVisible();
  await launch.click();
  await expect(page.locator(".cmp:not([data-leaving])")).toBeVisible();
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await letGo(page);
  await toggle.click();
  await expect(choices).toBeVisible();
  await page.getByRole("button", { name: "Close Launch and Ask" }).click();
  await expect(page.locator(".cmp")).toBeHidden();
  await launch.click();
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
});

test("a finger still on a sheet's handle does not close the sheet reopened under it", async ({ page, isMobile }) => {
  test.skip(!isMobile, "the drawers are sheets on a phone");
  await open(page);
  const launch = page.locator('.top [data-composer="launch"]');
  const sheet = page.locator(".cmp:not([data-leaving])");
  await launch.click();
  await sheet.evaluate((el) => Promise.allSettled(el.getAnimations().map((a) => a.finished)));
  const rest = (await sheet.boundingBox())!.y;
  const grip = (await page.locator(".cmp-top").boundingBox())!;
  await page.mouse.move(180, grip.y + 5);
  await page.mouse.down();
  await page.mouse.move(180, grip.y + 45, { steps: 3 });
  await escape(page);
  await expect(launch).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(sheet).toBeVisible();
  await page.mouse.move(180, grip.y + 300, { steps: 3 });
  await page.mouse.up();
  await expect(page.locator("[data-leaving]")).toHaveCount(0);
  await expect.poll(async () => (await sheet.boundingBox())!.y).toBe(rest);
  await expect(page.getByRole("dialog")).toBeVisible();
});
