import { readFileSync } from "node:fs";
import { expect, test, type Page } from "@playwright/test";
import { boardState, serveBoard, watchCsp } from "./board";
import { E2E_REMOTE_HOST } from "./hosts";

const port = Number(process.env.E2E_PORT ?? 4174);
const ORIGIN = `http://${E2E_REMOTE_HOST}:${port}`;
const REMOTE = `${ORIGIN}/v2/`;
const PAIR_PAGE = readFileSync(new URL("../../src/pair.html", import.meta.url), "utf8");

async function servePairing(page: Page) {
  const redeemed: string[] = [];
  await page.route(/\/pair(\?.*)?$/, (route) => route.fulfill({ status: 200, contentType: "text/html", body: PAIR_PAGE }));
  await page.route(/\/api\/pair$/, (route) => {
    redeemed.push((route.request().postDataJSON() as { token: string }).token);
    return route.fulfill({ status: 200, json: { ok: true } });
  });
  await page.route(`${ORIGIN}/`, (route) => route.fulfill({ status: 200, contentType: "text/html", body: "<!doctype html><title>classic</title>" }));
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

async function refuse(page: Page, status: number, body: unknown) {
  await page.route(/\/api\/(state|events)/, (route) => route.fulfill({ status, json: body }));
}

test("sends an unpaired device to pairing and back to /v2", async ({ page }) => {
  await refuse(page, 401, { error: "pairing session required", auth: { kind: "pairing", reason: "missing", pairingUrl: "/pair" } });
  await page.goto(REMOTE);
  await expect(page.getByRole("heading", { level: 1, name: "Sign in to the Inspan board" })).toBeFocused();
  await expect(page.locator(".auth-desc")).toHaveText("This browser needs a remote pairing session to open the board.");
  await expect(page.getByText("inspan board pair", { exact: true })).toBeVisible();
  await expect(page.getByRole("link", { name: "Open pairing page" })).toHaveAttribute("href", "/pair?next=%2Fv2%2F");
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

test("a paired device that may not edit the service config gets the model pickers only", async ({ page }) => {
  await serveBoard(page, boardState());
  let settingsAsked = 0;
  await page.route(/\/api\/settings/, (route) => {
    settingsAsked += 1;
    return route.fulfill({ status: 403, json: { error: "board settings are only allowed from loopback or, in Tailscale mode, the board's owner" } });
  });
  await page.goto(REMOTE);
  await expect(page.getByText("All clear. Nothing is waiting on you.")).toBeVisible();
  await expect.poll(() => settingsAsked).toBe(1);
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  const dlg = page.getByRole("dialog", { name: "Settings" });
  await expect(dlg.getByRole("region", { name: "Ticket launches" })).toBeVisible();
  await expect(dlg.getByRole("region", { name: "Worker launches" })).toBeVisible();
  await expect(dlg.getByRole("region", { name: "Ask box" })).toBeVisible();
  await expect(dlg.getByRole("button", { name: "Save settings" })).toHaveCount(0);
  await expect(dlg.getByRole("tablist", { name: "Settings sections" })).toHaveCount(0);
  await expect(page.getByRole("heading", { level: 1, name: /Sign in|Access denied/ })).toHaveCount(0);
  expect(settingsAsked).toBe(1);
});

test("pairing from the /v2 sign-in screen's link returns to /v2, and a bare pairing link to /", async ({ page }) => {
  await refuse(page, 401, { error: "pairing session required", auth: { kind: "pairing", reason: "missing", pairingUrl: "/pair" } });
  const redeemed = await servePairing(page);
  await page.goto(REMOTE);
  await page.getByRole("link", { name: "Open pairing page" }).click();
  await expect(page).toHaveURL(`${ORIGIN}/pair?next=%2Fv2%2F`);
  await page.getByLabel("Pairing URL or token").fill(`${ORIGIN}/pair#tok-1`);
  await page.getByRole("button", { name: "Pair browser" }).click();
  await expect(page).toHaveURL(REMOTE);

  await page.evaluate(() => localStorage.setItem("inspan.pair.next", "/v2/"));
  await page.goto(`${ORIGIN}/pair#tok-2`);
  await expect(page).toHaveURL(`${ORIGIN}/`);
  expect(redeemed).toEqual(["tok-1", "tok-2"]);
});
