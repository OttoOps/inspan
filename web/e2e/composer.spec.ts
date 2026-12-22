import { expect, test, type Locator, type Page } from "@playwright/test";
import { boardState, fromMenu, serveBoard, watchCsp } from "./board";

const THREAD = "https://app.t3.codes/threads/p/t1";
const GITLAB = "https://gitlab.acme.example/acme/gears/-/issues/3";

const MODELS = {
  instanceLabels: { "claude-1": "Claude", "codex-1": "Codex" },
  providers: [
    { id: "claude-1", models: [{ id: "opus", efforts: ["high", "low"] }] },
    { id: "codex-1", models: [{ id: "gpt-5", efforts: ["medium", "high"] }] },
  ],
  ticket: { mode: "model", instanceId: "claude-1", model: "opus", effort: "high", source: "default" },
  worker: { mode: "pool", pool: "claude", model: "opus", effort: "high", source: "user" },
  pools: [{ name: "claude", driver: "claudeAgent", model: "opus", effort: "high", strategy: "weighted", members: [{ instanceId: "claude-1" }, { instanceId: "claude-2" }] }],
  ask: { mode: "model", instanceId: "claude-1", model: "sonnet", source: "board" },
  projects: [
    { id: "p-widgets", title: "widgets", remote: { host: "github.com", path: "acme/widgets" } },
    { id: "p-docs", title: "docs" },
    { id: "p-gears", title: "gears", remote: { host: "gitlab.acme.example", path: "acme/gears" } },
  ],
  trackers: {},
  repoOverrides: [],
};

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

async function serve(page: Page, state: unknown = boardState()) {
  await serveBoard(page, state);
  await page.route(/\/api\/models$/, (route) => route.fulfill({ status: 200, json: MODELS }));
}

const drawer = (page: Page) => page.getByRole("dialog", { name: /Launch tickets|Ask your agent/ });

test("launches refs, picks a project, and answers a clarifying question", async ({ page }) => {
  await serve(page);
  const posts: unknown[] = [];
  await page.route(/\/api\/launch$/, (route) => {
    const body = route.request().postDataJSON() as { issues: unknown[] };
    posts.push(body.issues);
    if (posts.length === 1) {
      return route.fulfill({
        status: 200,
        json: {
          results: [
            { issue: "acme/widgets#4", ok: true, label: "widgets#4", link: THREAD, instanceId: "claude-1", model: "opus", resolution: "ref" },
            { issue: "DOCS-2", ok: true, label: "DOCS-2", resolution: "ref" },
            { issue: GITLAB, ok: true, label: "gears#3", resolution: "ref" },
            { issue: "widgets issue 9", ok: false, resolution: "clarify", question: "Which repo?", options: [{ issue: "acme/widgets#9", project: "p-widgets", title: "widgets" }] },
          ],
        },
      });
    }
    return route.fulfill({ status: 200, json: { results: [{ issue: "acme/widgets#9", ok: true, label: "widgets#9", resolution: "ref" }] } });
  });
  await page.goto("");
  await page.keyboard.press("l");
  const d = drawer(page);
  await expect(d).toHaveAccessibleName("Launch tickets");
  await expect(d.getByRole("button", { name: "Ticket model: opus · high" })).toBeVisible();
  const worker = d.getByRole("button", { name: "Worker model: pool claude" });
  await worker.hover();
  await expect(d.getByRole("tooltip")).toHaveText(/Worker launches\s+Mode: pool claude\s+claudeAgent · opus · high · weighted \(2 members\)\s+Source: user config/);
  await expect(worker).toHaveAccessibleDescription(/^Worker launches Mode: pool claude/);
  const wb = (await worker.boundingBox())!;
  const tb = (await d.getByRole("tooltip").boundingBox())!;
  await page.mouse.move(wb.x + wb.width / 2, wb.y + wb.height / 2);
  await page.mouse.move(wb.x + wb.width / 2, tb.y + tb.height / 2, { steps: 8 });
  await expect(d.getByRole("tooltip")).toBeVisible();
  await page.mouse.move(0, 0);
  await expect(d.getByRole("tooltip")).toHaveCount(0);
  const box = d.getByRole("textbox", { name: "Issues to launch, one per line" });
  await expect(box).toBeFocused();
  await box.fill(`acme/widgets#4\nDOCS-2\n${GITLAB}\nwidgets issue 9`);
  await d.getByRole("combobox", { name: "Project for DOCS-2" }).selectOption("p-docs");
  await expect(d.getByRole("combobox", { name: "Project for gears#3" })).toHaveCount(0);
  await box.press("Control+Enter");
  const out = d.getByRole("list", { name: "Launch results" });
  await expect(out).toContainText("Launched widgets#4 (Claude · opus)");
  await expect(out.getByRole("link", { name: "Open thread for widgets#4" })).toHaveAttribute("href", THREAD);
  await expect(out).toContainText("Launched gears#3");
  expect(posts[0]).toEqual(["acme/widgets#4", { issue: "DOCS-2", project: "p-docs" }, GITLAB, "widgets issue 9"]);
  await out.getByRole("button", { name: "Launch acme/widgets#9 in widgets" }).click();
  await expect(out).toContainText("Launched widgets#9 from widgets issue 9");
  expect(posts[1]).toEqual([{ issue: "acme/widgets#9", project: "p-widgets" }]);
  await page.keyboard.press("Escape");
  await expect(d).toBeHidden();
});

test("asks a question and shows answers", async ({ page, isMobile }) => {
  await serve(page, { ...boardState(), asks: [{ id: "a1", question: "What is stuck?", status: "answered", answer: "**Nothing** is stuck.", link: THREAD }] });
  let asked: unknown = null;
  await page.route(/\/api\/ask$/, (route) => {
    asked = route.request().postDataJSON();
    return route.fulfill({ status: 200, json: { id: "a2" } });
  });
  await page.goto("");
  if (isMobile) await fromMenu(page, "Ask");
  else await page.getByRole("button", { name: "Ask", exact: true }).click();
  const d = drawer(page);
  await expect(d).toHaveAccessibleName("Ask your agent");
  const q = d.getByRole("textbox", { name: "Question about the board, or work to launch in a project" });
  await q.fill("Why is CI red?");
  await q.press("Enter");
  await expect(q).toHaveValue("");
  expect(asked).toEqual({ question: "Why is CI red?" });
  const answers = d.getByRole("list", { name: "Answers" });
  await expect(answers.locator("strong")).toHaveText("Nothing");
  await expect(answers.getByRole("button", { name: 'Settle the question "What is stuck?"' })).toBeVisible();
});

test("keeps Show all, and focus on it, for a short answer that overflows its box", async ({ page }) => {
  await serve(page, { ...boardState(), asks: [{ id: "a1", question: "Why red?", status: "answered", answer: "The lint step fails on an unused import in the drawer module." }] });
  await page.goto("");
  await page.keyboard.press("a");
  const more = drawer(page).getByRole("button", { name: 'Show all of the answer to "Why red?"' });
  await expect(more).toHaveCount(0);
  await drawer(page)
    .locator(".aa")
    .evaluate((el: HTMLElement) => {
      el.style.width = "60px";
      el.style.maxHeight = "60px";
    });
  await expect(more).toHaveAttribute("aria-expanded", "false");
  await more.focus();
  await page.keyboard.press("Enter");
  await expect(more).toHaveAttribute("aria-expanded", "true");
  await page.keyboard.press("Enter");
  await expect(more).toHaveAttribute("aria-expanded", "false");
  await expect(more).toBeFocused();
});

test("toggles a badge's tooltip with each tap", async ({ page, isMobile }) => {
  test.skip(!isMobile, "touch taps");
  await serve(page);
  await page.goto("");
  await page.keyboard.press("l");
  const d = drawer(page);
  const worker = d.getByRole("button", { name: "Worker model: pool claude" });
  const tip = d.getByRole("tooltip");
  await worker.tap();
  await expect(tip).toHaveText(/Worker launches/);
  await worker.tap();
  await expect(tip).toHaveCount(0);
  await worker.tap();
  await expect(tip).toHaveText(/Worker launches/);
  await worker.tap();
  await expect(tip).toHaveCount(0);
});

async function settingsWrites(page: Page): Promise<string[]> {
  const writes: string[] = [];
  await page.route(/\/api\/(models|settings)(\/|$)/, (route) => {
    const req = route.request();
    if (req.method() === "GET") return route.fallback();
    writes.push(`${req.method()} ${new URL(req.url()).pathname}`);
    return route.fulfill({ status: 500, json: { error: "no settings writes in this test" } });
  });
  return writes;
}

const press = (isMobile: boolean, target: Locator) => (isMobile ? target.tap() : target.click());

test("sets, previews, resets and launches Ticket and Worker choices for one batch only", async ({ page, isMobile }) => {
  await serve(page);
  const writes = await settingsWrites(page);
  const posts: unknown[] = [];
  await page.route(/\/api\/launch$/, (route) => {
    posts.push(route.request().postDataJSON());
    if (posts.length === 1) {
      return route.fulfill({
        status: 200,
        json: {
          results: [
            { issue: "acme/widgets#4", ok: true, label: "widgets#4", resolution: "ref", instanceId: "claude-1", model: "opus", modelSource: "default" },
            { issue: "widgets issue 9", ok: false, resolution: "clarify", question: "Which repo?", options: [{ issue: "acme/widgets#9", project: "p-widgets", title: "widgets" }] },
          ],
        },
      });
    }
    return route.fulfill({ status: 200, json: { results: [{ issue: "acme/widgets#9", ok: true, label: "widgets#9", resolution: "ref" }] } });
  });
  await page.goto("");
  await page.keyboard.press("l");
  const d = drawer(page);
  const box = d.getByRole("textbox", { name: "Issues to launch, one per line" });
  await box.fill("acme/widgets#4\nwidgets issue 9");
  const toggle = d.getByRole("button", { name: "This launch only", exact: true });
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  if (isMobile) await toggle.tap();
  else {
    await toggle.focus();
    await page.keyboard.press("Enter");
  }
  const ed = d.getByRole("group", { name: "This launch only", exact: true });
  await expect(ed).toBeVisible();
  await expect(toggle).toHaveAttribute("aria-expanded", "true");
  const ticketPool = ed.getByRole("button", { name: "Pool" });
  if (isMobile) await ticketPool.tap();
  else {
    await ticketPool.focus();
    await page.keyboard.press("Space");
  }
  await expect(ed.getByLabel("Ticket pool")).toHaveValue("claude");
  await press(isMobile, ed.getByRole("button", { name: /^Worker/ }));
  await press(isMobile, ed.getByRole("button", { name: "Specific model" }));
  await ed.getByLabel("Worker instance").selectOption("codex-1");
  await ed.getByLabel("Worker effort").selectOption("high");
  const ticket = d.getByRole("button", { name: /^Ticket model: / });
  const worker = d.getByRole("button", { name: /^Worker model: / });
  await expect(ticket).toHaveAccessibleName("Ticket model: pool claude, this launch only");
  await expect(worker).toHaveAccessibleName("Worker model: gpt-5 · high, this launch only");
  await expect(d.locator("#launch-once-scope")).toHaveText("This launch only, for all 2 issues: Ticket and Worker. Saved settings stay as they are.");
  await expect(ed.getByText("Launches with Ticket: pool claude (this launch only) · Worker: Codex · gpt-5 · high (this launch only)")).toBeVisible();
  const overflow = await d.evaluate((el) => el.scrollWidth - el.clientWidth);
  expect(overflow).toBeLessThanOrEqual(0);
  await press(isMobile, ed.getByRole("button", { name: /^Ticket/ }));
  await press(isMobile, ed.getByRole("button", { name: "Reset Ticket" }));
  await expect(ticket).toHaveAccessibleName("Ticket model: opus · high");
  await expect(worker).toHaveAccessibleName("Worker model: gpt-5 · high, this launch only");
  await expect(d.locator("#launch-once-scope")).toHaveText("This launch only, for all 2 issues: Worker. Saved settings stay as they are.");
  if (isMobile) await d.locator("#launch-btn").tap();
  else await box.press("Control+Enter");
  const pair = { worker: { mode: "model", provider: "codex-1", model: "gpt-5", effort: "high" } };
  await expect.poll(() => posts.length).toBe(1);
  expect(posts[0]).toEqual({ issues: ["acme/widgets#4", "widgets issue 9"], modelOverrides: pair });
  const out = d.getByRole("list", { name: "Launch results" });
  await expect(out).toContainText("Launched widgets#4");
  await expect(worker).toHaveAccessibleName("Worker model: pool claude");
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await expect(d.locator("#launch-once-scope")).toHaveCount(0);
  await press(isMobile, out.getByRole("button", { name: "Launch acme/widgets#9 in widgets" }));
  await expect(out).toContainText("Launched widgets#9 from widgets issue 9");
  expect(posts[1]).toEqual({ issues: [{ issue: "acme/widgets#9", project: "p-widgets", modelOverrides: pair }] });
  expect(writes).toEqual([]);
});

test("keeps a line's pair through delayed resolution and its clarifying answer", async ({ page }) => {
  await serve(page);
  const posts: unknown[] = [];
  await page.route(/\/api\/launch$/, (route) => {
    posts.push(route.request().postDataJSON());
    if (posts.length === 1) return route.fulfill({ status: 200, json: { results: [{ issue: "the login bug", ok: false, pending: true, resolution: "model", resolve: "l3", slot: 0 }] } });
    return route.fulfill({ status: 200, json: { results: [{ issue: "acme/widgets#7", ok: true, label: "widgets#7", resolution: "shorthand", resolved: "acme/widgets#7" }] } });
  });
  await page.route(/\/api\/launch\/l3$/, (route) =>
    route.fulfill({ status: 200, json: { id: "l3", done: true, results: [{ issue: "the login bug", ok: false, resolution: "clarify", question: "Web or mobile login?" }] } }),
  );
  await page.goto("");
  await page.keyboard.press("l");
  const d = drawer(page);
  await d.getByRole("textbox", { name: "Issues to launch, one per line" }).fill("the login bug");
  await d.getByRole("button", { name: "This launch only", exact: true }).click();
  const ed = d.getByRole("group", { name: "This launch only", exact: true });
  await ed.getByRole("button", { name: "Specific model" }).click();
  await ed.getByLabel("Ticket instance").selectOption("codex-1");
  await d.locator("#launch-btn").click();
  const pair = { ticket: { mode: "model", provider: "codex-1", model: "gpt-5" } };
  await expect.poll(() => posts.length).toBe(1);
  expect(posts[0]).toEqual({ issues: ["the login bug"], modelOverrides: pair });
  const out = d.getByRole("list", { name: "Launch results" });
  await expect(out).toContainText("Resolving the login bug with the board model...");
  await expect(out).toContainText("the login bug: Web or mobile login?");
  await out.getByRole("textbox", { name: "Answer for the login bug" }).fill("web");
  await out.getByRole("button", { name: "Send" }).click();
  await expect(out).toContainText("Launched widgets#7 from the login bug");
  expect(posts[1]).toEqual({ issues: [{ issue: "the login bug", answer: "web", modelOverrides: pair }] });
});

test("marks an instance that cannot launch, and refuses it until a fresh check clears it", async ({ page, isMobile }) => {
  await serve(page);
  let problem: string | null = "Provider is not authenticated.";
  const models = () => ({ ...MODELS, providers: [MODELS.providers[0], { ...MODELS.providers[1], launchProblem: problem }] });
  await page.route(/\/api\/models$/, (route) => route.fulfill({ status: 200, json: models() }));
  const posts: unknown[] = [];
  await page.route(/\/api\/launch$/, (route) => {
    posts.push(route.request().postDataJSON());
    return route.fulfill({ status: 200, json: { results: [{ issue: "acme/widgets#4", ok: true, label: "widgets#4", resolution: "ref" }] } });
  });
  await page.goto("");
  await page.keyboard.press("l");
  const d = drawer(page);
  await d.getByRole("textbox", { name: "Issues to launch, one per line" }).fill("acme/widgets#4");
  const toggle = d.getByRole("button", { name: "This launch only", exact: true });
  await press(isMobile, toggle);
  const ed = d.getByRole("group", { name: "This launch only", exact: true });
  await press(isMobile, ed.getByRole("button", { name: "Specific model" }));
  const instance = ed.getByLabel("Ticket instance");
  await expect(instance).toHaveValue("claude-1");
  await expect(instance.locator('option[value="codex-1"]')).toHaveText("Codex (unavailable)");
  await expect(instance.locator('option[value="codex-1"]')).toBeDisabled();
  await expect(instance).toHaveAccessibleDescription("Codex cannot launch now: Provider is not authenticated.");
  await expect(ed.getByText("Codex cannot launch now: Provider is not authenticated.")).toBeVisible();
  expect(await d.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0);

  problem = null;
  await press(isMobile, ed.getByRole("button", { name: "Done" }));
  await press(isMobile, toggle);
  await expect(instance.locator('option[value="codex-1"]')).toBeEnabled();
  await instance.selectOption("codex-1");
  problem = "Provider is not authenticated.";
  await press(isMobile, ed.getByRole("button", { name: "Done" }));
  await press(isMobile, toggle);
  await expect(d.getByRole("button", { name: /^Ticket model: / })).toHaveAccessibleName("Ticket model: unavailable, this launch only");
  await press(isMobile, d.locator("#launch-btn"));
  await expect(d.locator("#launch-once-err")).toHaveText(
    "Ticket for this launch is unavailable: instance Codex cannot launch now: Provider is not authenticated. Pick another or reset it before launching.",
  );
  expect(posts).toEqual([]);

  problem = null;
  await press(isMobile, d.locator("#launch-btn"));
  await expect.poll(() => posts.length).toBe(1);
  expect(posts[0]).toEqual({ issues: ["acme/widgets#4"], modelOverrides: { ticket: { mode: "model", provider: "codex-1", model: "gpt-5" } } });
});

test("cancelling the drawer drops temporary choices, so the next launch uses saved settings", async ({ page, isMobile }) => {
  await serve(page);
  const writes = await settingsWrites(page);
  const posts: unknown[] = [];
  await page.route(/\/api\/launch$/, (route) => {
    posts.push(route.request().postDataJSON());
    return route.fulfill({ status: 200, json: { results: [{ issue: "acme/widgets#4", ok: true, label: "widgets#4", resolution: "ref" }] } });
  });
  await page.goto("");
  await page.keyboard.press("l");
  const d = drawer(page);
  await d.getByRole("textbox", { name: "Issues to launch, one per line" }).fill("acme/widgets#4");
  await press(isMobile, d.getByRole("button", { name: "This launch only", exact: true }));
  const ed = d.getByRole("group", { name: "This launch only", exact: true });
  await press(isMobile, ed.getByRole("button", { name: "Pool" }));
  await expect(d.getByRole("button", { name: /^Ticket model: / })).toHaveAccessibleName("Ticket model: pool claude, this launch only");
  if (isMobile) await d.getByRole("button", { name: "Close Launch and Ask" }).tap();
  else {
    await ed.getByRole("button", { name: "Pool" }).focus();
    await page.keyboard.press("Escape");
    await expect(ed).toHaveCount(0);
    await expect(d.getByRole("button", { name: "This launch only", exact: true })).toBeFocused();
    await page.keyboard.press("Escape");
  }
  await expect(d).toBeHidden();
  await page.keyboard.press("l");
  await expect(d.getByRole("button", { name: /^Ticket model: / })).toHaveAccessibleName("Ticket model: opus · high");
  await expect(d.getByRole("button", { name: "This launch only", exact: true })).toHaveAttribute("aria-expanded", "false");
  await press(isMobile, d.locator("#launch-btn"));
  await expect.poll(() => posts.length).toBe(1);
  expect(posts[0]).toEqual({ issues: ["acme/widgets#4"] });
  expect(writes).toEqual([]);
});

test("keeps an earlier launch's open lines and their pair when a second launch starts", async ({ page }) => {
  await serve(page);
  const posts: unknown[] = [];
  const replies = [
    {
      results: [
        { issue: "the login bug", ok: false, pending: true, resolution: "model", resolve: "l3", slot: 0 },
        { issue: "widgets issue 9", ok: false, resolution: "clarify", question: "Which repo?", options: [{ issue: "acme/widgets#9", project: "p-widgets", title: "widgets" }] },
      ],
    },
    { results: [{ issue: "acme/widgets#5", ok: true, label: "widgets#5", resolution: "ref" }] },
    { results: [{ issue: "acme/widgets#9", ok: true, label: "widgets#9", resolution: "ref" }] },
    { results: [{ issue: "acme/widgets#7", ok: true, label: "widgets#7", resolution: "shorthand", resolved: "acme/widgets#7" }] },
    { results: [{ issue: "acme/widgets#8", ok: true, label: "widgets#8", resolution: "ref" }] },
  ];
  await page.route(/\/api\/launch$/, (route) => {
    posts.push(route.request().postDataJSON());
    return route.fulfill({ status: 200, json: replies[posts.length - 1] });
  });
  let resolved = false;
  await page.route(/\/api\/launch\/l3$/, (route) =>
    route.fulfill({
      status: 200,
      json: resolved
        ? { id: "l3", done: true, results: [{ issue: "the login bug", ok: false, resolution: "clarify", question: "Web or mobile login?", resolve: "l3", slot: 0 }] }
        : { id: "l3", done: false, results: [{ issue: "the login bug", ok: false, pending: true, resolve: "l3", slot: 0 }] },
    }),
  );
  await page.goto("");
  await page.keyboard.press("l");
  const d = drawer(page);
  const box = d.getByRole("textbox", { name: "Issues to launch, one per line" });
  await box.fill("the login bug\nwidgets issue 9");
  await d.getByRole("button", { name: "This launch only", exact: true }).click();
  await d.getByRole("group", { name: "This launch only", exact: true }).getByRole("button", { name: "Pool" }).click();
  await d.locator("#launch-btn").click();
  const pair = { ticket: { mode: "pool", pool: "claude" } };
  await expect.poll(() => posts.length).toBe(1);
  expect(posts[0]).toEqual({ issues: ["the login bug", "widgets issue 9"], modelOverrides: pair });
  const out = d.getByRole("list", { name: "Launch results" });
  await expect(out).toContainText("Resolving the login bug with the board model...");

  await box.fill("acme/widgets#5");
  await d.locator("#launch-btn").click();
  await expect(out).toContainText("Launched widgets#5");
  expect(posts[1]).toEqual({ issues: ["acme/widgets#5"] });
  await expect(out.locator("li.oh")).toHaveText(["Launch results", "Earlier launches"]);
  await expect(out).toContainText("Resolving the login bug with the board model...");
  await expect(out).toContainText("widgets issue 9: Which repo?");
  await expect(out.getByRole("button", { name: "Send the answer for widgets issue 9" })).toHaveAccessibleDescription(/^Sent .+ · This launch only: Ticket: pool claude$/);

  resolved = true;
  await expect(out).toContainText("the login bug: Web or mobile login?");
  await out.getByRole("button", { name: "Launch acme/widgets#9 in widgets" }).click();
  await expect(out).toContainText("Launched widgets#9 from widgets issue 9");
  expect(posts[2]).toEqual({ issues: [{ issue: "acme/widgets#9", project: "p-widgets", modelOverrides: pair }] });
  await out.getByRole("textbox", { name: "Answer for the login bug" }).fill("web");
  await out.getByRole("button", { name: "Send the answer for the login bug" }).click();
  await expect(out).toContainText("Launched widgets#7 from the login bug");
  expect(posts[3]).toEqual({ issues: [{ issue: "the login bug", answer: "web", modelOverrides: pair }] });

  await box.fill("acme/widgets#8");
  await d.locator("#launch-btn").click();
  await expect(out).toContainText("Launched widgets#8");
  await expect(out.locator("li")).toHaveText(["Launch results", "Launched widgets#8"]);
});
