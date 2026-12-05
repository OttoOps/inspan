import { expect, test, type Page } from "@playwright/test";
import { boardState, serveBoard, watchCsp } from "./board";

const THREAD = "https://app.t3.codes/threads/p/t1";
const GITLAB = "https://gitlab.acme.example/acme/gears/-/issues/3";

const MODELS = {
  instanceLabels: { "claude-1": "Claude" },
  ticket: { mode: "model", instanceId: "claude-1", model: "opus", effort: "high", source: "default" },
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
  await expect(d.locator('[data-model="launch"]')).toContainText("Model: Claude · opus · high (default)");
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

test("asks a question and shows answers", async ({ page }) => {
  await serve(page, { ...boardState(), asks: [{ id: "a1", question: "What is stuck?", status: "answered", answer: "**Nothing** is stuck.", link: THREAD }] });
  let asked: unknown = null;
  await page.route(/\/api\/ask$/, (route) => {
    asked = route.request().postDataJSON();
    return route.fulfill({ status: 200, json: { id: "a2" } });
  });
  await page.goto("");
  await page.getByRole("button", { name: "Ask", exact: true }).click();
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
    });
  await expect(more).toHaveAttribute("aria-expanded", "false");
  await more.focus();
  await page.keyboard.press("Enter");
  await expect(more).toHaveAttribute("aria-expanded", "true");
  await page.keyboard.press("Enter");
  await expect(more).toHaveAttribute("aria-expanded", "false");
  await expect(more).toBeFocused();
});
