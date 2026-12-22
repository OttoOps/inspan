import { readFileSync } from "node:fs";
import { expect, type Locator, type Page, type Route } from "@playwright/test";

export function boardState(cards: unknown[] = []) {
  return {
    rev: 1,
    cards,
    tree: [],
    feed: [],
    asks: [],
    settled: { tickets: [], asks: [] },
    contexts: [],
    newIssues: [],
    dismissedIssues: [],
    flow: false,
    flowTriage: null,
    counts: { cards: cards.length, tickets: 0, running: 0, settled: 0, newIssues: 0 },
    flowMaxTickets: null,
    maxTicketsTotal: 4,
    maxActiveWork: 4,
    openTickets: 0,
    capacity: {
      slotsUsed: 0,
      slotsCap: 2,
      slotsFree: 2,
      activeWorkUsed: 0,
      activeWorkCap: 4,
      activeWorkFree: 4,
      activeRunningWorkers: 0,
      waitingPersonOpenTickets: 0,
      waitingPersonLaunchOffers: 0,
    },
    stallThresholdMins: 240,
    service: { undoSecs: 5 },
    routing: null,
  };
}

export function gateCards(count: number, blockers = 0) {
  return Array.from({ length: count }, (_, i) => ({
    repo: "acme/widgets",
    project: null,
    id: `c${i}`,
    kind: i < blockers ? "blocker" : "gate",
    label: `widgets#${i + 10}`,
    ticket: `thread-${i}`,
    link: null,
    text: `Merge #${i + 80} at d4db97c?\nChecks are green.`,
    handle: `m${i}`,
    options: ["merge", "hold"],
    at: "2026-12-01T10:00:00Z",
    atLocal: "2026-12-01 03:00",
    token: `tok-${i}`,
  }));
}

export async function serveBoard(page: Page, state: unknown, layouts = new FakeLayouts()): Promise<void> {
  await page.route("**/api/events", (route) =>
    route.fulfill({ status: 200, contentType: "text/event-stream", body: `event: state\ndata: ${JSON.stringify(state)}\n\n` }),
  );
  await page.route(/\/api\/state/, (route) => route.fulfill({ status: 200, json: state }));
  await page.route(/\/api\/(flow|usage-stats)/, (route) => route.fulfill({ status: 200, json: {} }));
  await page.route(/\/api\/models$/, (route) => route.fulfill({ status: 200, json: { instanceLabels: {} } }));
  await serveLayouts(page, layouts);
}

const SERVED = JSON.parse(readFileSync(new URL("../src/api/fixtures/board-layouts.json", import.meta.url), "utf8")) as {
  defaultPreset: string;
  buckets: SavedBucket[];
  presets: SavedPreset[];
};

export interface SavedBucket {
  bucket: string;
  active: string;
  defaultPreset?: string;
  layout: unknown;
  updatedAt: string | null;
}

export interface SavedPreset {
  id: string;
  name: string;
  builtin: boolean;
  bucket: string | null;
  layout: unknown;
  updatedAt: string | null;
}

export const PICKED_AT = "2026-12-03T10:00:00Z";
const CACHE_PREFIX = "inspan.layout.";

export class FakeLayouts {
  readonly buckets = new Map<string, SavedBucket>();
  readonly presets = new Map<string, SavedPreset>();
  readonly puts: { id: string; body: Record<string, unknown> }[] = [];

  constructor(readonly picked: string | null = "stacked-dispatch") {}

  private pick(): Partial<SavedBucket> {
    return this.picked ? { active: this.picked, updatedAt: PICKED_AT } : {};
  }

  firstPaint(): [string, string][] {
    return this.picked ? SERVED.buckets.map((b) => [CACHE_PREFIX + b.bucket, JSON.stringify({ preset: this.picked, layout: null })]) : [];
  }

  list() {
    return {
      version: 1,
      defaultPreset: SERVED.defaultPreset,
      maxBytes: 262144,
      buckets: SERVED.buckets.map((unset) => ({ ...unset, ...this.pick(), ...this.buckets.get(unset.bucket), defaultPreset: unset.defaultPreset })),
      presets: [...SERVED.presets, ...this.presets.values()],
      discarded: [],
    };
  }

  async handle(route: Route): Promise<void> {
    const req = route.request();
    const id = decodeURIComponent(new URL(req.url()).pathname.split("/").pop() ?? "");
    if (req.method() === "GET") return route.fulfill({ status: 200, json: this.list() });
    if (req.method() !== "PUT") return route.fulfill({ status: 405, json: { error: "method" } });
    const body = req.postDataJSON() as Record<string, unknown>;
    this.puts.push({ id, body });
    const at = "2026-12-03T10:00:00Z";
    if (["phone", "tablet", "desktop", "ultrawide"].includes(id)) {
      const defaultPreset = SERVED.buckets.find((b) => b.bucket === id)?.defaultPreset;
      const bucket = { bucket: id, active: String(body.preset), defaultPreset, layout: body.layout ?? null, updatedAt: at };
      this.buckets.set(id, bucket);
      return route.fulfill({ status: 200, json: { bucket } });
    }
    const name = String(body.name);
    const taken = [...SERVED.presets, ...this.presets.values()].find((p: SavedPreset) => p.id !== id && p.name.toLowerCase() === name.toLowerCase());
    if (taken) return route.fulfill({ status: 409, json: { error: `a layout preset named "${taken.name}" exists` } });
    const preset = { id, name, builtin: false, bucket: (body.bucket as string | null) ?? null, layout: body.layout, updatedAt: at };
    this.presets.set(id, preset);
    return route.fulfill({ status: 201, json: { preset } });
  }
}

export async function menuItem(page: Page, name: string | RegExp): Promise<Locator> {
  const menu = page.getByRole("menu", { name: "Menu" });
  if (!(await menu.isVisible())) await page.getByRole("button", { name: "Menu", exact: true }).click();
  await expect(menu).toBeVisible();
  const exact = typeof name === "string";
  return menu.getByRole("menuitem", { name, exact }).or(menu.getByRole("menuitemcheckbox", { name, exact }));
}

export async function fromMenu(page: Page, name: string | RegExp): Promise<void> {
  await (await menuItem(page, name)).click();
}

export async function pickLayout(page: Page, layout: "" | "dispatch" | "workspace"): Promise<void> {
  await fromMenu(page, "Settings");
  const dialog = page.getByRole("dialog", { name: "Settings" });
  const region = dialog.getByRole("region", { name: "This browser" });
  const tab = dialog.getByRole("tab", { name: "This browser" });
  const section = dialog.getByRole("button", { name: /^Appearance & layout/ });
  await expect(region.or(tab).or(section).first()).toBeVisible();
  if (await tab.isVisible()) await tab.click();
  else if (await section.isVisible()) await section.click();
  await dialog.getByRole("combobox", { name: "Layout" }).selectOption(layout);
  await dialog.getByRole("button", { name: "Close" }).click();
  await expect(dialog).toBeHidden();
}

export async function serveLayouts(page: Page, layouts = new FakeLayouts()): Promise<FakeLayouts> {
  const cached = layouts.firstPaint();
  if (cached.length) {
    await page.addInitScript((pairs: [string, string][]) => {
      try {
        for (const [key, value] of pairs) if (localStorage.getItem(key) === null) localStorage.setItem(key, value);
      } catch {
        return;
      }
    }, cached);
  }
  await page.route(/\/api\/board\/layouts/, (route) => layouts.handle(route));
  return layouts;
}

export async function pinFonts(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const pin = () => {
      document.documentElement.style.setProperty("--sans", 'Arial, "Liberation Sans", sans-serif');
      document.documentElement.style.setProperty("--mono", '"Courier New", "Liberation Mono", monospace');
    };
    if (document.documentElement) return pin();
    new MutationObserver((_, seen) => {
      if (!document.documentElement) return;
      seen.disconnect();
      pin();
    }).observe(document, { childList: true });
  });
}

export async function watchCsp(page: Page): Promise<() => Promise<string[]>> {
  const console: string[] = [];
  page.on("console", (m) => {
    if (/Content Security Policy/i.test(m.text())) console.push(m.text());
  });
  await page.addInitScript(() => {
    const seen: string[] = [];
    Object.assign(window, { __cspViolations: seen });
    document.addEventListener("securitypolicyviolation", (e) => seen.push(`${e.violatedDirective} ${e.blockedURI}`));
  });
  return async () => [
    ...console,
    ...(await page.evaluate(() => (window as unknown as { __cspViolations: string[] }).__cspViolations)),
  ];
}

export async function holdStream(page: Page, state: unknown): Promise<void> {
  await page.addInitScript((data: string) => {
    class HeldEventSource extends EventTarget {
      onerror: ((event: Event) => void) | null = null;
      readyState = 1;
      constructor(readonly url: string) {
        super();
        setTimeout(() => this.dispatchEvent(new MessageEvent("state", { data })), 0);
      }
      close(): void {
        this.readyState = 2;
      }
    }
    Object.assign(window, { EventSource: HeldEventSource });
  }, JSON.stringify(state));
}

export async function liveStream(page: Page, state: unknown): Promise<(next: unknown) => Promise<void>> {
  await page.addInitScript((data: string) => {
    class LiveEventSource extends EventTarget {
      onerror: ((event: Event) => void) | null = null;
      readyState = 1;
      constructor(readonly url: string) {
        super();
        const w = window as unknown as { __streams?: LiveEventSource[] };
        (w.__streams ??= []).push(this);
        setTimeout(() => this.dispatchEvent(new MessageEvent("state", { data })), 0);
      }
      close(): void {
        this.readyState = 2;
      }
    }
    Object.assign(window, { EventSource: LiveEventSource });
  }, JSON.stringify(state));
  return (next) =>
    page.evaluate((data: string) => {
      const streams = (window as unknown as { __streams?: EventTarget[] }).__streams ?? [];
      streams[streams.length - 1]?.dispatchEvent(new MessageEvent("state", { data }));
    }, JSON.stringify(next));
}

export const pane = (page: Page, id: string) => page.locator(`[data-pane="${id}"]`);

export async function sectionSheet(page: Page): Promise<Locator> {
  const sheet = page.getByRole("dialog", { name: "Dispatch", exact: true });
  if (!(await sheet.isVisible())) {
    const dispatch = page.locator("#vtab-dispatch");
    if ((await dispatch.getAttribute("aria-selected")) !== "true") await dispatch.click();
    await expect(dispatch).toHaveAttribute("aria-haspopup", "dialog");
    await dispatch.click();
  }
  await expect(sheet).toBeVisible();
  return sheet;
}

export async function phoneSection(page: Page, name: string | RegExp): Promise<void> {
  const sheet = await sectionSheet(page);
  await sheet.getByRole("tab", { name }).click();
  await expect(sheet).toBeHidden();
}

export async function showEveryDecision(page: Page): Promise<void> {
  const all = pane(page, "needs").getByRole("button", { name: /^Show all \d+$/ });
  if (await all.isVisible()) await all.click();
}

export async function openFilters(page: Page): Promise<void> {
  const toggle = page.getByRole("button", { name: /^Search and filters/ });
  if (await page.getByRole("searchbox", { name: "Search the board" }).isVisible()) return;
  if ((await toggle.isVisible()) && (await toggle.getAttribute("aria-expanded")) !== "true") await toggle.click();
}

export async function searchBox(page: Page): Promise<Locator> {
  await openFilters(page);
  return page.getByRole("searchbox", { name: "Search the board" });
}

export async function searchFor(page: Page, text: string): Promise<void> {
  await (await searchBox(page)).fill(text);
  const sheet = page.getByRole("dialog", { name: "Search and filters" });
  if (!(await sheet.isVisible())) return;
  await sheet.getByRole("button", { name: "Done" }).click();
  await expect(sheet).toBeHidden();
}

export async function slot(page: Page, id: string, width: number) {
  await pane(page, id).evaluate((el, w) => {
    (el as HTMLElement).style.width = `${w}px`;
  }, width);
}

export async function contrast(l: Locator): Promise<number> {
  return l.evaluate((el) => {
    const parse = (c: string): number[] => {
      const srgb = /color\(srgb ([\d.e-]+) ([\d.e-]+) ([\d.e-]+)(?: \/ ([\d.]+))?\)/.exec(c);
      if (srgb) return [Number(srgb[1]) * 255, Number(srgb[2]) * 255, Number(srgb[3]) * 255, srgb[4] === undefined ? 1 : Number(srgb[4])];
      const oklab = /oklab\(([\d.e-]+) ([\d.e-]+) ([\d.e-]+)(?: \/ ([\d.e-]+))?\)/.exec(c);
      if (oklab) {
        const [L, a, b] = [Number(oklab[1]), Number(oklab[2]), Number(oklab[3])];
        const [l, m, s] = [L + 0.3963377774 * a + 0.2158037573 * b, L - 0.1055613458 * a - 0.0638541728 * b, L - 0.0894841775 * a - 1.291485548 * b].map((v) => v ** 3);
        const linear = [4.0767416621 * l! - 3.3077115913 * m! + 0.2309699292 * s!, -1.2684380046 * l! + 2.6097574011 * m! - 0.3413193965 * s!, -0.0041960863 * l! - 0.7034186147 * m! + 1.707614701 * s!];
        const [r = 0, g = 0, bl = 0] = linear.map((v) => Math.min(1, Math.max(0, v))).map((v) => (v <= 0.0031308 ? v * 12.92 : 1.055 * v ** (1 / 2.4) - 0.055) * 255);
        return [r, g, bl, oklab[4] === undefined ? 1 : Number(oklab[4])];
      }
      const rgb = /rgba?\(([\d.]+),? ([\d.]+),? ([\d.]+)(?:,? \/? ?([\d.]+))?\)/.exec(c);
      if (!rgb) throw new Error(`unparsed color ${c}`);
      return [Number(rgb[1]), Number(rgb[2]), Number(rgb[3]), rgb[4] === undefined ? 1 : Number(rgb[4])];
    };
    const layers: number[][] = [];
    for (let n: Element | null = el; n; n = n.parentElement) {
      const bg = parse(getComputedStyle(n).backgroundColor);
      if ((bg[3] ?? 0) > 0) layers.push(bg);
      if ((bg[3] ?? 0) >= 1) break;
    }
    let under = [255, 255, 255];
    for (const [r = 0, g = 0, b = 0, a = 1] of layers.reverse()) under = [r * a + under[0]! * (1 - a), g * a + under[1]! * (1 - a), b * a + under[2]! * (1 - a)];
    const [fr = 0, fg = 0, fb = 0, fa = 1] = parse(getComputedStyle(el).color);
    const fore = [fr * fa + under[0]! * (1 - fa), fg * fa + under[1]! * (1 - fa), fb * fa + under[2]! * (1 - fa)];
    const lum = (c: number[]) =>
      c.map((v) => v / 255).map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)).reduce((s, v, i) => s + v * [0.2126, 0.7152, 0.0722][i]!, 0);
    const [hi, lo] = [lum(fore), lum(under)].sort((a, b) => b - a);
    return (hi! + 0.05) / (lo! + 0.05);
  });
}

export async function visibleWords(root: Locator) {
  return root.evaluate(container => {
    const words: string[] = [];
    const walker = document.createTreeWalker(container, NodeFilter.SHOW_TEXT);
    const range = document.createRange();
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      const el = node.parentElement!;
      if (!el.checkVisibility({ opacityProperty: true, visibilityProperty: true }) || el.closest("script,style,svg")) continue;
      for (const word of (node.textContent ?? "").matchAll(/\S+/g)) {
        range.setStart(node, word.index);
        range.setEnd(node, word.index + word[0].length);
        const r = range.getBoundingClientRect();
        if (!r.width || r.height < 8 || r.left < -1 || r.top < -1 || r.right > innerWidth + 1 || r.bottom > innerHeight + 1) continue;
        let clipped = false;
        for (let a: HTMLElement | null = el; a; a = a.parentElement) {
          const style = getComputedStyle(a);
          const bounds = a.getBoundingClientRect();
          if (style.display !== "contents" && (
            style.clipPath !== "none" || (style.overflowX !== "visible" && (r.left < bounds.left - 1 || r.right > bounds.right + 1)) ||
            (style.overflowY !== "visible" && (r.top < bounds.top - 1 || r.bottom > bounds.bottom + 1))
          )) clipped = true;
        }
        if (clipped) continue;
        const y = (r.top + r.bottom) / 2;
        if ([r.left + r.width * 0.25, r.left + r.width * 0.75].every(x => {
          const hit = document.elementFromPoint(x, y);
          return hit && (el.contains(hit) || (getComputedStyle(el).pointerEvents === "none" && hit.contains(el)));
        })) words.push(word[0]);
      }
    }
    return words.join(" ").replace(/\s*\/\s*/g, "/").toLowerCase();
  });
}

export async function shown(l: Locator): Promise<boolean> {
  return l.evaluate((el) => getComputedStyle(el).display !== "none");
}

export async function fits(page: Page, id: string) {
  const p = await pane(page, id).boundingBox();
  const inner = await pane(page, id).locator(".pane-body").evaluate((el) => el.scrollWidth <= el.clientWidth + 1);
  expect(p).not.toBeNull();
  expect(inner).toBe(true);
}

export async function blurWindow(page: Page): Promise<void> {
  await page.evaluate(() => {
    Object.defineProperty(document, "hasFocus", { configurable: true, value: () => false });
    window.dispatchEvent(new Event("blur"));
  });
}
