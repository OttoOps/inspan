import { expect, test } from "@playwright/test";

const demo = new URL("../../docs/design/glance-prototype.html", import.meta.url);

test.beforeEach(async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce", colorScheme: "dark" });
  await page.route(/^https?:/, (route) => route.abort());
  await page.goto(demo.href);
});

test("project, decision, draft and undo stay local to the preview", async ({ page }) => {
  const requests: string[] = [];
  page.on("request", (r) => requests.push(r.url()));
  const dialog = page.getByRole("dialog");
  const decision = page.getByRole("button", { name: /Ship the new onboarding flow/ });
  await page.getByRole("button", { name: /Search 3\/8/ }).click();
  await expect(dialog).toContainText("Test index is at capacity");
  await dialog.getByRole("button", { name: "Review 1 decision" }).click();
  await expect(dialog).toContainText("Double the test index size?");
  await expect(dialog).not.toContainText("Ship the new onboarding flow?");
  await page.goBack();
  await expect(dialog).toBeHidden();
  await decision.click();
  await dialog.locator("summary").first().click();
  const reply = page.getByRole("textbox", { name: /Ship the new/ });
  await reply.fill("Wait until Monday <draft>");
  await page.keyboard.press("Escape");
  await expect(decision).toBeFocused();
  await decision.click();
  await expect(reply).toHaveValue("Wait until Monday <draft>");
  await dialog.getByRole("button", { name: "Send demo reply" }).click();
  await expect(page.getByRole("status")).toContainText("Mobile launch · Replied");
  await expect(page.getByRole("button", { name: /1 decision.*Double/ })).toBeVisible();
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(decision).toBeFocused();
  await decision.click();
  await expect(reply).toHaveValue("Wait until Monday <draft>");
  await dialog.getByRole("button", { name: "Hold" }).first().click();
  await expect(page.getByRole("status")).toContainText("Mobile launch · Hold");
  expect(requests).toEqual([]);
});

test("the last hour supports two-minute selection and an exact event list", async ({ page, isMobile }) => {
  const chart = page.getByRole("button", { name: /Explore the last hour/ });
  await chart.focus();
  await page.keyboard.press("End");
  await expect(chart).toContainText("1 merged · 0 started");
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("Restore sign-in after onboarding");
  await dialog.getByRole("button", { name: "See the full hour" }).click();
  await expect(dialog.locator(".event")).toHaveCount(18);
  await dialog.getByRole("button", { name: "Close" }).click();
  await expect(chart).toBeFocused();
  const box = (await chart.boundingBox())!;
  const position = { x: (box.width * 25.5) / 30, y: 28 };
  if (isMobile) await chart.tap({ position });
  else await chart.click({ position });
  await expect(dialog).toContainText("Reduce first launch time");
  await expect(dialog).toContainText("Test the welcome tour");
  await expect(dialog.locator(".event")).toHaveCount(2);
});

test("scenarios distinguish blocked work, quiet and unavailable history", async ({ page }) => {
  const select = page.getByRole("combobox", { name: "Demo scenario" });
  await select.selectOption({ label: "Waiting on you" });
  await expect(page.locator("#decisions")).toContainText("4 decisions");
  await select.selectOption({ label: "Blocked" });
  await expect(page.locator("#decisions")).toContainText("Test bank unavailable");
  await select.selectOption({ label: "Quiet hour" });
  await expect(page.locator("#activity")).toContainText("No recorded changes");
  await select.selectOption({ label: "Missing history" });
  await expect(page.locator("#activity")).toContainText("History unavailable");
  await expect(page.locator("#activity")).not.toContainText("No recorded changes");
});

test("ring geometry is independent of motion preferences", async ({ page }) => {
  const ringPositions = () =>
    page.locator(".orbit").evaluateAll((groups) =>
      groups.map((group) => {
        const arc = group.querySelector<SVGCircleElement>(".amount")!;
        const tip = group.querySelector<SVGCircleElement>(".point")!;
        const fraction = parseFloat(arc.getAttribute("stroke-dasharray")!) / 100;
        const end = arc.getPointAtLength(arc.getTotalLength() * fraction).matrixTransform(arc.getCTM()!);
        const marker = new DOMPoint(tip.cx.baseVal.value, tip.cy.baseVal.value).matrixTransform(tip.getCTM()!);
        return Math.hypot(marker.x - end.x, marker.y - end.y);
      }),
    );
  const still = await ringPositions();
  expect(still).toHaveLength(3);
  expect(Math.max(...still)).toBeLessThan(1);
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.evaluate(() => Promise.all(document.getAnimations().map((a) => a.finished)));
  expect(await ringPositions()).toEqual(still);
});

test("large text reflows on the smallest phone", async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 568 });
  await page.evaluate(() => {
    document.documentElement.style.fontSize = "200%";
  });
  for (const label of ["Release day", "Waiting on you", "Missing history"]) {
    await page.getByRole("combobox", { name: "Demo scenario" }).selectOption({ label });
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(320);
    await page.locator(".decision").click();
    expect(await page.getByRole("dialog").evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
    await page.keyboard.press("Escape");
  }
});
