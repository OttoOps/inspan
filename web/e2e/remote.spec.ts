import { readFileSync } from "node:fs";
import { expect, test, type Page } from "@playwright/test";
import { boardState, fromMenu, serveBoard, watchCsp } from "./board";
import { E2E_REMOTE_HOST } from "./hosts";
import { FakeThemes } from "./themes";

const port = Number(process.env.E2E_PORT ?? 4174);
const ORIGIN = `http://${E2E_REMOTE_HOST}:${port}`;
const REMOTE = `${ORIGIN}/`;
const PAIR_PAGE = readFileSync(new URL("../../src/pair.html", import.meta.url), "utf8");

async function servePairing(page: Page) {
  const redeemed: string[] = [];
  await page.route(/\/pair(\?.*)?$/, (route) => route.fulfill({ status: 200, contentType: "text/html", body: PAIR_PAGE }));
  await page.route(/\/api\/pair$/, async (route) => {
    redeemed.push((route.request().postDataJSON() as { token: string }).token);
    await page.unroute(REFUSED);
    await serveBoard(page, boardState());
    return route.fulfill({ status: 200, json: { ok: true } });
  });
  return redeemed;
}

test.use({ launchOptions: { args: [`--host-resolver-rules=MAP ${E2E_REMOTE_HOST} 127.0.0.1`] } });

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

const REFUSED = /\/api\/(state|events)/;

async function refuse(page: Page, status: number, body: unknown) {
  await page.route(REFUSED, (route) => route.fulfill({ status, json: body }));
}

test("sends an unpaired device to pairing", async ({ page }) => {
  await refuse(page, 401, { error: "pairing session required", auth: { kind: "pairing", reason: "missing", pairingUrl: "/pair" } });
  await page.goto(REMOTE);
  await expect(page.getByRole("heading", { level: 1, name: "Sign in to the Inspan board" })).toBeFocused();
  await expect(page.locator(".auth-desc")).toHaveText("This browser needs a remote pairing session to open the board.");
  await expect(page.getByText("inspan board pair", { exact: true })).toBeVisible();
  await expect(page.getByRole("link", { name: "Open pairing page" })).toHaveAttribute("href", "/pair");
  await expect(page.getByRole("button", { name: "Try again" })).toBeVisible();
  await expect(page.getByRole("tablist", { name: "Board views" })).toHaveCount(0);
  await expect(page).toHaveTitle("Sign in to the Inspan board - Inspan");
});

test("explains a Tailscale login the board does not allow", async ({ page }) => {
  await refuse(page, 403, { error: "Tailscale user is not allowed to access this board", auth: { kind: "tailscale_denied", login: "eve@example.com" } });
  await page.goto(REMOTE);
  await expect(page.getByRole("heading", { level: 1, name: "Access denied" })).toBeVisible();
  await expect(page.getByText("eve@example.com", { exact: true })).toBeVisible();
  await expect(page.getByRole("link", { name: "Open pairing page" })).toHaveCount(0);
});

test("a paired browser reaches theme tools without service config access", async ({ page }) => {
  await serveBoard(page, boardState());
  const themes = new FakeThemes({ light: "linen", dark: "quay-night" });
  await themes.serve(page);
  await page.route((url) => url.pathname === "/", (route) => route.continue());
  await page.route(/\/api\/settings$/, (route) => route.fulfill({ status: 403, json: { error: "Board owner only." } }));
  await page.goto(REMOTE);
  await fromMenu(page, "Settings");
  const dlg = page.getByRole("dialog", { name: "Settings" });
  const section = dlg.getByRole("region", { name: "Themes", exact: true });
  await expect(section.locator(".tl-current")).toContainText("Quay Night");
  await expect(section.getByRole("button", { name: "Delete Quay Night" })).toBeHidden();
  await section.getByRole("button", { name: "Open VSX" }).click();
  await expect(section.getByRole("searchbox", { name: "Search Open VSX themes" })).toBeFocused();
  await expect(dlg.getByRole("button", { name: "Close", exact: true })).toBeInViewport();
  expect(await dlg.evaluate((el) => el.scrollHeight - el.clientHeight)).toBeLessThanOrEqual(1);
  await expect(dlg.getByRole("button", { name: "Save settings" })).toHaveCount(0);
  expect(themes.picks).toEqual([]);
});

test("a paired device that may not edit the service config gets the model pickers and its own density and layout", async ({ page, isMobile }) => {
  await serveBoard(page, boardState());
  let settingsAsked = 0;
  await page.route(/\/api\/settings/, (route) => {
    settingsAsked += 1;
    return route.fulfill({ status: 403, json: { error: "board settings are only allowed from loopback or, in Tailscale mode, the board's owner" } });
  });
  await page.goto(REMOTE);
  await expect(page.getByText(/Ready for work|Decisions unconfirmed/)).toBeVisible();
  await expect.poll(() => settingsAsked).toBe(1);
  await fromMenu(page, "Settings");
  const dlg = page.getByRole("dialog", { name: "Settings" });
  await expect(dlg.getByRole("heading", { level: 3, name: "Launch models" })).toBeVisible();
  await expect(dlg.getByText(/Everyone’s next launch|No T3 instance is enabled/)).toBeVisible();
  await expect(dlg.getByRole("region", { name: "Ticket launches" })).toBeVisible();
  await expect(dlg.getByRole("region", { name: "Worker launches" })).toBeVisible();
  await expect(dlg.getByRole("region", { name: "Ask box" })).toBeVisible();
  await expect(dlg.getByRole("button", { name: "Save settings" })).toHaveCount(0);
  await expect(dlg.getByRole("tablist", { name: "Settings sections" })).toHaveCount(0);
  const browser = dlg.getByRole("region", { name: "This browser" });
  if (isMobile) {
    await expect(dlg.getByRole("region", { name: "Ticket launches" }).getByRole("button", { name: "Specific model" })).toBeHidden();
    await expect(browser.getByRole("heading", { name: "This browser" })).toBeInViewport();
  }
  await browser.getByRole("switch", { name: "Compact rows" }).click();
  await expect(page.locator("html")).toHaveAttribute("data-density", "compact");
  await browser.getByRole("combobox", { name: "Layout" }).selectOption("workspace");
  await expect(page.locator("html")).toHaveAttribute("data-layout", "workspace");
  await expect(page.getByRole("heading", { level: 1, name: /Sign in|Access denied/ })).toHaveCount(0);
  expect(settingsAsked).toBe(1);
});

test("pairing from the sign-in screen's link or a bare pairing link lands on the board", async ({ page }) => {
  await refuse(page, 401, { error: "pairing session required", auth: { kind: "pairing", reason: "missing", pairingUrl: "/pair" } });
  const redeemed = await servePairing(page);
  await page.goto(REMOTE);
  await page.getByRole("link", { name: "Open pairing page" }).click();
  await expect(page).toHaveURL(`${ORIGIN}/pair`);
  await page.getByLabel("Pairing URL or token").fill(`${ORIGIN}/pair#tok-1`);
  await page.getByRole("button", { name: "Pair browser" }).click();
  await expect(page).toHaveURL(REMOTE);
  await expect(page.getByText(/Ready for work|Decisions unconfirmed/)).toBeVisible();
  await expect(page.getByRole("heading", { level: 1, name: /Sign in/ })).toHaveCount(0);

  await refuse(page, 401, { error: "pairing session required", auth: { kind: "pairing", reason: "missing", pairingUrl: "/pair" } });
  await page.goto(`${ORIGIN}/pair#tok-2`);
  await expect(page).toHaveURL(REMOTE);
  await expect(page.getByText(/Ready for work|Decisions unconfirmed/)).toBeVisible();
  await expect(page.getByRole("heading", { level: 1, name: /Sign in/ })).toHaveCount(0);
  expect(redeemed).toEqual(["tok-1", "tok-2"]);
});

test("unsaved Settings edits come back after a refused save and Try again", async ({ page, isMobile }) => {
  const file = { board: { feed: 150 } };
  const settings = { path: "/home/me/.config/inspan/config.json", revision: "r1", file, values: file, defaults: { board: { feed: 200 } }, running: file, restart: null, errors: [] };
  await serveBoard(page, boardState());
  await page.route(/\/api\/settings\/pools$/, (route) => route.fulfill({ status: 200, json: { pools: [] } }));
  await page.route(/\/api\/settings$/, (route) =>
    route.request().method() === "GET"
      ? route.fulfill({ status: 200, json: settings })
      : route.fulfill({ status: 401, json: { error: "remote board authentication is required", auth: { kind: "tailscale_missing" } } }),
  );
  await page.goto(REMOTE);
  await fromMenu(page, "Settings");
  const dlg = page.getByRole("dialog", { name: "Settings" });
  if (isMobile) await dlg.getByRole("button", { name: /^Board defaults/ }).click();
  else await dlg.getByRole("tab", { name: "Board", exact: true }).click();
  if (isMobile) {
    const section = dlg.getByRole("combobox", { name: "Settings section" });
    await section.selectOption("json");
    await expect(dlg.getByText(settings.path, { exact: true })).toBeVisible();
    await section.selectOption("board");
  } else await expect(dlg.getByText(settings.path, { exact: true })).toBeVisible();
  await dlg.getByRole("spinbutton", { name: "Activity feed" }).fill("120");
  await dlg.getByRole("button", { name: "Save settings" }).click();
  await expect(page.getByRole("heading", { level: 1, name: "Tailscale sign-in required" })).toBeVisible();
  await page.getByRole("button", { name: "Try again" }).click();
  await expect(dlg.getByRole("spinbutton", { name: "Activity feed" })).toHaveValue("120");
  await expect(dlg.getByRole("status").filter({ hasText: "Your unsaved changes from before you signed in are back." })).toBeVisible();
  expect(await page.evaluate(() => Object.keys(sessionStorage).filter((k) => k.startsWith("inspan:v2:settings:")))).toEqual([]);
});
