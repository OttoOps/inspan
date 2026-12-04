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
  await expect(page.getByText("All clear. Nothing is waiting on you.")).toBeVisible();
  await expect(page.getByRole("link", { name: /execution slots used/ })).toContainText("0/4 active");
  if (isMobile) await expect(page.getByRole("tab", { name: /PRs in progress/ })).toBeVisible();
  else await expect(page.getByRole("heading", { name: "PRs in progress" })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  expect(external).toEqual([]);
  expect(await violations()).toEqual([]);
});
