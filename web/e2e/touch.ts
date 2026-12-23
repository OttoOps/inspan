import type { Locator, Page } from "@playwright/test";

export async function recordVibrations(page: Page, enabled = false, reject = false) {
  await page.addInitScript(({ enabled, reject }) => {
    if (enabled) localStorage.setItem("t3board.haptics", "on");
    const pulses: (number | number[])[] = [];
    Object.assign(window, { pulses });
    Object.defineProperty(navigator, "vibrate", {
      value: (ms: number | number[]) => {
        pulses.push(ms);
        if (reject) throw new DOMException("Blocked", "NotAllowedError");
        return true;
      },
    });
  }, { enabled, reject });
  return () => page.evaluate(() => (window as unknown as { pulses: (number | number[])[] }).pulses);
}

export async function longPress(page: Page, target: Locator, ms = 800): Promise<void> {
  await target.scrollIntoViewIfNeeded();
  const box = await target.boundingBox();
  if (!box) throw new Error("long press target has no box");
  const x = box.x + Math.min(box.width / 2, 20);
  const y = box.y + box.height / 2;
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
  await page.waitForTimeout(ms);
  await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  await cdp.detach();
}

export async function finger(page: Page) {
  const session = await page.context().newCDPSession(page);
  const touch = (type: "touchStart" | "touchMove" | "touchEnd" | "touchCancel", x?: number, y?: number, second?: { x: number; y: number }) =>
    session.send("Input.dispatchTouchEvent", { type, touchPoints: x === undefined || y === undefined ? [] : [{ x, y, id: 1 }, ...(second ? [{ ...second, id: 2 }] : [])] });
  return {
    startSwipe: (from: number, to: number, y: number) => Promise.all([touch("touchStart", from, y), touch("touchMove", to, y)]),
    down: (x: number, y: number, second?: { x: number; y: number }) => touch("touchStart", x, y, second),
    move: (x: number, y: number, second?: { x: number; y: number }) => touch("touchMove", x, y, second),
    up: () => touch("touchEnd"),
    cancel: () => touch("touchCancel"),
  };
}
