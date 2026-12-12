import { expect, test, type Page } from "@playwright/test";
import { boardState, contrast, serveBoard, watchCsp } from "./board";

const SILENCE_MS = 55000;
const BOARD = {
  ...boardState(),
  routing: {
    mode: "pool",
    pool: "claude",
    strategy: "weighted",
    shareBasis: "picks",
    picks: 1,
    window: "24h",
    error: null,
    runningError: null,
    members: [{ instanceId: "claude-a", status: "ready", share: 1, reason: "", running: 0 }],
  },
};
const KEEPALIVE_MS = 25000;

interface StreamWindow {
  __speak: boolean;
  __streams: EventTarget[];
  __page: string;
}

async function silentStream(page: Page, state: unknown): Promise<void> {
  await page.addInitScript((data: string) => {
    const w = window as unknown as StreamWindow;
    w.__speak = true;
    w.__streams = [];
    class QuietEventSource extends EventTarget {
      onerror: ((event: Event) => void) | null = null;
      readyState = 1;
      constructor(readonly url: string) {
        super();
        w.__streams.push(this);
        if (w.__speak) setTimeout(() => this.dispatchEvent(new MessageEvent("state", { data })), 0);
      }
      close(): void {
        this.readyState = 2;
      }
    }
    Object.assign(window, { EventSource: QuietEventSource });
  }, JSON.stringify(state));
}

const speak = (page: Page, on: boolean) => page.evaluate((v) => ((window as unknown as StreamWindow).__speak = v), on);
const ping = (page: Page) =>
  page.evaluate(() => {
    const streams = (window as unknown as StreamWindow).__streams;
    streams[streams.length - 1]?.dispatchEvent(new MessageEvent("ping", { data: "ping" }));
  });
const status = (page: Page) => page.locator(".conn-short");

function hexToRgb(hex: string): string {
  const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
  return `rgb(${r}, ${g}, ${b})`;
}

function opensOn(page: Page, target: "window" | "document", type: string): Promise<number> {
  return page.evaluate(
    ([on, name]) => {
      const streams = (window as unknown as StreamWindow).__streams;
      const before = streams.length;
      (on === "window" ? window : document).dispatchEvent(new Event(name));
      return streams.length - before;
    },
    [target, type] as const,
  );
}

async function openLive(page: Page): Promise<void> {
  await page.clock.install();
  await silentStream(page, BOARD);
  await serveBoard(page, BOARD);
  await page.goto("./");
  await expect(status(page)).toHaveText("Live");
  await page.evaluate(() => ((window as unknown as StreamWindow).__page = "same"));
}

test("goes offline when an open stream falls silent, and reconnects when the network returns", async ({ page, isMobile }) => {
  const violations = await watchCsp(page);
  await openLive(page);
  const grey = await page.evaluate(() => getComputedStyle(document.body).getPropertyValue("--fg-3").trim()).then(hexToRgb);
  const routeDot = () => page.locator(".route-btn .rdot").evaluate((el) => getComputedStyle(el).backgroundColor);
  expect(await routeDot()).not.toBe(grey);
  await speak(page, false);
  await page.clock.runFor(SILENCE_MS - 1000);
  await expect(status(page)).toHaveText("Live");
  await page.clock.runFor(1000);
  await expect(status(page)).toHaveText("Offline, reconnecting");
  await expect(page.locator(".conn")).toHaveAttribute("title", /^Disconnected\. Reconnecting; showing data from \d{1,2}:\d{2}\.$/);
  await expect(page.locator(".conn-facts")).toBeVisible({ visible: !isMobile });
  await expect(page.locator(".conn-facts")).toHaveText(/^Data from \d{1,2}:\d{2}$/);
  await expect(page.locator(".app")).toHaveAttribute("data-offline", "");
  expect(await page.locator(".pane").first().evaluate((el) => getComputedStyle(el).borderTopStyle)).toBe("dashed");
  const dot = (sel: string) => page.locator(sel).evaluate((el) => getComputedStyle(el).backgroundColor);
  expect(await dot(".t-slots .dot")).toBe(grey);
  expect(await routeDot()).toBe(grey);
  expect(await dot(".conn .dot")).not.toBe(await dot(".t-slots .dot"));
  for (const t of [page.locator(".conn-facts"), page.locator(".t-slots .num"), page.locator(".stale")]) expect(await contrast(t)).toBeGreaterThanOrEqual(4.5);

  await page.clock.runFor(5000);
  await expect(status(page)).toHaveText("Offline, reconnecting");
  await speak(page, true);
  expect(await opensOn(page, "window", "online")).toBe(1);
  await expect(status(page)).toHaveText("Live");
  await expect(page.locator(".app")).not.toHaveAttribute("data-offline");
  expect(await page.evaluate(() => (window as unknown as StreamWindow).__page)).toBe("same");
  expect(await violations()).toEqual([]);
});

test("reconnects at once when the tab becomes visible again", async ({ page }) => {
  await openLive(page);
  await speak(page, false);
  await page.clock.runFor(SILENCE_MS);
  await expect(status(page)).toHaveText("Offline, reconnecting");
  await speak(page, true);
  expect(await opensOn(page, "document", "visibilitychange")).toBe(1);
  await expect(status(page)).toHaveText("Live");
  expect(await page.evaluate(() => (window as unknown as StreamWindow).__page)).toBe("same");
});

test("stays live while the server keeps pinging", async ({ page }) => {
  await openLive(page);
  await speak(page, false);
  for (let i = 0; i < 5; i++) {
    await page.clock.runFor(KEEPALIVE_MS);
    await ping(page);
  }
  await expect(status(page)).toHaveText("Live");
  await expect(page.locator(".app")).not.toHaveAttribute("data-offline");
});

test("goes offline at once when the browser loses the network", async ({ page }) => {
  await openLive(page);
  await speak(page, false);
  await page.evaluate(() => window.dispatchEvent(new Event("offline")));
  await expect(status(page)).toHaveText("Offline, reconnecting");
});
