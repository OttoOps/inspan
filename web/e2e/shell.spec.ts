import { expect, test } from "@playwright/test";
import { boardState, serveBoard, watchCsp } from "./board";

test("renders the shell from the event stream with no external requests", async ({ page, isMobile }) => {
  const external: string[] = [];
  page.on("request", (req) => {
    if (!req.url().startsWith("http://127.0.0.1")) external.push(req.url());
  });
  const violations = await watchCsp(page);
  await serveBoard(page, boardState());
  await page.goto("./");
  await expect(page.getByText(/Ready for work|Decisions unconfirmed/)).toBeVisible();
  await expect(page.getByRole("button", { name: /^Capacity:/ })).toContainText("0 issues in progress · room for 2");
  if (isMobile) {
    await page.locator("#vtab-dispatch").click();
    await expect(page.getByRole("tablist", { name: "Board sections" }).getByRole("tab", { name: /PRs in progress/ })).toBeVisible();
  } else await expect(page.getByRole("heading", { name: "PRs in progress" })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  expect(external).toEqual([]);
  expect(await violations()).toEqual([]);
});
