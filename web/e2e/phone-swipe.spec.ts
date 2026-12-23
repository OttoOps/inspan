import { expect, test, type Page } from "@playwright/test";
import { finger, recordVibrations } from "./touch";
import { boardState, gateCards, holdStream, serveBoard, watchCsp } from "./board";

async function open(page: Page, state: object = boardState(gateCards(1))) {
  await serveBoard(page, state);
  await holdStream(page, state);
  await page.goto("./");
  await expect(page.locator("#vtab-dispatch")).toHaveAttribute("aria-selected", "true");
  await expect(page.locator(".phone")).toBeVisible();
}

test.skip(({ isMobile }) => !isMobile, "the phone board uses touch paging");

test("slides the two views under a finger and selects Triage only on release", async ({ page }) => {
  const violations = await watchCsp(page);
  await open(page);
  const touch = await finger(page);
  const bar = page.locator("nav.phone-bar");
  const before = await bar.boundingBox();
  await touch.down(242, 495);
  await touch.move(208, 495);
  await touch.move(104, 495);
  const left = (selector: string) => page.locator(selector).evaluate(el => Math.round(el.getBoundingClientRect().left));
  await expect.poll(() => left(".phone")).toBe(-138);
  await expect.poll(() => left(".solo")).toBe(252);
  await expect(page.locator("#vtab-dispatch")).toHaveAttribute("aria-selected", "true");
  expect(await bar.boundingBox()).toEqual(before);
  await touch.up();
  await expect(page.locator("#vtab-issues")).toHaveAttribute("aria-selected", "true");
  await expect(page).toHaveURL(/#issues$/);
  await expect.poll(() => left(".solo")).toBe(0);
  await expect(page.locator(".phone")).toHaveCount(0);
  expect(await violations()).toEqual([]);
});

test("a retreat, a cancelled touch and either back edge leave Dispatch in place", async ({ page }) => {
  await open(page);
  const touch = await finger(page);
  const home = async () => {
    await expect(page.locator("#vtab-dispatch")).toHaveAttribute("aria-selected", "true");
    await expect(page.locator(".phone-view")).toHaveCount(1);
    await expect.poll(() => page.locator(".phone").evaluate(el => el.getBoundingClientRect().left)).toBe(0);
  };
  await touch.down(256, 495);
  await touch.move(200, 495);
  await touch.move(114, 495);
  await expect(page.locator(".phone-view[inert]")).toHaveCount(1);
  await touch.move(230, 495);
  await touch.up();
  await home();
  await touch.down(256, 495);
  await touch.move(110, 495);
  await expect(page.locator(".phone-view[inert]")).toHaveCount(1);
  await touch.cancel();
  await home();
  for (const [from, to] of [[380, 112], [8, 244], [120, 330]] as const) {
    await touch.down(from, 495);
    await touch.move(to, 495);
    await touch.up();
    await home();
  }
});

test("reduced motion keeps both tap and drag navigation without sliding", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await open(page);
  const touch = await finger(page);
  await touch.down(282, 495);
  await touch.move(226, 492);
  await touch.move(91, 492);
  await expect(page.locator(".phone-view")).toHaveCount(1);
  expect((await page.locator(".phone").boundingBox())?.x).toBe(0);
  await touch.up();
  await expect(page.locator("#vtab-issues")).toHaveAttribute("aria-selected", "true");
  await page.locator("#vtab-queue").tap();
  await expect(page.locator("#vtab-queue")).toHaveAttribute("aria-selected", "true");
  expect(await page.locator(".phone-track").evaluate(el => el.getAnimations().length)).toBe(0);
});

for (const [name, button] of [["Dispatch", "#vtab-dispatch"], ["Search and filters", ".phone-search"]] as const) {
  test(name + " handle supports a tap and a pull, with no accidental close on a short drag", async ({ page }) => {
    await open(page);
    const touch = await finger(page);
    const sheet = page.getByRole("dialog", { name });
    const show = async () => {
      await page.locator(button).tap();
      await expect(sheet).toBeVisible();
      await sheet.evaluate(el => Promise.allSettled(el.getAnimations().map(a => a.finished)));
      return (await sheet.locator(".phone-grip").boundingBox())!.y + 8;
    };
    const y = await show();
    await touch.down(194, y);
    await touch.move(194, y + 42);
    await touch.move(194, y + 3);
    await touch.up();
    await expect(sheet).toBeVisible();
    await page.touchscreen.tap(195, y);
    await expect(sheet).toBeHidden();
    const again = await show();
    await touch.down(195, again);
    await touch.move(195, again + 32);
    await touch.move(195, again + 128);
    await expect(sheet).toHaveAttribute("data-dragging");
    await touch.up();
    await expect(sheet).toBeHidden();
    await expect(page.locator("#vtab-dispatch")).toHaveAttribute("aria-selected", "true");
  });
}

test("drawer feedback follows the close threshold and only ticks once for a tap or pull", async ({ page }) => {
  const pulses = await recordVibrations(page, true);
  await open(page);
  const touch = await finger(page);
  const sheet = page.getByRole("dialog", { name: "Dispatch" });
  const show = async () => {
    await page.locator("#vtab-dispatch").tap();
    await expect(sheet).toBeVisible();
    await sheet.evaluate(el => Promise.allSettled(el.getAnimations().map(a => a.finished)));
    return (await sheet.locator(".phone-grip").boundingBox())!.y + 8;
  };
  const y = await show();
  await touch.down(195, y);
  await touch.move(195, y + 40);
  expect(await pulses()).toEqual([]);
  await touch.move(195, y + 115);
  await touch.move(195, y + 132);
  expect(await pulses()).toEqual([16]);
  await page.waitForTimeout(110);
  await touch.move(195, y + 12);
  await touch.up();
  await expect(sheet).toBeVisible();
  expect(await pulses()).toEqual([16, 8]);
  await page.touchscreen.tap(195, y);
  await expect(sheet).toBeHidden();
  expect(await pulses()).toEqual([16, 8, 10]);
  const again = await show();
  await touch.down(195, again);
  await touch.move(195, again + 128);
  await touch.up();
  await expect(sheet).toBeHidden();
  expect(await pulses()).toEqual([16, 8, 10, 16]);
});

test("a vertical drag scrolls and the Dispatch preview restores that position", async ({ page }) => {
  const pulses = await recordVibrations(page, true);
  await open(page, boardState(gateCards(12)));
  const body = page.locator("#phone-panel-needs .pane-body");
  await body.getByRole("button", { name: "Show all 12" }).tap();
  await expect.poll(() => body.evaluate(el => el.scrollHeight - el.clientHeight)).toBeGreaterThan(300);
  const touch = await finger(page);
  const scroll = () => body.evaluate(el => el.scrollTop);
  await touch.down(192, 525);
  await touch.move(185, 445);
  await touch.move(176, 330);
  await expect.poll(scroll).toBeGreaterThan(60);
  await page.waitForTimeout(180);
  await touch.up();
  await expect(page.locator("#vtab-dispatch")).toHaveAttribute("aria-selected", "true");
  expect(await pulses()).toEqual([]);
  const before = await scroll();
  await page.locator("#vtab-issues").click();
  await expect(body).toHaveCount(0);
  await touch.down(101, 500);
  await touch.move(145, 501);
  await touch.move(234, 501);
  await expect.poll(scroll).toBe(before);
  await touch.up();
  await expect(page.locator("#vtab-dispatch")).toHaveAttribute("aria-selected", "true");
  await expect(page.locator(".phone-view")).toHaveCount(1);
  expect(await scroll()).toBe(before);
});

test("the phone menu explains gestures and Undo alongside keyboard shortcuts", async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 640 });
  await open(page);
  await page.getByRole("button", { name: "Menu", exact: true }).tap();
  const help = page.getByRole("menuitem", { name: "Keyboard shortcuts" });
  await expect(help).toContainText("Touch gestures");
  await help.tap();
  const guide = page.getByRole("region", { name: "Touch gestures" });
  await expect(guide).toContainText("two fingers");
  await expect(guide).toContainText("halfway");
  await expect(guide).toContainText("Undo");
  await expect(guide).toBeInViewport({ ratio: 1 });
  await page.getByRole("dialog", { name: "Keyboard shortcuts" }).evaluate((el) => el.style.setProperty("--fs-text", "16px"));
  await expect(guide).toBeInViewport({ ratio: 1 });
});

test("haptics are optional, remembered here, and sampled when enabled", async ({ page }) => {
  const pulses = await recordVibrations(page);
  await open(page);
  const show = async () => {
    await page.getByRole("button", { name: "Menu", exact: true }).tap();
    const help = page.getByRole("menuitem", { name: "Keyboard shortcuts" });
    await expect(help).toContainText("Touch gestures and haptics");
    await help.tap();
    return page.getByRole("checkbox", { name: "Haptic feedback" });
  };
  const toggle = await show();
  await expect(toggle).not.toBeChecked();
  expect(await pulses()).toEqual([]);
  await toggle.tap();
  await expect(toggle).toBeChecked();
  expect(await pulses()).toEqual([16]);
  await page.reload();
  await expect(await show()).toBeChecked();
  await toggle.tap();
  await expect(toggle).not.toBeChecked();
  expect(await pulses()).toEqual([]);
});

test("a cancelled page is quiet and a completed page gets one selection tick", async ({ page }) => {
  const pulses = await recordVibrations(page, true);
  await open(page);
  const touch = await finger(page);
  await page.locator(".tele").tap({ position: { x: 4, y: 4 } });
  await touch.startSwipe(275, 190, 490);
  await touch.move(132, 490);
  await touch.move(262, 490);
  await touch.up();
  await expect(page.locator(".phone-view")).toHaveCount(1);
  expect(await pulses()).toEqual([]);
  await touch.startSwipe(275, 185, 490);
  await touch.move(102, 490);
  await touch.up();
  await expect(page.locator("#vtab-issues")).toHaveAttribute("aria-selected", "true");
  expect(await pulses()).toEqual([10]);
});

test("an unsupported browser keeps the swipe and omits the switch", async ({ page }) => {
  await page.addInitScript(() => Object.defineProperty(navigator, "vibrate", { value: undefined }));
  await open(page);
  const touch = await finger(page);
  await touch.startSwipe(280, 165, 500);
  await touch.up();
  await expect(page.locator("#vtab-issues")).toHaveAttribute("aria-selected", "true");
  await page.getByRole("button", { name: "Menu", exact: true }).tap();
  await page.getByRole("menuitem", { name: "Keyboard shortcuts" }).tap();
  await expect(page.getByRole("region", { name: "Touch gestures" })).toBeVisible();
  await expect(page.getByRole("checkbox", { name: "Haptic feedback" })).toHaveCount(0);
});
