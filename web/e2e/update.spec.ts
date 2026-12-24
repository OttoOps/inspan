import { expect, test, type Page, type Route } from "@playwright/test";
import { boardState, contrast, FakeLayouts, watchCsp } from "./board";
import { E2E_REMOTE_HOST } from "./hosts";

const port = Number(process.env.E2E_PORT ?? 4174);
const REMOTE = `http://${E2E_REMOTE_HOST}:${port}/`;

test.use({ launchOptions: { args: [`--host-resolver-rules=MAP ${E2E_REMOTE_HOST} 127.0.0.1`] } });

const OFFER = { current: "0.35.0", latest: "0.36.0", available: true, notes: "https://example.test/releases/tag/v0.36.0", command: "inspan update" };

const progress = (stage: string, patch: Record<string, unknown> = {}) => ({
  id: "u1",
  stage,
  from: "0.35.0",
  to: "0.36.0",
  error: null,
  note: null,
  at: "2026-12-10T10:00:00Z",
  automatic: false,
  ...patch,
});

type Reply = { status: number; json: unknown };

class FakeService {
  version = "0.35.0";
  update: Record<string, unknown> = { ...OFFER };
  page = "0.35.0";
  down = false;
  refusedAuth = false;
  refused = 0;
  reply: Reply = { status: 202, json: { progress: progress("started") } };
  restart = { calls: 0, drainSecs: 40 as number | null };
  posts = 0;
  loads = 0;
  offer: { ghProblem: string | null } | null = null;
  settings: Reply = { status: 200, json: { path: "config.json", revision: "r1", file: { board: { feed: 33 } }, values: null, defaults: {}, running: {}, restart: [], errors: [] } };
  save: Reply = { status: 200, json: { revision: "r2", restart: [], warnings: [] } };
  dismissal: Reply = { status: 200, json: {} };
  saves: unknown[] = [];

  state() {
    return { ...boardState(), service: { version: this.version, undoSecs: 5, update: this.update, ...(this.offer ? { autoUpdateOffer: this.offer } : {}), restart: { ...this.restart }, modelsRev: 0, modelsSession: "s" } };
  }

  progress(stage: string, patch: Record<string, unknown> = {}) {
    this.update = { ...OFFER, progress: progress(stage, patch) };
  }

  restarted() {
    this.version = "0.36.0";
    this.update = { current: "0.36.0", latest: "0.36.0", available: false, progress: progress("done") };
  }

  private async live(route: Route, events: boolean) {
    if (this.refusedAuth) {
      return route.fulfill({ status: 401, json: { error: "pairing session required", auth: { kind: "pairing", reason: "missing", pairingUrl: "/pair" } } });
    }
    if (this.down) {
      this.refused += 1;
      return route.abort("connectionrefused");
    }
    const state = this.state();
    if (!events) return route.fulfill({ status: 200, json: state });
    return route.fulfill({ status: 200, contentType: "text/event-stream", body: `event: state\ndata: ${JSON.stringify(state)}\n\n` });
  }

  async serve(page: Page, remote: boolean) {
    if (!remote) {
      await page.route(/:\d+\/$/, async (route) => {
        this.loads += 1;
        const res = await route.fetch();
        await route.fulfill({ response: res, body: (await res.text()).replace("{{VERSION}}", this.page) });
      });
    }
    await page.route("**/api/events", (route) => this.live(route, true));
    await page.route(/\/api\/state/, (route) => this.live(route, false));
    await page.route(/\/api\/(flow|usage-stats)/, (route) => route.fulfill({ status: 200, json: {} }));
    await page.route(/\/api\/models$/, (route) => route.fulfill({ status: 200, json: { instanceLabels: {} } }));
    await page.route(/\/api\/update\/restart$/, (route) => route.fulfill({ status: 200, json: this.restart }));
    await page.route(/\/api\/settings$/, (route) => {
      if (route.request().method() !== "PUT") return route.fulfill(this.settings);
      this.saves.push(route.request().postDataJSON());
      if (this.save.status === 200) this.offer = null;
      return route.fulfill(this.save);
    });
    await page.route(/\/api\/update\/offer\/dismiss$/, (route) => {
      if (this.dismissal.status === 200) this.offer = null;
      return route.fulfill(this.dismissal);
    });
    const layouts = new FakeLayouts();
    await page.route(/\/api\/board\/layouts/, (route) => layouts.handle(route));
    await page.route(/\/api\/update$/, (route) => {
      if (route.request().method() !== "POST") return route.fulfill({ status: 405, json: { error: "method" } });
      this.posts += 1;
      this.refusedAuth ||= this.reply.status === 401;
      return route.fulfill(this.reply);
    });
  }
}

let violations: (() => Promise<string[]>) | null = null;

async function open(page: Page, svc = new FakeService(), url = "./", shows = "Update to 0.36.0") {
  violations = await watchCsp(page);
  await svc.serve(page, url === REMOTE);
  await page.goto(url);
  await expect(page.getByRole("button", { name: shows })).toBeVisible();
  return svc;
}

async function confirm(page: Page) {
  await page.getByRole("button", { name: "Update to 0.36.0" }).click();
  const pop = page.getByRole("group", { name: "inspan update" });
  await pop.getByRole("button", { name: "Update now" }).click();
  await expect(pop.getByRole("heading", { name: "Update to 0.36.0?" })).toBeVisible();
  await expect(pop).toContainText("Inspan restarts and the board reconnects by itself. Your agent threads keep running.");
  return pop;
}

test.afterEach(async () => {
  if (!violations) return;
  const seen = await violations();
  violations = null;
  expect(seen).toEqual([]);
});

test("Update now asks first, follows the update through the restart, and reloads the board by itself", async ({ page }) => {
  const svc = await open(page);
  const pop = await confirm(page);
  await pop.getByRole("button", { name: "Cancel" }).click();
  expect(svc.posts).toBe(0);
  await pop.getByRole("button", { name: "Update now" }).click();
  await pop.getByRole("button", { name: "Update and restart" }).click();
  svc.progress("started");
  await expect(pop).toContainText("Starting the update to 0.36.0.");
  expect(svc.posts).toBe(1);
  await expect(page.getByRole("button", { name: "Updating to 0.36.0" })).toBeVisible();
  svc.progress("downloading");
  await expect(pop).toContainText("Downloading 0.36.0 and checking it.");
  svc.progress("restarting");
  await expect(pop).toContainText("Restarting the service on 0.36.0.");
  svc.down = true;
  await expect(pop).toContainText("Waiting for it to come back.");
  await expect.poll(() => svc.refused, { timeout: 15_000 }).toBeGreaterThanOrEqual(4);
  svc.restarted();
  svc.page = "0.36.0";
  svc.down = false;
  await expect(page.locator('meta[name="inspan-version"]')).toHaveAttribute("content", "0.36.0", { timeout: 6_000 });
  expect(svc.loads).toBe(2);
  await expect(page.getByRole("button", { name: /Reload for|Update to|Updating to/ })).toHaveCount(0);
});

test("the confirm step counts the tool calls in flight and says what this restart does to them", async ({ page }) => {
  const svc = await open(page);
  const pop = await confirm(page);
  await expect(pop.getByRole("paragraph")).toHaveCount(1);
  await expect(pop.getByRole("link", { name: "Release notes" })).toHaveAttribute("href", OFFER.notes);
  svc.restart = { calls: 2, drainSecs: 40 };
  await expect(pop).toContainText("2 tool calls are running. They get up to 40 seconds to finish.");
  svc.restart = { calls: 1, drainSecs: null };
  await expect(pop).toContainText("1 tool call is running. The restart will interrupt it.");
  await expect(pop).not.toContainText(/systemd|stop timeout|macOS|Windows/);
  svc.restart = { calls: 0, drainSecs: 40 };
  await expect(pop.getByRole("paragraph")).toHaveCount(1);
});

async function restartOnNewVersion(page: Page, svc: FakeService) {
  const pop = await confirm(page);
  await pop.getByRole("button", { name: "Update and restart" }).click();
  svc.progress("restarting");
  await expect(pop).toContainText("Restarting the service on 0.36.0.");
  svc.restarted();
}

test("a reload that still gets the old page reloads only once, then leaves Reload to the user", async ({ page }) => {
  const svc = await open(page);
  await restartOnNewVersion(page, svc);
  const reload = page.getByRole("button", { name: "Reload for 0.36.0" });
  await expect.poll(() => svc.loads, { timeout: 6_000 }).toBe(2);
  await expect(reload).toBeVisible();
  await expect(reload).toHaveAttribute("title", /reloaded itself once and still got the page from 0\.35\.0/);
  await page.waitForTimeout(3_000);
  expect(svc.loads).toBe(2);
  svc.page = "0.36.0";
  await reload.click();
  await expect(page.locator('meta[name="inspan-version"]')).toHaveAttribute("content", "0.36.0");
  await expect(page.getByRole("button", { name: /Reload for|Update to|Updating to/ })).toHaveCount(0);
});

test("the board holds its reload while the launch box keeps a draft", async ({ page }) => {
  const svc = await open(page);
  await page.keyboard.press("l");
  const drawer = page.getByRole("dialog", { name: "Launch tickets" });
  const box = drawer.getByRole("textbox", { name: "Issues to launch, one per line" });
  await box.fill("acme/widgets#4");
  await page.keyboard.press("Escape");
  await expect(drawer).toBeHidden();
  await restartOnNewVersion(page, svc);
  svc.page = "0.36.0";
  await expect(page.getByRole("button", { name: "Reload for 0.36.0" })).toBeVisible({ timeout: 6_000 });
  await page.waitForTimeout(3_000);
  expect(svc.loads).toBe(1);
  await page.keyboard.press("l");
  await box.fill("");
  await page.keyboard.press("Escape");
  await expect(page.locator('meta[name="inspan-version"]')).toHaveAttribute("content", "0.36.0", { timeout: 6_000 });
  expect(svc.loads).toBe(2);
});

test("a second click while an update runs follows that update (409)", async ({ page }) => {
  const svc = await open(page);
  svc.reply = { status: 409, json: { error: "already updating", progress: progress("downloading", { id: "u0" }) } };
  const pop = await confirm(page);
  await pop.getByRole("button", { name: "Update and restart" }).click();
  await expect(pop).toContainText("Downloading 0.36.0 and checking it.");
  await expect(page.getByRole("button", { name: "Updating to 0.36.0" })).toBeVisible();
  svc.progress("restarting", { id: "u0" });
  await expect(pop).toContainText("Restarting the service on 0.36.0.");
});

test("a service that cannot update itself sends the user to a terminal (503)", async ({ page }) => {
  const svc = await open(page);
  svc.reply = { status: 503, json: { error: "this inspan cannot update itself from the board; run `inspan update`", progress: null } };
  const pop = await confirm(page);
  await pop.getByRole("button", { name: "Update and restart" }).click();
  await expect(pop).toContainText("This Inspan cannot update itself from the board. Run this in a terminal instead:");
  await expect(pop.locator("code")).toHaveText("inspan update");
  await expect(pop.getByRole("button", { name: "Copy command: inspan update" })).toBeVisible();
  await expect(pop.getByRole("link", { name: "Release notes" })).toBeVisible();
});

test("a launch error shows next to the manual command (500)", async ({ page }) => {
  const svc = await open(page);
  svc.reply = { status: 500, json: { error: "systemd-run: Failed to start transient service unit", progress: null } };
  const pop = await confirm(page);
  await pop.getByRole("button", { name: "Update and restart" }).click();
  await expect(pop).toContainText("The update did not start: systemd-run: Failed to start transient service unit");
  await expect(pop.locator("code")).toHaveText("inspan update");
});

for (const theme of ["dark", "light"] as const) {
  test(`a failed update shows its error beside the manual command, AA in ${theme}`, async ({ page }) => {
    await page.addInitScript((t: string) => localStorage.setItem("t3board.theme", t), theme);
    const svc = await open(page);
    const pop = await confirm(page);
    expect(await contrast(pop.getByRole("button", { name: "Update and restart" }))).toBeGreaterThanOrEqual(4.5);
    await pop.getByRole("button", { name: "Update and restart" }).click();
    svc.progress("downloading");
    await expect(pop).toContainText("Downloading 0.36.0");
    expect(await contrast(pop.locator(".upd-steps li[data-state='now']"))).toBeGreaterThanOrEqual(4.5);
    expect(await contrast(pop.locator(".upd-steps li[data-state='done']"))).toBeGreaterThanOrEqual(4.5);
    svc.progress("failed", { error: "release provenance check failed" });
    const err = pop.locator(".upd-err");
    await expect(err).toHaveText("The update failed: release provenance check failed. Inspan 0.35.0 keeps running.");
    expect(await contrast(err)).toBeGreaterThanOrEqual(4.5);
    await expect(pop.locator("code")).toHaveText("inspan update");
    await expect(page.getByRole("button", { name: "Update to 0.36.0 failed" })).toBeVisible();
    await pop.getByRole("button", { name: "Try again from the board" }).click();
    await expect(pop.getByRole("button", { name: "Update and restart" })).toBeFocused();
  });
}

test("a refusal the terminal shares shows the step that clears it, with no command to copy", async ({ page }) => {
  const svc = await open(page);
  const pop = await confirm(page);
  await pop.getByRole("button", { name: "Update and restart" }).click();
  const nextStep = "Restart the service so it runs 0.35.0 (systemctl --user restart inspan.service), then update again.";
  svc.progress("failed", { from: "0.34.0", error: "an inspan 0.34.0 answers on 127.0.0.1:47731", nextStep });
  await expect(pop.locator(".upd-err")).toHaveText("The update failed: an inspan 0.34.0 answers on 127.0.0.1:47731. Inspan 0.34.0 keeps running.");
  await expect(pop.getByText(nextStep)).toBeVisible();
  await expect(pop.locator("code")).toHaveCount(0);
  await expect(pop.getByRole("button", { name: /Copy command/ })).toHaveCount(0);
  expect(await pop.evaluate((node) => node.scrollWidth <= node.clientWidth + 1)).toBe(true);
  await pop.getByRole("button", { name: "Try again from the board" }).click();
  await expect(pop.getByRole("button", { name: "Update and restart" })).toBeFocused();
});

test("the update button never shows once the board needs a sign-in", async ({ page }) => {
  const svc = await open(page, new FakeService(), REMOTE);
  svc.reply = { status: 401, json: { error: "pairing session required", auth: { kind: "pairing", reason: "missing", pairingUrl: "/pair" } } };
  const pop = await confirm(page);
  await pop.evaluate((el) => Promise.all(el.getAnimations().map((a) => a.finished)));
  await pop.getByRole("button", { name: "Update and restart" }).click();
  await expect(page.getByRole("heading", { level: 1, name: "Session expired or revoked" })).toBeVisible();
  await expect(page.getByRole("button", { name: /Update now|Update to|Updating to|Reload for/ })).toHaveCount(0);
  await expect(page.getByRole("group", { name: "inspan update" })).toHaveCount(0);
});

for (const theme of ["dark", "light"] as const) {
  test(`a release that installs itself shows its wait, then the version it installed, AA in ${theme}`, async ({ page }) => {
    await page.addInitScript((t: string) => localStorage.setItem("t3board.theme", t), theme);
    const svc = new FakeService();
    svc.restart = { calls: 2, drainSecs: 40 };
    svc.update = { ...OFFER, automatic: { state: "waiting" } };
    await open(page, svc, "./", "Waiting to update to 0.36.0");
    await page.getByRole("button", { name: "Waiting to update to 0.36.0" }).click();
    const pop = page.getByRole("group", { name: "inspan update" });
    await expect(pop).toContainText("It installs by itself once no tool calls are running, and the service restarts.");
    await expect(pop).toContainText("2 tool calls are running.");
    svc.restart = { calls: 1, drainSecs: 40 };
    await expect(pop).toContainText("1 tool call is running.");
    const automatic = { automatic: true, notes: OFFER.notes };
    svc.progress("waiting", automatic);
    await expect(pop).toContainText("Inspan 0.36.0 is downloaded. It installs once no tool calls are running.");
    expect(await contrast(pop.locator(".upd-steps li[data-state='now']"))).toBeGreaterThanOrEqual(4.5);
    expect(await contrast(pop.getByRole("button", { name: "Update now" }))).toBeGreaterThanOrEqual(4.5);
    await page.keyboard.press("Escape");
    svc.version = svc.page = "0.36.0";
    svc.update = { current: "0.36.0", latest: "0.36.0", available: false, progress: progress("done", automatic) };
    await expect(page.locator('meta[name="inspan-version"]')).toHaveAttribute("content", "0.36.0", { timeout: 6_000 });
    await page.getByRole("button", { name: "Updated to 0.36.0" }).click();
    await expect(pop.getByRole("heading", { name: "Inspan updated itself to 0.36.0" })).toBeVisible();
    await expect(pop.getByRole("link", { name: "Release notes" })).toHaveAttribute("href", OFFER.notes);
    expect(await contrast(pop.getByRole("button", { name: "Dismiss" }))).toBeGreaterThanOrEqual(4.5);
    await pop.getByRole("button", { name: "Dismiss" }).click();
    await expect(page.getByRole("button", { name: /Updated to|Update to|Reload for/ })).toHaveCount(0);
    expect(svc.posts).toBe(0);
  });
}

function offering(patch: Partial<FakeService> = {}): FakeService {
  return Object.assign(new FakeService(), { update: { current: "0.35.0", latest: "0.35.0", available: false }, offer: { ghProblem: null }, ...patch });
}

const offerStrip = (page: Page) => page.getByRole("region", { name: "Keep Inspan up to date automatically?" });

test("the automatic updates offer survives a failed save, then turns the setting on for good", async ({ page }) => {
  const svc = await open(page, offering({ save: { status: 409, json: { error: "config.json changed on disk since it was read, so it was not written; try again" } } }), "./", "Enable auto-updates");
  const strip = offerStrip(page);
  await expect(strip).toContainText("Inspan waits for active tool calls to finish, then installs new releases and restarts.");
  await strip.getByRole("button", { name: "Enable auto-updates" }).click();
  await expect(strip.getByRole("alert")).toHaveText("Automatic updates are still off. config.json changed on disk since it was read, so it was not written; try again");
  await page.reload();
  await expect(strip).toBeVisible();
  svc.save = { status: 200, json: { revision: "r2", restart: [], warnings: [] } };
  await strip.getByRole("button", { name: "Enable auto-updates" }).click();
  await expect(strip).toHaveCount(0);
  await expect(page.locator('.vtab[aria-selected="true"]')).toBeFocused();
  expect(svc.saves.at(-1)).toEqual({ revision: "r1", file: { board: { feed: 33 }, autoUpdate: true } });
  await page.reload();
  await expect(page.locator(".vtab").first()).toBeVisible();
  await expect(strip).toHaveCount(0);
});

test("dismissing the automatic updates offer holds in another browser and leaves the update button", async ({ page, browser }) => {
  const svc = await open(page, offering({ update: { ...OFFER }, dismissal: { status: 500, json: { error: "disk is full" } } }), "./", "Enable auto-updates");
  const strip = offerStrip(page);
  await strip.getByRole("button", { name: "Dismiss" }).click();
  await expect(strip.getByRole("alert")).toHaveText("Not dismissed. disk is full");
  svc.dismissal = { status: 200, json: {} };
  await strip.getByRole("button", { name: "Dismiss" }).click();
  await expect(strip).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Update to 0.36.0" })).toBeVisible();
  expect(svc.saves).toEqual([]);
  const other = await browser.newContext({ baseURL: `http://127.0.0.1:${port}/` });
  const second = await other.newPage();
  await svc.serve(second, false);
  await second.goto("./");
  await expect(second.getByRole("button", { name: "Update to 0.36.0" })).toBeVisible();
  await expect(offerStrip(second)).toHaveCount(0);
  await other.close();
});

test("a remote browser sees the automatic updates offer only when it may change settings", async ({ page }) => {
  const svc = offering({ update: { ...OFFER }, settings: { status: 403, json: { error: "only the board's owner can change settings" } } });
  const refused = page.waitForResponse(/\/api\/settings$/);
  await open(page, svc, REMOTE);
  expect((await refused).status()).toBe(403);
  await expect(offerStrip(page)).toHaveCount(0);
  svc.settings = offering().settings;
  await page.reload();
  await expect(offerStrip(page)).toBeVisible();
});

for (const theme of ["light", "dark"] as const) {
  test(`the automatic updates offer takes its own row and reads well in the ${theme} theme`, async ({ page, isMobile }) => {
    await page.addInitScript((t) => localStorage.setItem("t3board.theme", t), theme);
    await open(page, offering({ offer: { ghProblem: "gh is missing or not signed in, so a release's build provenance cannot be checked; install gh and run gh auth login" } }), "./", "Enable auto-updates");
    const strip = offerStrip(page);
    await expect(strip).toContainText("Right now, gh is missing or not signed in");
    for (const width of isMobile ? [320, 390] : [800, 1280, 1900]) {
      await page.setViewportSize({ width, height: 844 });
      const [row, main, bar] = await Promise.all([strip, page.locator("main.main"), page.locator(isMobile ? ".phone-bar" : ".tele")].map((l) => l.boundingBox()));
      expect(row!.width).toBe(width);
      expect(main!.y).toBeGreaterThanOrEqual(row!.y + row!.height - 0.5);
      expect(main!.height).toBeGreaterThan(300);
      if (isMobile) expect(bar!.y + bar!.height).toBeCloseTo(844, 0);
      else expect(row!.y).toBeGreaterThanOrEqual(bar!.y + bar!.height - 0.5);
      expect(await strip.evaluate((el) => el.scrollWidth <= el.clientWidth && el.scrollHeight <= el.clientHeight)).toBe(true);
      for (const button of await strip.getByRole("button").all()) if (isMobile) expect((await button.boundingBox())!.height).toBeGreaterThanOrEqual(44);
    }
    for (const part of [strip.getByRole("heading"), strip.getByRole("paragraph").first(), ...(await strip.getByRole("button").all())]) expect(await contrast(part)).toBeGreaterThanOrEqual(4.5);
  });
}
