import { expect, test, type Locator, type Page, type Request } from "@playwright/test";
import { boardState, fromMenu, gateCards, holdStream, liveStream, menuItem, pane, phoneSection, pickLayout, pinFonts, serveBoard, showEveryDecision, watchCsp } from "./board";
import { flowOf, issue } from "./flow";
import { longPress } from "./touch";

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

async function serveCards(page: Page, cards: unknown[]): Promise<Request[]> {
  const posts: Request[] = [];
  const state = boardState(cards);
  await serveBoard(page, state);
  await holdStream(page, state);
  await page.route(/\/api\/cards\/[^/]+\/(answer|dismiss)$/, async (route) => {
    posts.push(route.request());
    await route.fulfill({ status: 200, json: { ok: true } });
  });
  await page.goto("./");
  return posts;
}

const card = (page: Page, id: string) => page.locator(`article[data-card="${id}"]`);
async function expandDecisions(page: Page) {
  await expect(page.locator("article.nc").first()).toBeVisible();
  await showEveryDecision(page);
}

async function showAll(page: Page) {
  const needs = page.locator('[data-pane="needs"]');
  await needs.getByRole("button", { name: /^Show all \d+$/ }).click();
  await needs.locator(".pane-body").evaluate((el) => (el.scrollTop = 0));
}

function processException() {
  const scope = {
    kind: "process",
    action: "Run the playback comparison and both build checks on the release branch, including one retry if needed.",
    target: `acme/widgets#11, ${"a".repeat(40)} and ${"b".repeat(40)}, docs/11-compare-release-builds`,
    reason: "The preview environment has no sample recordings for the comparison.",
  };
  return {
    ...gateCards(2)[1]!, label: "One-time exception", kind: "exception", ticket: null, options: [], handle: null,
    link: "https://t3.example.test/t/one", text: `Allow once? ${scope.action} · ${scope.target}`,
    exception: { request: "one", thread: "worker", ticket: "thread-1", project: null, scope, expiresAt: new Date(Date.now() + 3600_000).toISOString() },
  };
}

test("explains how to approve or deny a process exception before opening its review", async ({ page }) => {
  const item = processException();
  const { scope } = item.exception;
  const decisions: Request[] = [];
  await page.route("**/api/cards/c1/exception", async (route) => {
    decisions.push(route.request());
    await route.fulfill({ status: 200, json: { request: "one", status: "denied" } });
  });
  const ordinary = await serveCards(page, [item]);
  const tile = card(page, "c1");
  const review = tile.getByRole("button", { name: /Review exception/ });
  await expect(review).toBeVisible();
  await expect(review).toHaveAccessibleDescription("Approve once or deny");
  await expect(review.getByText("Approve once or deny")).toBeVisible();
  await expect(tile.getByRole("button", { name: /full message/i })).toHaveCount(0);
  await expect(tile.getByRole("button", { name: /^(Approve once|Deny|Dismiss)$/ })).toHaveCount(0);
  const action = await tile.getByText(scope.action).boundingBox();
  expect(action!.y + action!.height).toBeLessThanOrEqual((await review.boundingBox())!.y);
  await review.click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByText(scope.action)).toBeVisible();
  await expect(dialog.getByText(scope.target)).toBeVisible();
  await expect(dialog.getByText(scope.reason)).toBeVisible();
  await expect(dialog.getByText(/Close leaves it pending/)).toBeVisible();
  await expect(dialog.getByRole("link", { name: /thread/i })).toHaveAttribute("href", item.link);
  await page.keyboard.press("Escape");
  await expect(review).toBeFocused();
  expect(decisions).toHaveLength(0);
  await tile.getByRole("button", { name: /More for/ }).click();
  const menu = page.getByRole("menu");
  await expect(menu.getByRole("menuitem", { name: /^Dismiss/ })).toHaveCount(0);
  await menu.getByRole("menuitem", { name: /^Review exception/ }).click();
  await dialog.getByRole("button", { name: "Deny", exact: true }).click();
  await expect.poll(() => decisions.map((r) => r.postDataJSON())).toEqual([{ request: "one", decision: "deny", at: item.at, token: item.token }]);
  expect(ordinary).toHaveLength(0);
});

test("jumps from Up next to the requested exception without deciding it", async ({ page }) => {
  const item = { ...processException(), id: "c6", token: "tok-6" };
  const writes: string[] = [];
  page.on("request", req => {
    if (req.method() === "POST") writes.push(req.url());
  });
  await serveCards(page, gateCards(9).map(c => c.id === item.id ? item : c));
  const jump = pane(page, "needs").getByRole("button", { name: /^Go to Review exception/ });
  const tile = card(page, item.id);
  await expect(tile).toHaveCount(0);
  await expect(jump).toBeInViewport({ ratio: 1 });
  await expect(jump).toContainText(item.exception.scope.action);
  await expect(jump.locator(".nc-jump-target")).toContainText("aaaaaaa… and bbbbbbb…");
  expect(await jump.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
  await jump.press("Enter");
  await expect(tile).toBeFocused();
  await expect(tile.getByRole("button", { name: "Review exception" })).toBeInViewport({ ratio: 1 });
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect(writes).toEqual([]);
});

test("shows the scope once in the inspector and opens the same exception review", async ({ page }) => {
  const item = processException();
  const { scope } = item.exception;
  const posts = await serveCards(page, [item]);
  await card(page, "c1").getByText(scope.action).click();
  const inspector = page.locator(".insp");
  await expect(inspector.getByText(scope.action, { exact: true })).toBeVisible();
  await expect(inspector.getByText(scope.target, { exact: true })).toBeVisible();
  await expect(inspector.getByText(scope.reason, { exact: true })).toBeVisible();
  await expect(inspector).not.toContainText("Allow once?");
  const review = inspector.getByRole("button", { name: "Review exception" });
  await expect(review).toHaveAccessibleDescription("Approve once or deny");
  await review.click();
  const dialog = page.getByRole("dialog", { name: "One-time exception", exact: true });
  await expect(dialog.getByText(scope.target, { exact: true })).toBeVisible();
  await dialog.getByRole("button", { name: "Close" }).click();
  await expect(review).toBeFocused();
  expect(posts).toHaveLength(0);
});

test("reviews the exact one-time GitHub push before posting the owner's decision", async ({ page }, info) => {
  const before = "9".repeat(40);
  const head = "a".repeat(40);
  const scope = { kind: "githubPush", repo: "acme/widgets", branch: "ci/check-board-inputs", login: "owner", before, head,
    reason: "The agent App cannot publish the updated workflow." };
  const item = {
    ...gateCards(1)[0], label: "One-time exception", kind: "exception", ticket: null, options: [], handle: null,
    link: "https://t3.example.test/t/one", text: "Push ci/check-board-inputs as @owner?",
    exception: { request: "one", thread: "thread-1", project: null, scope,
      expiresAt: new Date(Date.now() + 86_400_000).toISOString(), review: { base: before, commits: 2, files: 3, workflows: true } },
  };
  const sent: Request[] = [];
  await page.route("**/api/cards/c0/exception", async (route) => {
    sent.push(route.request());
    if (sent.length === 1) {
      await route.fulfill({ status: 403, json: { error: "Pair this browser for approvals first." } });
    } else {
      await route.fulfill({ status: 200, json: { request: "one", status: "pushed" } });
    }
  });
  const ordinary = await serveCards(page, [item]);
  const review = card(page, "c0").getByRole("button", { name: "Review exception" });
  await expect(review).toHaveAccessibleDescription("Push once or deny");
  await expect(card(page, "c0").getByText("Changes CI workflows")).toBeVisible();
  await review.click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.locator("dt, dd")).toHaveText([
    "Remote", `github.com/${scope.repo}`, "Branch", scope.branch, "Before", before, "Push", head,
    "Changes", "2 commits, 3 files in the final diff", "Why now", scope.reason, "Expires", /\S/,
  ]);
  await expect(dialog.getByText(head)).toBeVisible();
  await expect(dialog.getByText(before, { exact: true })).toBeVisible();
  await expect(dialog.getByText("This includes workflow changes.")).toBeVisible();
  await expect(dialog.getByText(scope.reason)).toBeVisible();
  const push = dialog.getByRole("button", { name: "Push once as @owner" });
  expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  expect(await dialog.locator(".fm-dock-exc").evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await page.screenshot({ scale: "css", path: info.outputPath("review-push.png") });
  expect(sent).toHaveLength(0);
  await push.click();
  await expect(dialog.getByRole("alert")).toHaveText("Pair this browser for approvals first.");
  await push.click();
  await expect(push).toBeDisabled();
  await expect(dialog.getByRole("status")).toHaveText("GitHub push confirmed.");
  expect(sent).toHaveLength(2);
  expect(sent[1]!.postDataJSON()).toEqual({ request: "one", decision: "push", token: item.token, at: item.at });
  expect(ordinary).toEqual([]);
});

test("holds a reply for five seconds, undoes it, then sends it", async ({ page }) => {
  await page.clock.install();
  const posts = await serveCards(page, gateCards(2));
  const c0 = card(page, "c0");
  await expect(page.getByText("Live", { exact: true })).toBeVisible();
  await expect(c0.getByText("Merge PR #80 at d4db97c? Checks are green.")).toBeVisible();

  await c0.getByRole("button", { name: "merge, reply to c0 widgets#10" }).click();
  const undo = c0.getByRole("button", { name: "Undo reply “merge” to c0" });
  await expect(undo).toBeFocused();
  await expect(c0.getByText("Sending “merge” to widgets#10")).toBeVisible();
  await expect(c0.locator(".nc-undo-secs")).toHaveText(/^[1-5]s$/);
  await undo.click();
  await expect(c0.getByRole("button", { name: "merge, reply to c0 widgets#10" })).toBeFocused();
  await page.clock.runFor(5500);
  expect(posts).toEqual([]);

  await c0.getByRole("button", { name: "merge, reply to c0 widgets#10" }).click();
  await page.clock.runFor(5000);
  await expect(c0.getByText("Sent “merge” to widgets#10. Waiting for the ticket.")).toBeVisible({ timeout: 8000 });
  expect(posts).toHaveLength(1);
  expect(posts[0]?.url()).toMatch(/\/api\/cards\/c0\/answer$/);
  expect(posts[0]?.postDataJSON()).toEqual({ text: "merge", at: "2026-12-01T10:00:00Z", token: "tok-0" });
  await expect(card(page, "c1").getByRole("button", { name: "merge, reply to c1 widgets#11" })).toBeVisible();
});

for (const secs of [1, 2, 3, 60]) {
  const title = secs === 60 ? "sends at the animation deadline for a 60s undo window" : `drains the undo bar to empty as a ${secs}s undo window sends the reply`;
  test(title, async ({ page, isMobile }) => {
    test.skip(isMobile && secs === 60, "the desktop run covers the longest window");
    if (secs === 60) {
      await page.clock.install({ time: new Date("2026-12-01T09:59:00Z") });
      await page.clock.pauseAt(new Date("2026-12-01T10:00:00Z"));
    }
    const state = { ...boardState(gateCards(1)), service: { undoSecs: secs } };
    await serveBoard(page, state);
    const push = await liveStream(page, state);
    await page.addInitScript(() => {
      const send = window.fetch;
      window.fetch = (...args: Parameters<typeof fetch>) => {
        if (/\/answer$/.test(String(args[0]))) {
          const fill = document.querySelector<HTMLElement>(".nc-undo-fill");
          const drain = fill?.getAnimations()[0];
          const end = drain ? Number(drain.startTime) + Number(drain.effect?.getTiming().duration) : NaN;
          const fraction = fill ? new DOMMatrix(getComputedStyle(fill).transform).a : NaN;
          Object.assign(window, { sent: { at: performance.now(), end, fraction } });
        }
        return send(...args);
      };
    });
    await page.route(/\/api\/cards\/[^/]+\/answer$/, (route) => route.fulfill({ status: 200, json: { ok: true } }));
    await page.goto("./");
    const c0 = card(page, "c0");
    const merge = c0.getByRole("button", { name: "merge, reply to c0 widgets#10" });
    if (secs === 60) {
      await expect.poll(async () => {
        await page.clock.runFor(1000);
        return merge.isVisible();
      }, { timeout: test.info().timeout, message: "Waiting for the merge button on the first card" }).toBe(true);
    }
    await expect(page.getByText("Live", { exact: true })).toBeVisible();
    await merge.click();
    const fill = c0.locator(".nc-undo-fill");
    await expect(c0.locator(".nc-undo-secs")).toHaveText(`${secs}s`);
    const start = await fill.evaluate((el) => {
      const drain = el.getAnimations()[0];
      return { ms: Number(drain?.effect?.getTiming().duration), elapsed: performance.now() - Number(drain?.startTime) };
    });
    expect(start.ms).toBe(secs * 1000);
    if (secs === 60) {
      expect(start.elapsed).toBeCloseTo(0);
      for (const remaining of [40, 20]) {
        await page.clock.runFor(20_000);
        await push(state);
        expect(await page.evaluate(() => "sent" in window)).toBe(false);
        await expect(c0.locator(".nc-undo-secs")).toHaveText(`${remaining}s`);
      }
      await page.clock.runFor(19_999);
      expect(await page.evaluate(() => "sent" in window)).toBe(false);
      await page.clock.runFor(1);
    } else {
      expect(start.elapsed).toBeGreaterThanOrEqual(0);
      expect(start.elapsed).toBeLessThan(1000);
    }
    await expect.poll(() => page.evaluate(() => "sent" in window)).toBe(true);
    const sent = await page.evaluate(() => (window as unknown as { sent: { at: number; end: number; fraction: number } }).sent);
    if (secs === 60) expect(sent.at).toBeCloseTo(sent.end);
    else {
      expect(Math.abs(sent.at - sent.end)).toBeLessThan(50);
      expect(sent.fraction * start.ms).toBeLessThan(50);
    }
    await expect(c0.getByText("Sent “merge” to widgets#10. Waiting for the ticket.")).toBeVisible();
    await expect(c0.getByRole("button", { name: /^Undo/ })).toHaveCount(0);
    await expect(c0.locator(".nc-undo-secs")).toHaveCount(0);
    expect(await fill.evaluate((el) => new DOMMatrix(getComputedStyle(el).transform).a)).toBe(0);
    await push({ ...state, rev: 2, cards: [], counts: { ...state.counts, cards: 0 } });
    await expect(c0).toHaveCount(0);
  });
}

test("keeps the title still through Undo and tabs answers, more, then Full message", async ({ page, isMobile }) => {
  test.skip(isMobile, "uses a desktop viewport");
  await page.setViewportSize({ width: 2000, height: 1250 });
  const cards = gateCards(1);
  cards[0] = {
    ...cards[0]!,
    text: `Reply "merge" to merge PR #80 once ${"the canary has run in every region and the dashboards stay green ".repeat(12)}here: https://github.com/acme/widgets/pull/80`,
  };
  await serveCards(page, cards);
  const c0 = card(page, "c0");
  const answer = c0.getByRole("button", { name: "merge, reply to c0 widgets#10" });
  const full = c0.getByRole("button", { name: "Open full message" });
  await expect(full).toBeVisible();
  await answer.focus();
  await page.keyboard.press("Tab");
  await expect(c0.getByRole("button", { name: "hold, reply to c0 widgets#10" })).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(c0.getByRole("button", { name: "More for c0 widgets#10" })).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(full).toBeFocused();

  const before = await c0.locator(".nc-title").boundingBox();
  await answer.click();
  await expect(c0.getByRole("button", { name: /^Undo reply/ })).toBeVisible();
  const during = await c0.locator(".nc-title").boundingBox();
  expect(during?.y).toBe(before?.y);
  await c0.getByRole("button", { name: /^Undo reply/ }).click();

  await slot(page, 260);
  const narrow = await c0.locator(".nc-title").boundingBox();
  await answer.click();
  await expect(c0.getByRole("button", { name: /^Undo reply/ })).toBeVisible();
  expect((await c0.locator(".nc-title").boundingBox())?.y).toBe(narrow?.y);
  const status = c0.locator(".nc-what");
  await status.click();
  await expect(status).toHaveAttribute("aria-expanded", "true");
  await expect(status).toHaveCSS("white-space", "normal");
});

test("a touch long press opens a card's menu", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  await serveCards(page, gateCards(1));
  await longPress(page, card(page, "c0").locator(".nc-title"));
  await expect(page.getByRole("menu", { name: /^Actions for card/ })).toBeVisible();
});

const eight = Array.from({ length: 8 }, (_, i) => `Deploy option ${i + 1} to every region and keep the canary running`);

test("answers an exceptional option set's overflowed option by touch from its +N chip", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  const cards = gateCards(1);
  cards[0] = { ...cards[0]!, options: eight };
  const posts = await serveCards(page, cards);
  const c0 = card(page, "c0");
  const plus = c0.locator(".nc-plus");
  await expect(plus).toBeVisible();
  const f = await faces(c0);
  expectApart(f);
  for (const a of f.answers) expect(a.clipped, a.text).toBe(false);
  expect(f.answers.map((a) => a.text)).toEqual(eight.slice(0, f.answers.length));
  await expect(plus).toHaveText(`+${eight.length - f.answers.length}`);
  await plus.tap();
  await page.getByRole("menuitem", { name: `${eight[7]}, reply to c0 widgets#10` }).tap();
  await expect(c0.getByText(`Sending “${eight[7]}” to widgets#10`)).toBeVisible();
  await expect.poll(() => posts.map((p) => p.postDataJSON().text), { timeout: 8000 }).toEqual([eight[7]]);
});

const tooLong = ["approve", "make the task files an input instead, rerun every suite against them, post each suite's coverage and timing diff on the pull request, wait for the owners of every suite that slowed down to sign off, and only then rebase onto main and ask for the merge again"] as const;
const rerun = "the worker reruns every suite with the task files as input";

async function serveLong(page: Page): Promise<Request[]> {
  const body = [`**ACTION NEEDED:** reply "${tooLong[0]}" or "${tooLong[1]}", here: https://github.com/acme/widgets/pull/80`, "", `- "${tooLong[0]}": the worker merges as is`, `- "${tooLong[1]}": ${rerun}`].join("\n");
  await page.route(/\/api\/msg\/m0$/, (route) => route.fulfill({ status: 200, json: { body, from: "worker-0" } }));
  const cards = gateCards(1);
  cards[0] = { ...cards[0]!, text: `Reply "${tooLong[0]}" or "${tooLong[1]}".`, options: [...tooLong] };
  return serveCards(page, cards);
}

const isClipped = (answer: Locator) => answer.locator(".nc-opt-text").evaluate((el) => el.scrollHeight > el.clientHeight + 1 || el.scrollWidth > el.clientWidth + 1);

test("shows a truncated answer's full text and consequence on hover and keyboard focus", async ({ page, isMobile }) => {
  test.skip(isMobile, "hover and keyboard focus");
  await page.setViewportSize({ width: 1440, height: 900 });
  await serveLong(page);
  await slot(page, 440);
  const c0 = card(page, "c0");
  const long = c0.getByRole("button", { name: `${tooLong[1]}, reply to c0 widgets#10` });
  const short = c0.getByRole("button", { name: `${tooLong[0]}, reply to c0 widgets#10` });
  await expect(long).toBeVisible();
  expect(await isClipped(long)).toBe(true);
  expect(await isClipped(short)).toBe(false);
  await expect(long).not.toHaveAttribute("title");

  await short.hover();
  await page.waitForTimeout(200);
  await expect(page.getByRole("tooltip")).toHaveCount(0);
  await long.hover();
  const tip = page.getByRole("tooltip");
  await expect(tip).toContainText(tooLong[1]);
  await expect(tip).toContainText(rerun);
  await expect(long).toHaveAccessibleDescription(rerun);
  const [t, b] = await Promise.all([tip.boundingBox(), long.boundingBox()]);
  expect(t!.y + t!.height).toBeLessThanOrEqual(b!.y + 0.5);
  expect(t!.x).toBeGreaterThanOrEqual(0);
  await tip.hover();
  await page.waitForTimeout(300);
  await expect(tip).toBeVisible();
  await page.mouse.move(1, 1);
  await expect(tip).toBeHidden();

  await short.focus();
  await page.keyboard.press("Tab");
  await expect(long).toBeFocused();
  await expect(tip).toContainText(rerun);
  await expect(long).toHaveAccessibleDescription(rerun);
  await page.keyboard.press("Escape");
  await expect(tip).toBeHidden();
  await expect(long).toBeFocused();
});

test("asks before sending a truncated answer tapped on a phone, and sends an untruncated one at once", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  const posts = await serveLong(page);
  const c0 = card(page, "c0");
  const long = c0.getByRole("button", { name: `${tooLong[1]}, reply to c0 widgets#10` });
  const short = c0.getByRole("button", { name: `${tooLong[0]}, reply to c0 widgets#10` });
  await expect(long).toBeVisible();
  expect(await isClipped(long)).toBe(true);
  expect(await isClipped(short)).toBe(false);

  await long.tap();
  const ask = page.getByRole("dialog", { name: `Send “${tooLong[1]}” to widgets#10?` });
  await expect(ask).toContainText(tooLong[1]);
  await expect(ask).toContainText(rerun);
  await expect(ask.getByRole("button", { name: "Send" })).toBeFocused();
  await expect(page.getByRole("tooltip")).toHaveCount(0);
  const box = await ask.boundingBox();
  expect(box!.x).toBeGreaterThanOrEqual(0);
  expect(box!.x + box!.width).toBeLessThanOrEqual(390);
  await ask.getByRole("button", { name: "Cancel" }).tap();
  await expect(ask).toBeHidden();
  await expect(long).toBeFocused();
  await expect(c0.getByText(/^Sending/)).toHaveCount(0);

  await long.tap();
  const d = (await ask.boundingBox())!;
  const age = (await c0.locator(".nc-age").boundingBox())!;
  if (age.y + age.height <= d.y || age.y >= d.y + d.height) await c0.locator(".nc-age").tap();
  else {
    const tele = (await page.locator(".tele").boundingBox())!;
    await page.touchscreen.tap(tele.x + 4, tele.y + tele.height / 2);
  }
  await expect(ask).toBeHidden();

  await long.tap();
  await ask.getByRole("button", { name: "Send" }).tap();
  await expect(c0.getByText(`Sending “${tooLong[1]}” to widgets#10`)).toBeVisible();
  await c0.getByRole("button", { name: /^Undo reply/ }).tap();
  expect(posts).toEqual([]);

  await short.tap();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(c0.getByText(`Sending “${tooLong[0]}” to widgets#10`)).toBeVisible();
});

const wide = [`${"✅".repeat(55)} East`, `${"✅".repeat(55)} West`] as const;

async function serveWide(page: Page): Promise<Request[]> {
  const body = [`**ACTION NEEDED:** reply "${wide[0]}" or "${wide[1]}", here: https://github.com/acme/widgets/pull/80`, "", `- "${wide[0]}": the worker deploys East`, `- "${wide[1]}": the worker deploys West`].join("\n");
  await page.route(/\/api\/msg\/m0$/, (route) => route.fulfill({ status: 200, json: { body, from: "worker-0" } }));
  const cards = gateCards(1);
  cards[0] = { ...cards[0]!, options: [...wide] };
  return serveCards(page, cards);
}

test("shows the whole of a valid 60-character answer cut short in a 260 px dock, and sends it exactly", async ({ page, isMobile }) => {
  expect(wide.map((w) => [...w].length)).toEqual([60, 60]);
  const posts = await serveWide(page);
  await slot(page, 260);
  const c0 = card(page, "c0");
  const first = c0.getByRole("button", { name: `${wide[0]}, reply to c0 widgets#10` });
  await expect(first).toBeVisible();
  expect(await isClipped(first)).toBe(true);
  if (isMobile) {
    await first.tap();
    const ask = page.getByRole("dialog", { name: `Send “${wide[0]}” to widgets#10?` });
    await expect(ask).toContainText(wide[0]);
    await expect(ask).toContainText("the worker deploys East");
    await ask.getByRole("button", { name: "Send" }).tap();
  } else {
    await first.hover();
    const tip = page.getByRole("tooltip");
    await expect(tip).toContainText(wide[0]);
    await expect(tip).toContainText("the worker deploys East");
    await first.click();
  }
  await expect(c0.getByText(`Sending “${wide[0]}” to widgets#10`)).toBeVisible();
  await expect.poll(() => posts.map((p) => p.postDataJSON().text), { timeout: 8000 }).toEqual([wide[0]]);
});

test("lists a valid 60-character answer whole beside its consequence in the full message", async ({ page }) => {
  await serveWide(page);
  await slot(page, 360);
  await card(page, "c0").getByRole("button", { name: "More for c0 widgets#10" }).click();
  await page.getByRole("menuitem", { name: "Full message for c0 widgets#10" }).click();
  const opts = page.getByRole("dialog", { name: "widgets#10" }).locator(".nc-dlg-opt");
  await expect(opts).toHaveCount(2);
  for (const [i, w] of wide.entries()) {
    const opt = opts.nth(i);
    await expect(opt.getByRole("button", { name: `${w}, reply to c0 widgets#10` })).toBeVisible();
    expect(await opt.locator(".nc-btn").evaluate((el) => el.scrollWidth <= el.clientWidth + 1 && el.scrollHeight <= el.clientHeight + 1)).toBe(true);
    const why = await opt.locator(".nc-dlg-why").boundingBox();
    expect(why!.width).toBeGreaterThan(60);
    await expect(opt.locator(".nc-dlg-why")).toContainText(i ? "the worker deploys West" : "the worker deploys East");
  }
});

test("opens the full message for a card", async ({ page }) => {
  await page.route(/\/api\/msg\/m0$/, (route) => route.fulfill({ status: 200, json: { body: "The whole ask, word for word.", from: "worker-0" } }));
  await page.route(/\/api\/cards\/c0\/context$/, (route) => route.fulfill({ status: 200, json: { thread: "worker-0", message: "Last thing the thread said." } }));
  await serveCards(page, gateCards(1));
  const more = card(page, "c0").getByRole("button", { name: "More for c0 widgets#10" });
  await more.click();
  await page.getByRole("menuitem", { name: "Full message for c0 widgets#10" }).click();
  const dialog = page.getByRole("dialog", { name: "widgets#10" });
  await expect(dialog.getByText("The whole ask, word for word.")).toBeVisible();
  await expect(dialog.getByText("Last thing the thread said.")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(more).toBeFocused();
});

test("shows the tile's whole title in the full message and keeps the message readable on a short screen", async ({ page }) => {
  await page.route(/\/api\/msg\/m0$/, (route) => route.fulfill({ status: 200, json: { body: "The whole ask, word for word.", from: "worker-0" } }));
  const title = "Ship the docs fix once the canary has run in every region and the dashboards stay green ".repeat(3).trim();
  const cards = gateCards(1);
  cards[0] = { ...cards[0]!, label: `widgets#10: ${title}` };
  await serveCards(page, cards);
  await page.setViewportSize({ width: 390, height: 320 });
  const read = card(page, "c0").getByRole("button", { name: "Read full message" });
  await expect(read.getByText("Read", { exact: true })).toBeVisible();
  await read.click();
  const dialog = page.getByRole("dialog", { name: `widgets#10 ${title}` });
  await expect(dialog.getByRole("heading", { level: 2 })).toHaveText(title);
  const body = dialog.locator(".fm-layout");
  expect((await body.evaluate((el) => el.clientHeight))).toBeGreaterThan(100);
  await expect(dialog.getByText("The whole ask, word for word.")).toBeAttached();
});

const findings = Array.from({ length: 40 }, (_, i) => `Finding ${i + 1}: region ${i + 1} drained its queue while the canary held.`);

async function serveFullMessages(page: Page): Promise<Request[]> {
  const posts: Request[] = [];
  const [merge, blocker, exception] = [gateCards(1)[0]!, gateCards(2)[1]!, processException()];
  const readiness = { checks: "passing", mergeStateStatus: "CLEAN", reviewDecision: "APPROVED" };
  const ticket = (n: number, extra: Record<string, unknown> = {}) => ({
    thread: `thread-${n - 10}`, label: `widgets#${n}`, issue: `acme/widgets#${n}`, repo: "acme/widgets", title: `Ticket ${n}`, status: "running", done: false, workers: [], ...extra,
  });
  const state = {
    ...boardState([
      { ...merge, text: "Merge #80 at d4db97c?" },
      { ...blocker, kind: "blocker", text: "CI is red on the exporter. Retry the run, or drop the ticket?", options: ["retry", "drop"] },
      { ...exception, id: "c2", handle: "m2" },
    ]),
    tree: [ticket(10, { pr: { url: "https://github.com/acme/widgets/pull/80", number: 80, state: "open", verdict: "ready", readiness } }), ticket(11), ticket(14)],
  };
  const bodies: Record<string, string> = {
    m0: [...findings, '- "merge": ships the exporter fix once [the canary run](https://ci.example.test/runs/7) is green, then closes the ticket', '- "hold": waits for [[ticket:widgets#14]] to land first'].join("\n\n"),
    m1: ["The exporter job timed out twice.", '- "retry": runs the exporter job again on the same commit', '- "drop": closes the ticket and [its branch](https://ci.example.test/branches/7) for good'].join("\n\n"),
    m2: findings.join("\n\n"),
  };
  await serveBoard(page, state);
  await holdStream(page, state);
  await page.route(/\/api\/msg\/m\d$/, (route) => route.fulfill({ status: 200, json: { body: bodies[route.request().url().slice(-2)], from: "worker-0" } }));
  await page.route(/\/api\/cards\/[^/]+\/context$/, (route) => route.fulfill({ status: 200, json: { thread: "worker-0", message: "" } }));
  await page.route(/\/api\/cards\/[^/]+\/answer$/, async (route) => {
    posts.push(route.request());
    await route.fulfill({ status: 200, json: { ok: true } });
  });
  await page.goto("./");
  await expandDecisions(page);
  return posts;
}

async function openFull(page: Page, id: string): Promise<Locator> {
  await card(page, id).getByRole("button", { name: id === "c2" ? "Review exception" : /^(Open|Read) full message$/ }).click();
  const dialog = page.locator("dialog.fm-dlg:not([data-leaving])");
  await expect(dialog).toBeVisible();
  await expect(dialog.getByText("Loading message…")).toHaveCount(0);
  await settled(dialog);
  return dialog;
}

const settled = (l: Locator) =>
  l.evaluate(async (el) => {
    await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
    await Promise.all(el.getAnimations({ subtree: true }).map((a) => a.finished.catch(() => null)));
  });

const scrolls = (l: Locator) => l.evaluate((el) => el.scrollHeight > el.clientHeight + 1 && getComputedStyle(el).overflowY !== "visible");

for (const size of [{ width: 390, height: 844 }, { width: 412, height: 915 }, { width: 899, height: 800 }]) {
  for (const [id, kind, last] of [["c0", "a card with answers", "hold, reply to c0 widgets#10"], ["c2", "an exception", "Deny"]] as const) {
    test(`at ${size.width} by ${size.height} the full message of ${kind} is one scroll with nothing pinned over it`, async ({ page }) => {
      await page.setViewportSize(size);
      await serveFullMessages(page);
      const dialog = await openFull(page, id);
      const [layout, reader, dock] = [".fm-layout", ".fm-reader", ".fm-dock"].map((s) => dialog.locator(s)) as [Locator, Locator, Locator];
      expect(await scrolls(layout)).toBe(true);
      expect(await scrolls(reader)).toBe(false);
      expect(await scrolls(dock)).toBe(false);
      const box = (await layout.boundingBox())!;
      await expect(dialog.getByText(findings[0]!)).toBeInViewport();
      await expect(dock).not.toBeInViewport();

      await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
      await page.mouse.wheel(0, 20_000);
      const bottom = async (l: Locator) => l.evaluate((el) => el.getBoundingClientRect().bottom);
      await expect.poll(async () => Math.abs((await bottom(dock)) - (await bottom(layout)))).toBeLessThanOrEqual(1);
      await expect(dialog.getByRole("button", { name: last })).toBeInViewport({ ratio: 1 });
      const d = (await dock.boundingBox())!;
      expect(d.y).toBeGreaterThanOrEqual((await bottom(reader)) - 0.5);
      await page.mouse.move(d.x + d.width / 2, d.y + d.height / 2);
      await page.mouse.wheel(0, -20_000);
      await expect(dialog.getByText(findings[0]!)).toBeInViewport();
    });
  }
}

test("on a phone a thread's oversized last message scrolls with the rest of the full message", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.route(/\/api\/msg\/m0$/, (route) => route.fulfill({ status: 200, json: { body: "The whole ask, word for word.", from: "worker-0" } }));
  await page.route(/\/api\/cards\/c0\/context$/, (route) => route.fulfill({ status: 200, json: { thread: "worker-0", message: `${"The exporter drained another queue.\n".repeat(5000)}Done.` } }));
  await serveCards(page, gateCards(1));
  const dialog = await openFull(page, "c0");
  const quote = dialog.locator("pre.fm-quote");
  await expect(quote).toContainText("Done.");
  expect(await scrolls(quote)).toBe(false);
  expect(await scrolls(dialog.locator(".fm-layout"))).toBe(true);
});

test("at 900 px the full message keeps Your call beside the message", async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 800 });
  await serveFullMessages(page);
  const dialog = await openFull(page, "c0");
  const reader = dialog.locator(".fm-reader");
  expect(await scrolls(reader)).toBe(true);
  await reader.hover();
  await page.mouse.wheel(0, 20_000);
  await expect(dialog.getByText(findings.at(-1)!)).toBeInViewport();
  await expect(dialog.getByRole("button", { name: "merge, reply to c0 widgets#10" })).toBeInViewport({ ratio: 1 });
  const [r, d] = [(await reader.boundingBox())!, (await dialog.locator(".fm-dock").boundingBox())!];
  expect(d.x).toBeGreaterThanOrEqual(r.x + r.width - 0.5);
});

for (const size of [{ width: 390, height: 844 }, { width: 1280, height: 800 }]) {
  test.describe(`at ${size.width} by ${size.height}`, () => {
    test.use({ viewport: size });

    const press = async (page: Page, x: number, y: number) => {
      await page.mouse.move(x, y);
      await page.mouse.down();
      await settled(page.locator("dialog.fm-dlg"));
      await page.mouse.up();
    };

    test("a held press anywhere on an answer in the full message sends that answer", async ({ page, isMobile }) => {
      test.slow();
      const posts = await serveFullMessages(page);
      const spots = [
        ["c0", "hold", "why"], ["c0", "merge", "why"], ["c1", "retry", "why"], ["c1", "drop", "why"],
        ["c0", "merge", "left"], ["c0", "merge", "right"], ["c0", "merge", "top"], ["c0", "merge", "bottom"],
      ] as const;
      for (const [id, answer, spot] of spots) {
        await test.step(`${answer} on ${id}, ${spot}`, async () => {
          const dialog = await openFull(page, id);
          const opt = dialog.locator(".fm-opt").filter({ has: page.locator(`[data-answer="${answer}"]`) });
          await expect(opt).toHaveAttribute("data-fate", { merge: "main", hold: "hold", retry: "worker", drop: "drop" }[answer]);
          if (answer === "merge") await expect(opt).toHaveAttribute("data-case", "ready");
          await opt.scrollIntoViewIfNeeded();
          const why = await opt.locator(".fm-why").evaluate((el) => {
            const range = document.createRange();
            range.selectNodeContents(el.firstChild!);
            const r = range.getClientRects()[0]!;
            return { x: r.x + 12, y: r.y + r.height / 2 };
          });
          const b = (await opt.boundingBox())!;
          const at = {
            why, left: { x: b.x + 1, y: b.y + b.height / 2 }, right: { x: b.x + b.width - 1, y: b.y + b.height / 2 },
            top: { x: b.x + b.width / 2, y: b.y + 1 }, bottom: { x: b.x + b.width / 2, y: b.y + b.height - 1 },
          }[spot];
          if (isMobile && spot === "why" && answer === "retry") await page.touchscreen.tap(at.x, at.y);
          else await press(page, at.x, at.y);
          await expect(dialog).toHaveCount(0);
          await card(page, id).getByRole("button", { name: `Undo reply “${answer}” to ${id}` }).click();
          await expect(card(page, id).getByText(/^Sending/)).toHaveCount(0);
        });
      }
      expect(posts).toEqual([]);
    });

    test("a link or button in an answer's description acts on its own", async ({ page, context }) => {
      await context.route("https://ci.example.test/**", (route) => route.fulfill({ status: 200, contentType: "text/html", body: "run" }));
      const posts = await serveFullMessages(page);
      for (const [id, name, url] of [["c0", "the canary run", "https://ci.example.test/runs/7"], ["c1", "its branch", "https://ci.example.test/branches/7"]] as const) {
        const dialog = await openFull(page, id);
        const link = dialog.locator(".fm-why").getByRole("link", { name });
        await link.scrollIntoViewIfNeeded();
        const b = (await link.boundingBox())!;
        const popup = page.waitForEvent("popup");
        await press(page, b.x + 6, b.y + 6);
        await expect(await popup).toHaveURL(url);
        await (await popup).close();
        await expect(dialog).toBeVisible();
        await page.keyboard.press("Escape");
        await expect(dialog).toHaveCount(0);
      }
      const dialog = await openFull(page, "c0");
      const chip = dialog.locator(".fm-why").getByRole("button", { name: "Show widgets#14 in Issues in progress" });
      await chip.scrollIntoViewIfNeeded();
      const b = (await chip.boundingBox())!;
      await press(page, b.x + b.width / 2, b.y + b.height / 2);
      await expect(dialog).toHaveCount(0);
      await expect(pane(page, "issues").locator('.ix-row[data-thread="thread-4"] .ix-t')).toBeFocused();
      await expect(page.getByText(/^Sending/)).toHaveCount(0);
      expect(posts).toEqual([]);
    });
  });
}

test("opens the full message from the card's own button on a short card", async ({ page }) => {
  await page.route(/\/api\/msg\/m0$/, (route) => route.fulfill({ status: 200, json: { body: "The whole ask, word for word.", from: "worker-0" } }));
  await serveCards(page, gateCards(1));
  const full = card(page, "c0").getByRole("button", { name: "Open full message" });
  await expect(full).toBeVisible();
  await expect(full).toHaveAttribute("aria-haspopup", "dialog");
  await full.click();
  const dialog = page.getByRole("dialog", { name: "widgets#10" });
  await expect(dialog.getByText("The whole ask, word for word.")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(full).toBeFocused();
});

test("Escape from the full message over the drawer returns to the drawer's button", async ({ page }) => {
  await page.route(/\/api\/msg\/m0$/, (route) => route.fulfill({ status: 200, json: { body: "The whole ask, word for word.", from: "worker-0" } }));
  await serveCards(page, gateCards(1));
  await card(page, "c0").locator(".nc-title").click();
  const drawer = page.locator(".insp[role=dialog]");
  await expect(drawer).toBeVisible();
  const full = drawer.getByRole("button", { name: "Full message for card c0 widgets#10" });
  await full.click();
  const dialog = page.locator("dialog.nc-dlg");
  await expect(dialog.getByText("The whole ask, word for word.")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(drawer).toBeVisible();
  await expect(full).toBeFocused();
});

test("shows the full message in view when the browser has no showModal", async ({ page }) => {
  await page.addInitScript(() => {
    Reflect.deleteProperty(HTMLDialogElement.prototype, "showModal");
  });
  await page.route(/\/api\/msg\/m0$/, (route) => route.fulfill({ status: 200, json: { body: "The whole ask, word for word.", from: "worker-0" } }));
  await serveCards(page, gateCards(1));
  await page.evaluate(() => {
    const drop = (rules: CSSRuleList, owner: CSSStyleSheet | CSSGroupingRule) => {
      for (let i = rules.length - 1; i >= 0; i--) {
        const rule = rules[i];
        if (rule instanceof CSSStyleRule && rule.selectorText.includes(":modal")) owner.deleteRule(i);
        else if (rule instanceof CSSGroupingRule) drop(rule.cssRules, rule);
      }
    };
    for (const sheet of document.styleSheets) drop(sheet.cssRules, sheet);
  });
  await card(page, "c0").locator(".nc-title").click();
  const drawer = page.locator(".insp[role=dialog]");
  await drawer.getByRole("button", { name: "Full message for card c0 widgets#10" }).click();
  await expect(drawer).toHaveCount(0);
  const dialog = page.locator("dialog.nc-dlg");
  await expect(dialog).toHaveAttribute("data-fallback", "");
  await expect(dialog).toHaveCSS("position", "fixed");
  await expect(dialog.getByText("The whole ask, word for word.")).toBeInViewport();
  await dialog.getByRole("button", { name: "Close" }).click();
  await expect(dialog).toHaveCount(0);
  await expect(card(page, "c0")).toBeFocused();
});

test("gives the card's Full message a 44px target on the phone", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  await serveCards(page, gateCards(1));
  const full = card(page, "c0").getByRole("button", { name: "Open full message" });
  await expect(full).toBeVisible();
  const box = await full.boundingBox();
  expect(box && box.width >= 44 && box.height >= 44).toBe(true);
});

const tipOf = (page: Page, id: string) => card(page, id).locator(".icon-btn-wrap:has(> .nc-rep) > .icon-btn-tip");

test("draws the card's Full message and reply as icons with a tooltip on hover and keyboard focus", async ({ page, isMobile }) => {
  test.skip(isMobile, "hovers with a mouse");
  await serveCards(page, gateCards(1));
  const fullBtn = card(page, "c0").getByRole("button", { name: "Open full message" });
  await expect(fullBtn.locator(".icon-btn-text")).toBeHidden();
  await fullBtn.hover();
  await expect(card(page, "c0").locator(".icon-btn-wrap:has(> .nc-full) > .icon-btn-tip")).toHaveText("Open full message");
  const icon = card(page, "c0").getByRole("button", { name: /^Reply in your own words to / });
  const tip = tipOf(page, "c0");
  await expect(icon).toBeVisible();
  await expect(tip).toBeHidden();
  const box = await icon.boundingBox();
  expect(box && Math.round(box.width)).toBe(32);
  await icon.hover();
  await expect(tip).toBeVisible();
  await expect(tip).toHaveText("Reply in your own words to c0 widgets#10");
  await page.mouse.move(0, 0);
  await expect(tip).toBeHidden();
  await icon.focus();
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Tab");
  await expect(icon).toBeFocused();
  await expect(tip).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(tip).toBeHidden();
  await expect(icon).toBeFocused();
});

const threadCards = (count: number) => gateCards(count).map((c, i) => ({ ...c, link: `https://app.t3.codes/threads/p/t${i}` }));

test("draws the card's open-thread link as an icon beside Full message, with a tooltip on hover and keyboard focus", async ({ page, isMobile }) => {
  test.skip(isMobile, "hovers with a mouse");
  await serveCards(page, threadCards(1));
  const c0 = card(page, "c0");
  const open = c0.getByRole("link", { name: "Open thread widgets#10 for c0" });
  const tip = c0.locator(".icon-btn-wrap:has(> .nc-thr) > .icon-btn-tip");
  await expect(open).toHaveAttribute("href", "https://app.t3.codes/threads/p/t0");
  await expect(open.locator(".icon-btn-text")).toBeHidden();
  const [o, f] = await Promise.all([open.boundingBox(), c0.getByRole("button", { name: "Open full message" }).boundingBox()]);
  expect(Math.round(o!.width)).toBe(32);
  expect(Math.abs(o!.y - f!.y)).toBeLessThan(2);
  expect(o!.x).toBeGreaterThan(f!.x);
  await expect(tip).toBeHidden();
  await open.hover();
  await expect(tip).toHaveText("Open the thread");
  await page.mouse.move(0, 0);
  await expect(tip).toBeHidden();
  await open.focus();
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Tab");
  await expect(open).toBeFocused();
  await expect(tip).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(tip).toBeHidden();
  await fromMenu(page, "Show text labels");
  await expect(open.locator(".icon-btn-text")).toHaveText("Open the thread");
  await open.hover();
  await expect(open).toHaveCSS("text-decoration-line", "none");
});

test("keeps a long worker name on the open-thread icon inside a narrow card", async ({ page }) => {
  const worker = { thread: "w-0", label: "storefront-checkout-service#1234 PR 12/14 follow-up", link: null, gate: "merge" };
  await serveCards(page, threadCards(1).map((c) => ({ ...c, worker })));
  await page.setViewportSize({ width: 320, height: 700 });
  await fromMenu(page, "Show text labels");
  const c0 = card(page, "c0");
  const open = c0.getByRole("link", { name: `Open thread ${worker.label} for c0` });
  const text = open.locator(".icon-btn-text");
  await expect(text).toBeVisible();
  const [o, tile] = await Promise.all([open.boundingBox(), c0.boundingBox()]);
  expect(o!.x + o!.width).toBeLessThanOrEqual(tile!.x + tile!.width);
  expect(await text.evaluate((el) => el.scrollWidth > el.clientWidth)).toBe(true);
  const scroller = page.locator('[data-pane="needs"] .pane-body');
  expect(await scroller.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0);
});

test("gives the card's open-thread icon a 44px target on the phone", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  await serveCards(page, threadCards(1));
  const open = card(page, "c0").getByRole("link", { name: "Open thread widgets#10 for c0" });
  await expect(open).toBeVisible();
  const box = await open.boundingBox();
  expect(box && box.width >= 44 && box.height >= 44).toBe(true);
});

test("Escape over a hovered tooltip hides it and still reaches the board, and a click on it opens nothing", async ({ page, isMobile }) => {
  test.skip(isMobile, "hovers with a mouse");
  await serveCards(page, gateCards(1));
  const icon = card(page, "c0").getByRole("button", { name: /^Reply in your own words to / });
  const tip = tipOf(page, "c0");
  const answer = card(page, "c0").getByRole("button", { name: "merge, reply to c0 widgets#10" });
  await answer.focus();
  await icon.hover();
  await expect(tip).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(tip).toBeHidden();
  await expect(answer).not.toBeFocused();
  await page.mouse.move(0, 0);
  await icon.hover();
  await expect(tip).toBeVisible();
  await tip.click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(card(page, "c0").getByRole("textbox")).toHaveCount(0);
});

test("puts the tooltip below the button when the pane's top edge would clip it", async ({ page, isMobile }) => {
  test.skip(isMobile, "hovers with a mouse");
  await serveCards(page, gateCards(20));
  await showAll(page);
  const body = page.locator('[data-pane="needs"] .pane-body');
  const icon = card(page, "c4").getByRole("button", { name: /^Reply in your own words to / });
  await icon.evaluate((el) => {
    const scroller = el.closest(".pane-body") as HTMLElement;
    scroller.scrollTop += el.getBoundingClientRect().top - scroller.getBoundingClientRect().top - 4;
  });
  await icon.hover();
  const tip = tipOf(page, "c4");
  await expect(tip).toBeVisible();
  const [t, b, area] = await Promise.all([tip.boundingBox(), icon.boundingBox(), body.boundingBox()]);
  expect(t && b && t.y).toBeGreaterThanOrEqual(b!.y + b!.height);
  expect(t && area && t.y + t.height).toBeLessThanOrEqual(area!.y + area!.height);
});

test("moves an open tooltip below the button when the pane scrolls it to the top edge", async ({ page, isMobile }) => {
  test.skip(isMobile, "uses a desktop keyboard");
  await serveCards(page, gateCards(20));
  await showAll(page);
  const body = page.locator('[data-pane="needs"] .pane-body');
  const icon = card(page, "c4").getByRole("button", { name: /^Reply in your own words to / });
  await icon.focus();
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Tab");
  await expect(icon).toBeFocused();
  const tip = tipOf(page, "c4");
  await expect(tip).toBeVisible();
  await icon.evaluate((el) => {
    const scroller = el.closest(".pane-body") as HTMLElement;
    scroller.scrollTop += el.getBoundingClientRect().top - scroller.getBoundingClientRect().top - 4;
  });
  await expect(card(page, "c4").locator(".icon-btn-wrap:has(> .nc-rep)")).toHaveAttribute("data-tip", "below");
  const [t, area] = await Promise.all([tip.boundingBox(), body.boundingBox()]);
  expect(t && area && t.y).toBeGreaterThanOrEqual(area!.y);
});

test("hides a focused button's tooltip once the pane scrolls the button out of view", async ({ page, isMobile }) => {
  test.skip(isMobile, "uses a desktop keyboard");
  await serveCards(page, gateCards(20));
  await showAll(page);
  const icon = card(page, "c4").getByRole("button", { name: /^Reply in your own words to / });
  await icon.focus();
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Tab");
  await expect(tipOf(page, "c4")).toBeVisible();
  await icon.evaluate((el) => {
    const scroller = el.closest(".pane-body") as HTMLElement;
    scroller.scrollTop += el.getBoundingClientRect().bottom - scroller.getBoundingClientRect().top + 2;
  });
  await expect(tipOf(page, "c4")).toBeHidden();
  await expect(icon).toBeFocused();
});

test("Escape in an open card menu closes the menu even over a hovered tooltip", async ({ page, isMobile }) => {
  test.skip(isMobile, "hovers with a mouse");
  await serveCards(page, gateCards(2));
  await card(page, "c0").getByRole("button", { name: "More for c0 widgets#10" }).click();
  const menu = page.getByRole("menu");
  await expect(menu).toBeVisible();
  await card(page, "c1").getByRole("button", { name: /^Reply in your own words to / }).hover();
  await expect(tipOf(page, "c1")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(menu).toBeHidden();
  await expect(tipOf(page, "c1")).toBeHidden();
});

function menuCards(count: number) {
  return gateCards(count).map((c, i) => ({
    ...c,
    link: `https://app.t3.codes/threads/p/thread-${i}`,
    text: `**ACTION NEEDED:** reply "merge" to merge #${i + 80} at d4db97c, here: https://github.com/acme/widgets/pull/${i + 80}`,
  }));
}

async function hitsItself(item: Locator): Promise<boolean> {
  return item.evaluate((el) => {
    const r = el.getBoundingClientRect();
    const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
    return !!hit && (hit === el || el.contains(hit));
  });
}

test("draws a card's More menu over the pane, upward near its bottom, with every item clickable", async ({ page, isMobile }) => {
  test.skip(isMobile, "uses the desktop layout");
  await page.setViewportSize({ width: 1280, height: 800 });
  const posts = await serveCards(page, menuCards(6));
  await showAll(page);
  const scroller = page.locator('[data-pane="needs"] .pane-body');
  const last = card(page, "c5");
  const more = last.getByRole("button", { name: "More for c5 widgets#15" });
  await more.evaluate((el) => el.scrollIntoView({ block: "end" }));
  const top = await scroller.evaluate((el) => el.scrollTop);
  await more.click();
  const menu = page.getByRole("menu", { name: "More for c5 widgets#15" });
  await expect(menu).toBeVisible();
  const [btn, area] = await Promise.all([more.boundingBox(), scroller.boundingBox()]);
  expect(area!.y + area!.height - (btn!.y + btn!.height)).toBeLessThan(60);
  expect(await menu.evaluate((el) => el.parentElement === document.body)).toBe(true);
  const box = (await menu.boundingBox())!;
  expect(box.y + box.height).toBeLessThanOrEqual(btn!.y);
  expect(box.y).toBeGreaterThanOrEqual(0);
  const items = menu.getByRole("menuitem");
  await expect(items).toHaveText(["Full message", "Review PR #85", "Open the thread", "Reply in your own words", "Discuss this card", "Snooze 1 hour", "Snooze 4 hours", "Snooze until tomorrow", "Snooze until…", "Dismiss"].map((t) => new RegExp(t)));
  for (const item of await items.all()) expect(await hitsItself(item)).toBe(true);
  await page.getByRole("menuitem", { name: "Dismiss c5 widgets#15" }).click();
  const undo = last.getByRole("button", { name: "Undo dismiss of c5" });
  await expect(undo).toBeFocused();
  await expect(undo).toBeInViewport({ ratio: 1 });
  expect(await scroller.evaluate((el) => el.scrollTop)).toBe(top);
  await undo.click();
  expect(posts).toEqual([]);
});

test("opens a card's More menu downward when the room below holds it", async ({ page, isMobile }) => {
  test.skip(isMobile, "uses the desktop layout");
  await serveCards(page, menuCards(6));
  await page.locator('[data-pane="needs"]').evaluate((p) => {
    (p as HTMLElement).style.height = "600px";
  });
  const more = card(page, "c0").getByRole("button", { name: "More for c0 widgets#10" });
  await more.click();
  const box = (await page.getByRole("menu", { name: "More for c0 widgets#10" }).boundingBox())!;
  expect(box.y).toBeGreaterThanOrEqual((await more.boundingBox())!.y);
});

test("closes a card's More menu once a shrinking pane hides its button", async ({ page, isMobile }) => {
  test.skip(isMobile, "uses the desktop layout");
  await serveCards(page, menuCards(6));
  await showAll(page);
  const scroller = page.locator('[data-pane="needs"] .pane-body');
  const more = card(page, "c5").getByRole("button", { name: "More for c5 widgets#15" });
  await more.evaluate((el) => el.scrollIntoView({ block: "end" }));
  await more.focus();
  await page.keyboard.press("Enter");
  const menu = page.getByRole("menu", { name: "More for c5 widgets#15" });
  await expect(menu.getByRole("menuitem").first()).toBeFocused();
  const top = await scroller.evaluate((el) => el.scrollTop);
  await scroller.evaluate((el) => {
    (el as HTMLElement).style.maxHeight = "20px";
  });
  await expect(menu).toBeHidden();
  await expect(more).toBeFocused();
  expect(await scroller.evaluate((el) => el.scrollTop)).toBe(top);
});

test("brings a scrolled-away More button back into view when the keyboard opens its menu", async ({ page, isMobile }) => {
  test.skip(isMobile, "uses a desktop keyboard");
  await serveCards(page, menuCards(6));
  const scroller = page.locator('[data-pane="needs"] .pane-body');
  const more = card(page, "c0").getByRole("button", { name: "More for c0 widgets#10" });
  await more.focus();
  await scroller.evaluate((el) => {
    el.scrollTop = el.scrollHeight;
  });
  await page.keyboard.press("ArrowDown");
  const menu = page.getByRole("menu", { name: "More for c0 widgets#10" });
  await expect(menu.getByRole("menuitem").first()).toBeFocused();
  const [m, b, area] = await Promise.all([menu.boundingBox(), more.boundingBox(), scroller.boundingBox()]);
  expect(b!.y + b!.height).toBeGreaterThan(area!.y);
  expect(b!.y).toBeLessThan(area!.y + area!.height);
  expect(m!.y).toBeGreaterThan(0);
});

test("keeps the labelled quick actions inside a narrow card", async ({ page }) => {
  await serveCards(page, gateCards(1));
  await page.setViewportSize({ width: 320, height: 700 });
  await fromMenu(page, "Show text labels");
  const c0 = card(page, "c0");
  await expect(c0.getByRole("button", { name: "Reply in your own words to c0 widgets#10" }).locator(".icon-btn-text")).toBeVisible();
  const [quick, tile] = await Promise.all([c0.locator(".nc-quick").boundingBox(), c0.boundingBox()]);
  expect(quick!.x + quick!.width).toBeLessThanOrEqual(tile!.x + tile!.width);
  const scroller = page.locator('[data-pane="needs"] .pane-body');
  expect(await scroller.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0);
});

test("opens the reply box from the card's reply icon", async ({ page }) => {
  await serveCards(page, gateCards(1));
  const c0 = card(page, "c0");
  const reply = c0.getByRole("button", { name: "Reply in your own words to c0 widgets#10" });
  const full = c0.getByRole("button", { name: "Open full message" });
  const [r, f] = await Promise.all([reply.boundingBox(), full.boundingBox()]);
  expect(Math.abs(r!.y - f!.y)).toBeLessThan(2);
  expect(r!.x).toBeGreaterThan(f!.x);
  await reply.click();
  await expect(c0.getByRole("textbox", { name: "Reply to c0 widgets#10" })).toBeFocused();
});

test("labels Full message and the reply icon once text labels are on, after a reload too", async ({ page }) => {
  await serveCards(page, gateCards(1));
  const full = card(page, "c0").getByRole("button", { name: "Open full message" }).locator(".icon-btn-text");
  const reply = card(page, "c0").getByRole("button", { name: "Reply in your own words to c0 widgets#10" }).locator(".icon-btn-text");
  await expect(full).toBeHidden();
  await expect(reply).toBeHidden();
  await expect(await menuItem(page, "Show text labels")).toHaveAttribute("aria-checked", "false");
  await fromMenu(page, "Show text labels");
  await expect(await menuItem(page, "Show text labels")).toHaveAttribute("aria-checked", "true");
  await page.keyboard.press("Escape");
  await expect(full).toBeVisible();
  await expect(full).toHaveText("Full message");
  await expect(reply).toBeVisible();
  await page.reload();
  await expect(page.locator("html")).toHaveAttribute("data-labels", "on");
  await expect(await menuItem(page, "Show text labels")).toHaveAttribute("aria-checked", "true");
  await page.keyboard.press("Escape");
  await expect(card(page, "c0").getByRole("button", { name: "Open full message" }).locator(".icon-btn-text")).toBeVisible();
  await expect(card(page, "c0").getByRole("button", { name: "Reply in your own words to c0 widgets#10" }).locator(".icon-btn-text")).toBeVisible();
});

test("keeps a long tooltip inside a narrow pane, wrapped", async ({ page, isMobile }) => {
  test.skip(isMobile, "uses a desktop keyboard");
  const long = gateCards(1).map((c) => ({ ...c, repo: "acme/an-extremely-long-repository-name-for-tooltips", label: "an-extremely-long-repository-name-for-tooltips#10" }));
  await serveCards(page, long);
  await slot(page, 300);
  const more = card(page, "c0").getByRole("button", { name: /^More for / });
  await more.focus();
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Tab");
  await expect(more).toBeFocused();
  const tip = more.locator("xpath=..").locator(".icon-btn-tip");
  await expect(tip).toBeVisible();
  const [t, area] = await Promise.all([tip.boundingBox(), page.locator('[data-pane="needs"] .pane-body').boundingBox()]);
  expect(t!.x).toBeGreaterThanOrEqual(area!.x);
  expect(t!.x + t!.width).toBeLessThanOrEqual(area!.x + area!.width);
  expect(t!.height).toBeGreaterThan(20);
});

test("puts a wrapped tooltip below the button when its height would not fit above", async ({ page, isMobile }) => {
  test.skip(isMobile, "uses a desktop keyboard");
  const long = gateCards(6).map((c) => ({ ...c, repo: "acme/an-extremely-long-repository-name-for-tooltips", label: `an-extremely-long-repository-name-for-tooltips#${c.id}` }));
  await serveCards(page, long);
  await slot(page, 300);
  const more = card(page, "c3").getByRole("button", { name: /^More for / });
  await more.evaluate((el) => {
    const scroller = el.closest(".pane-body") as HTMLElement;
    scroller.scrollTop += el.getBoundingClientRect().top - scroller.getBoundingClientRect().top - 34;
  });
  await more.focus();
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Tab");
  const tip = more.locator("xpath=..").locator(".icon-btn-tip");
  await expect(tip).toBeVisible();
  const [t, area] = await Promise.all([tip.boundingBox(), page.locator('[data-pane="needs"] .pane-body').boundingBox()]);
  expect(t!.height).toBeGreaterThan(32);
  expect(t!.y).toBeGreaterThanOrEqual(area!.y);
});

test("keeps a wrapped tooltip above the button in a short pane when it just fits", async ({ page, isMobile }) => {
  test.skip(isMobile, "uses a desktop keyboard");
  const long = gateCards(8).map((c) => ({ ...c, repo: "acme/an-extremely-long-repository-name-for-tooltips", label: `an-extremely-long-repository-name-for-tooltips#${c.id}` }));
  await serveCards(page, long);
  await page.locator('[data-pane="needs"]').evaluate((p) => {
    (p as HTMLElement).style.width = "300px";
    (p as HTMLElement).style.height = "120px";
  });
  const more = card(page, "c3").getByRole("button", { name: /^More for / });
  await more.focus();
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Tab");
  await expect(more).toBeFocused();
  await more.evaluate((el) => {
    const body = el.closest(".pane-body") as HTMLElement;
    body.scrollTop += el.getBoundingClientRect().top - body.getBoundingClientRect().top - 45;
  });
  const tip = more.locator("xpath=..").locator(".icon-btn-tip");
  await expect(tip).toBeVisible();
  const [t, area] = await Promise.all([tip.boundingBox(), page.locator('[data-pane="needs"] .pane-body').boundingBox()]);
  expect(t!.height).toBeGreaterThan(32);
  expect(t!.y).toBeGreaterThanOrEqual(area!.y);
  expect(t!.y + t!.height).toBeLessThanOrEqual(area!.y + area!.height);
});

async function slot(page: Page, width: number) {
  await page.locator('[data-pane="needs"]').evaluate((el, w) => {
    (el as HTMLElement).style.width = `${w}px`;
  }, width);
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
}

const duplicate = ["Close #985 as duplicate of #982", "Launch anyway", "Hold"];

function duplicateCards() {
  const cards = gateCards(2);
  cards[1] = {
    ...cards[1]!,
    label: "widgets#985: Retry the cache warmup",
    text: 'widgets#985 repeats widgets#982. Reply "Close #985 as duplicate of #982", "Launch anyway" or "Hold".',
    options: duplicate,
  };
  return cards;
}

type Face = { text: string; clipped: boolean; box: { x: number; y: number; r: number; b: number }; font: string; weight: string; bg: string; color: string };

async function faces(tile: Locator) {
  return tile.evaluate((el) => {
    const rect = (x: Element) => {
      const r = x.getBoundingClientRect();
      return { x: r.left, y: r.top, r: r.right, b: r.bottom };
    };
    const shown = [...el.querySelectorAll<HTMLElement>(".nc-opts > .nc-answer, .nc-opts > .nc-plus")].filter((x) => x.getClientRects().length > 0);
    const answers = shown.filter((x) => x.classList.contains("nc-answer")).map((x) => {
      const text = x.querySelector<HTMLElement>(".nc-opt-text")!;
      const css = getComputedStyle(x);
      return {
        text: text.innerText.replace(/\s+/g, " ").trim(),
        clipped: text.scrollHeight > text.clientHeight + 1 || text.scrollWidth > text.clientWidth + 1,
        box: rect(x),
        font: css.fontSize,
        weight: css.fontWeight,
        bg: css.backgroundColor,
        color: css.color,
      };
    });
    const tail = [...el.querySelectorAll<HTMLElement>(".nc-tail > *")].filter((x) => x.getClientRects().length > 0).map(rect);
    return { answers, controls: shown.map(rect), tail, act: rect(el.querySelector(".nc-act")!), tile: rect(el) };
  });
}

const meets = (a: Face["box"], b: Face["box"]) => a.x < b.r - 0.5 && b.x < a.r - 0.5 && a.y < b.b - 0.5 && b.y < a.b - 0.5;

async function expectWhole(tile: Locator, labels: readonly string[]) {
  const f = await faces(tile);
  expect(f.answers.map((a) => a.text)).toEqual([...labels]);
  for (const a of f.answers) expect(a.clipped, a.text).toBe(false);
  expectApart(f);
  return f;
}

function expectApart(f: Awaited<ReturnType<typeof faces>>) {
  const all = [...f.controls, ...f.tail];
  for (const [i, a] of all.entries()) {
    expect(a.x).toBeGreaterThanOrEqual(f.act.x - 0.5);
    expect(a.r).toBeLessThanOrEqual(f.act.r + 0.5);
    expect(a.r).toBeLessThanOrEqual(f.tile.r + 0.5);
    for (const b of all.slice(i + 1)) expect(meets(a, b)).toBe(false);
  }
}

test.describe("complete reply options", () => {
  for (const [w, h] of [
    [1440, 900],
    [1280, 800],
    [390, 844],
  ] as const) {
    test(`shows every duplicate answer whole, with equal weight, at ${w} px`, async ({ page, isMobile }) => {
      test.skip(isMobile !== (w === 390), w === 390 ? "phone width" : "desktop width");
      await page.setViewportSize({ width: w, height: h });
      await serveCards(page, duplicateCards());
      await expandDecisions(page);
      const tile = card(page, "c1");
      await expect(tile.getByRole("button", { name: `${duplicate[0]}, reply to c1 widgets#985` })).toBeVisible();
      for (const o of duplicate) await expect(tile.getByRole("button", { name: `${o}, reply to c1 widgets#985` })).toBeInViewport();
      await expect(tile.locator(".nc-plus")).toBeHidden();
      const f = await expectWhole(tile, duplicate);
      expect(f.answers[0]!.text).toContain("#985");
      expect(f.answers[0]!.text).toContain("#982");
      expect(new Set(f.answers.map((a) => `${a.font} ${a.weight} ${a.bg} ${a.color}`)).size).toBe(1);
      for (const a of f.answers) expect(a.box.b - a.box.y).toBeGreaterThanOrEqual(31.5);
      await expectWhole(card(page, "c0"), ["merge", "hold"]);
    });
  }

  test("wraps long common prefixes and unbroken strings whole at every width, clear of the age and More, and sends them exactly", async ({ page, isMobile }) => {
    test.skip(isMobile, "resizes a desktop viewport");
    await page.setViewportSize({ width: 2000, height: 1250 });
    const prefix = ["Deploy to us-east and keep the canary running in the East", "Deploy to us-east and keep the canary running in the West"];
    const unbroken = ["refuse-group-writable-cache-directories-on-every-worker", "Hold"];
    const cards = gateCards(3);
    cards[1] = { ...cards[1]!, text: "Pick the deploy region.", options: prefix };
    cards[2] = { ...cards[2]!, text: "Pick the cache policy.", options: unbroken };
    const posts = await serveCards(page, cards);
    await expect(page.getByText("Live", { exact: true })).toBeVisible();
    for (const width of [1800, 1100, 650, 440, 300, 260]) {
      await slot(page, width);
      for (const [id, labels] of [["c1", prefix], ["c2", unbroken]] as const) {
        await expect(card(page, id).locator(".nc-plus")).toBeHidden();
        const f = await expectWhole(card(page, id), labels);
        expect(f.tail.length).toBeGreaterThanOrEqual(2);
      }
    }
    await card(page, "c1").getByRole("button", { name: `${prefix[1]}, reply to c1 widgets#11` }).click();
    await card(page, "c2").getByRole("button", { name: `${unbroken[0]}, reply to c2 widgets#12` }).click();
    await expect.poll(() => posts.map((p) => [p.url().split("/").at(-2), p.postDataJSON().text]).sort(), { timeout: 8000 }).toEqual([
      ["c1", prefix[1]],
      ["c2", unbroken[0]],
    ]);
  });

  for (const [zoom, w, h] of [
    [200, 720, 450],
    [400, 360, 225],
  ] as const) {
    test.describe(`at ${zoom}% browser zoom of a 1440 by 900 window`, () => {
      test.use({ viewport: { width: w, height: h }, deviceScaleFactor: zoom / 100 });
      test("keeps the duplicate answers whole", async ({ page, isMobile }) => {
        test.skip(isMobile, "zooms a desktop window");
        await serveCards(page, duplicateCards());
        await showAll(page);
        expect(await page.evaluate(() => [window.innerWidth, window.devicePixelRatio])).toEqual([w, zoom / 100]);
        const tile = card(page, "c1");
        await tile.scrollIntoViewIfNeeded();
        await expect(tile.getByRole("button", { name: `${duplicate[2]}, reply to c1 widgets#985` })).toBeVisible();
        await expect(tile.locator(".nc-plus")).toBeHidden();
        await expectWhole(tile, duplicate);
        expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
      });
    });
  }

  for (const [name, options] of [
    ["eight long answers", Array.from({ length: 8 }, (_, i) => `Deploy option ${i + 1} to every region and keep the canary up`)],
    ["four answers that push the age and More onto a line of their own", Array.from({ length: 4 }, (_, i) => `Deploy East and notify on-call ${i + 1}`)],
  ] as const) {
    test(`keeps a row with ${name} whole inside the fitted pane at 1280 by 800`, async ({ page, isMobile }) => {
      test.skip(isMobile, "uses the desktop Dispatch layout");
      await page.setViewportSize({ width: 1280, height: 800 });
      const cards = gateCards(3);
      cards[0] = { ...cards[0]!, options: [...options] };
      await serveCards(page, cards);
      const tiles = page.locator('[data-pane="needs"] article.nc');
      await expect(tiles).toHaveCount(3);
      await expect(card(page, "c0").locator(".nc-answer").first()).toBeVisible();
      const body = page.locator('[data-pane="needs"] .pane-body');
      await expect
        .poll(async () => {
          const [b, t] = await Promise.all([body.boundingBox(), tiles.evaluateAll((els) => Math.max(...els.map((el) => el.getBoundingClientRect().bottom)))]);
          return t <= b!.y + b!.height + 1;
        })
        .toBe(true);
      expectApart(await faces(card(page, "c0")));
    });
  }

  const onCall = Array.from({ length: 4 }, (_, i) => `Deploy East and notify on-call ${i + 1}`);
  const needsBody = (page: Page) => page.locator('[data-pane="needs"] .pane-body');
  const insidePane = async (page: Page) => {
    const [b, t] = await Promise.all([needsBody(page).boundingBox(), page.locator('[data-pane="needs"] article.nc').evaluateAll((els) => Math.max(...els.map((el) => el.getBoundingClientRect().bottom)))]);
    return t <= b!.y + b!.height + 1;
  };

  test("refits a tile at 1280 by 900 when a question arrives below its answers", async ({ page, isMobile }) => {
    test.skip(isMobile, "uses the desktop Dispatch layout");
    await page.setViewportSize({ width: 1280, height: 900 });
    const cards = gateCards(3);
    cards[0] = { ...cards[0]!, options: [...onCall] };
    const state = boardState(cards);
    await serveBoard(page, state);
    const push = await liveStream(page, state);
    await page.goto("./");
    await expect(card(page, "c0").locator(".nc-answer").first()).toBeVisible();
    await expect.poll(() => insidePane(page)).toBe(true);
    const ask = { id: "a1", text: "Which on-call rota?", at: "2026-12-01T10:20:00Z", atLocal: "2026-12-01 03:20" };
    await push({ ...state, rev: 2, cards: [{ ...cards[0], asked: [ask] }, cards[1], cards[2]] });
    await letGo(page);
    await expect(card(page, "c0").getByText("Which on-call rota?")).toBeVisible();
    await expect.poll(() => insidePane(page)).toBe(true);
  });

  test("shows every answer in a maximized Needs you, and fits again on Restore", async ({ page, isMobile }) => {
    test.skip(isMobile, "uses the desktop Dispatch layout");
    await page.setViewportSize({ width: 1280, height: 740 });
    const cards = gateCards(3);
    cards[0] = { ...cards[0]!, options: [...onCall] };
    await serveCards(page, cards);
    const plus = card(page, "c0").locator(".nc-plus");
    await expect(plus).toBeVisible();
    await page.mouse.move(0, 0);
    await page.getByRole("button", { name: "Maximize Needs you" }).click();
    await page.mouse.move(0, 0);
    await expect(plus).toBeHidden();
    await expectWhole(card(page, "c0"), onCall);
    await page.getByRole("button", { name: "Restore Needs you" }).click();
    await page.mouse.move(0, 0);
    await expect(plus).toBeVisible();
    await expect.poll(() => insidePane(page)).toBe(true);
  });

  test("numbers the duplicate answers for the keyboard and sends the exact text", async ({ page, isMobile }) => {
    test.skip(isMobile, "uses a desktop keyboard");
    await page.setViewportSize({ width: 1440, height: 900 });
    const cards = duplicateCards();
    cards.push({ ...cards[1]!, id: "c2", label: "widgets#986: Retry the cache warmup", ticket: "thread-2", handle: "m2", token: "tok-2" });
    const posts = await serveCards(page, cards);
    await expect(page.getByText("Live", { exact: true })).toBeVisible();
    const tile = card(page, "c1");
    for (const [i, o] of duplicate.entries()) {
      await tile.focus();
      await page.keyboard.press(String(i + 1));
      await expect(tile.getByRole("button", { name: `${o}, reply to c1 widgets#985` })).toBeFocused();
    }
    await page.keyboard.press("Tab");
    await expect(tile.getByRole("button", { name: "More for c1 widgets#985" })).toBeFocused();
    await tile.focus();
    await page.keyboard.press("1");
    await page.keyboard.press("Enter");
    await expect(page.getByRole("tooltip")).toHaveCount(0);
    await expect(tile.getByText(`Sending “${duplicate[0]}” to widgets#985`)).toBeVisible();
    const other = card(page, "c2");
    await other.focus();
    await page.keyboard.press("3");
    await page.keyboard.press("Enter");
    await expect(other.getByText(`Sending “${duplicate[2]}” to widgets#986`)).toBeVisible();
    await expect.poll(() => posts.map((p) => [p.url().split("/").at(-2), p.postDataJSON().text]).sort(), { timeout: 8000 }).toEqual([
      ["c1", duplicate[0]],
      ["c2", duplicate[2]],
    ]);
  });

  test("sends a whole duplicate answer at once on a tap, and undoes it", async ({ page }, testInfo) => {
    test.skip(testInfo.project.name !== "phone");
    const posts = await serveCards(page, duplicateCards());
    await expandDecisions(page);
    const tile = card(page, "c1");
    const close = tile.getByRole("button", { name: `${duplicate[0]}, reply to c1 widgets#985` });
    await close.tap();
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await expect(tile.getByText(`Sending “${duplicate[0]}” to widgets#985`)).toBeVisible();
    await tile.getByRole("button", { name: /^Undo reply/ }).tap();
    await expect(close).toBeVisible();
    expect(posts).toEqual([]);
    const launch = tile.getByRole("button", { name: `${duplicate[1]}, reply to c1 widgets#985` });
    await launch.tap();
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await expect(tile.getByText(`Sending “${duplicate[1]}” to widgets#985`)).toBeVisible();
    await expect.poll(() => posts.map((p) => p.postDataJSON().text), { timeout: 8000 }).toEqual([duplicate[1]]);
  });
});

test.describe("container reflow", () => {
  test.skip(({ isMobile }) => isMobile, "resizes a desktop viewport");

  test("keeps a mixed row level and clear of Up next through exception and answer updates", async ({ page }) => {
    await page.setViewportSize({ width: 1660, height: 1280 });
    await pinFonts(page);
    const cards = gateCards(8, 1).map((c, i) => ({
      ...c, link: "https://t3.example.test/t/" + i, text: "Check the release notes against the published archive.",
      options: ["checked"], label: `${c.label}: Confirm release notes for artifact ${i}`,
    }));
    const choice = ["verified, close #12", "it failed", "close without verification"];
    const wrapped = { ...cards[2]!, text: "Run this in a terminal, then report whether the verification passed.", options: choice };
    const asleep = { ...cards[7]!, snoozedUntil: new Date(Date.now() + 3600_000).toISOString() };
    const mixed = [cards[0]!, processException(), wrapped, ...cards.slice(3, 7), asleep];
    const state = { ...boardState(mixed), flow: true };
    await serveBoard(page, state);
    await page.route(/\/api\/flow$/, (route) => route.fulfill({ status: 200, json: flowOf([0, 1, 0, 0], 1) }));
    const push = await liveStream(page, state);
    await page.goto("./");
    const needs = pane(page, "needs");
    const body = needs.locator(".pane-body");
    const tiles = needs.locator("article.nc");
    await expect(tiles).toHaveCount(4);
    const badge = card(page, "c1").getByText("Top bottleneck");
    await expect(badge).toBeVisible();
    expect(await badge.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
    await expectWhole(card(page, "c2"), choice);
    const check = async () => {
      await expect(needs.getByRole("button", { name: "Snoozed (1)" })).toBeVisible();
      await expect.poll(() => body.evaluate((el) => {
        const cards = [...el.querySelectorAll("article.nc")];
        const level = (part: string, edge: "top" | "bottom") => {
          const values = cards.map(c => c.querySelector(part)!.getBoundingClientRect()[edge]);
          return Math.max(...values) - Math.min(...values) <= 1;
        };
        const next = el.querySelector(".nc-next")!.getBoundingClientRect();
        return {
          overflow: el.scrollHeight - el.clientHeight,
          even: level(".nc-answer", "top") && level(".nc-quick", "bottom"),
          heights: new Set(cards.map(c => c.clientHeight)).size,
          covered: cards.some(c => c.getBoundingClientRect().bottom > next.top + 1),
        };
      })).toEqual({ overflow: 0, even: true, heights: 1, covered: false });
    };
    await check();
    const firstHeight = await card(page, "c2").evaluate(el => el.clientHeight);
    const withoutException = mixed.filter(c => c.id !== "c1");
    await push({ ...state, rev: 2, cards: withoutException });
    await expect(card(page, "c1")).toHaveCount(0);
    await expectWhole(card(page, "c2"), choice);
    await check();
    expect(await card(page, "c2").evaluate(el => el.clientHeight)).toBe(firstHeight);
    await push({ ...state, rev: 3, cards: withoutException.filter(c => c.id !== "c2") });
    await expect(card(page, "c2")).toHaveCount(0);
    await check();
  });

  async function expectLevel(pair: Locator[], part: string) {
    await expect.poll(async () => {
      const [a, b] = await Promise.all(pair.map((tile) => tile.locator(part).boundingBox()));
      return a && b ? Math.abs(a.y - b.y) : Infinity;
    }).toBeLessThanOrEqual(1);
  }

  test("keeps Up next visible and tools level while one card's question thread arrives, opens and leaves", async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 900 });
    await pinFonts(page);
    const cards = gateCards(6).map((c) => ({ ...c, label: `${c.label}: Confirm the release` }));
    const state = boardState(cards);
    await serveBoard(page, state);
    const push = await liveStream(page, state);
    await page.goto("./");
    const needs = pane(page, "needs");
    const next = needs.getByRole("group", { name: "Up next" });
    const pair = [card(page, "c0"), card(page, "c1")];
    for (const tile of pair) await expect(tile).toBeVisible();
    const gap = () => card(page, "c1").evaluate((el) => el.getBoundingClientRect().bottom - el.querySelector(".nc-quick")!.getBoundingClientRect().bottom);
    const level = async () => {
      await expectLevel(pair, ".nc-top");
      await expectLevel(pair, ".nc-quick");
      for (const tile of pair) await expect(tile.locator(".nc-quick")).toBeInViewport({ ratio: 1 });
      await expect(next).toBeInViewport({ ratio: 1 });
    };
    await level();
    await needs.locator(".pane-body").evaluate((el) => { el.style.maxHeight = `${el.clientHeight}px`; });
    const bare = await gap();
    const text = "The canary is still collecting boot logs on the new head, so leave it running. ".repeat(3).trim();
    const ask = { id: "a1", text: "What does the boot log check prove?", at: "2026-12-01T10:20:00Z", atLocal: "" };
    const answer = { text, by: "widgets#10", at: "2026-12-01T10:25:00Z", atLocal: "" };
    await push({ ...state, rev: 2, cards: [{ ...cards[0], asked: [{ ...ask, answer }] }, ...cards.slice(1)] });
    await letGo(page);
    const summary = card(page, "c0").locator(".nc-asked-sum");
    await expect(summary).toBeVisible({ timeout: 10000 });
    await expect.poll(gap).toBeGreaterThan(bare + 20);
    await level();
    for (const open of [await summary.getAttribute("aria-expanded") !== "true", await summary.getAttribute("aria-expanded") === "true"]) {
      await summary.click();
      await expect(summary).toHaveAttribute("aria-expanded", String(open));
      await level();
    }
    await push({ ...state, rev: 3 });
    await letGo(page);
    await expect(summary).toHaveCount(0, { timeout: 10000 });
    await expect.poll(gap).toBeLessThanOrEqual(bare + 1);
    await level();
  });

  test("keeps neighboring tools level above a reply clarification", async ({ page }) => {
    const state = { ...boardState(gateCards(2)), service: { undoSecs: 1 } };
    await serveBoard(page, state);
    await holdStream(page, state);
    const clarify = { kind: "unclear", prompt: "Is this an answer or a question?", suggest: "hold", discuss: true, check: "k1" };
    await page.route("**/api/cards/c0/answer", (route) => route.fulfill({ json: { card: "c0", clarify } }));
    await page.goto("./");
    const first = card(page, "c0");
    await first.getByRole("button", { name: "Reply in your own words to c0 widgets#10" }).click();
    const box = first.getByRole("textbox", { name: "Reply to c0 widgets#10" });
    await box.fill("Wait for the canary?");
    await box.press("Enter");
    const prompt = first.getByRole("group", { name: /^Check your reply to/ });
    await expect(prompt).toBeVisible();
    await expectLevel([first, card(page, "c1")], ".nc-quick");
    await prompt.getByRole("button", { name: "Send as my answer" }).click({ trial: true });
    await prompt.getByRole("button", { name: "Ask as a question" }).click({ trial: true });
  });

  test("keeps Up next and the card tools visible beside a long PR status and target", async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 720 });
    await pinFonts(page);
    const cards = gateCards(9);
    cards[5]!.text = "Merge https://github.com/acme/release-automation/pull/85?";
    const item = { ...processException(), id: "c6", token: "tok-6" };
    await serveCards(page, cards.map(c => c.id === item.id ? item : c));
    const next = pane(page, "needs").getByRole("group", { name: "Up next" });
    const jump = next.getByRole("button", { name: /Go to Merge PR acme\/release-automation#85/ });
    await expect(jump.getByText("PR state not known", { exact: true })).toBeVisible();
    await expect(jump.getByText("PR acme/release-automation#85", { exact: true })).toBeVisible();
    await expect(next).toBeInViewport({ ratio: 1 });
    const heights = await next.locator("button[data-jump-card]").evaluateAll(els => els.map(el => el.getBoundingClientRect().height));
    expect(heights).toHaveLength(4);
    expect(new Set(heights).size).toBe(1);
    const tools = card(page, "c0").locator(".nc-quick");
    await expect(tools).toBeInViewport({ ratio: 1 });
    const row = (await tools.boundingBox())!;
    expect((await next.boundingBox())!.y).toBeGreaterThanOrEqual(row.y + row.height);
  });

  test("keeps Up next in view when only Snoozed needs scrolling", async ({ page }) => {
    await page.setViewportSize({ width: 1660, height: 700 });
    await pinFonts(page);
    const cards = gateCards(8);
    const asleep = { ...cards[7]!, snoozedUntil: new Date(Date.now() + 3600_000).toISOString() };
    await serveCards(page, [...cards.slice(0, 7), asleep]);
    const needs = pane(page, "needs");
    const next = needs.getByRole("group", { name: "Up next" });
    const snoozed = needs.getByRole("button", { name: "Snoozed (1)" });
    await expect(snoozed).toBeVisible();
    await expect(snoozed).not.toBeInViewport({ ratio: 1 });
    await expect(next).toBeInViewport({ ratio: 1 });
    await snoozed.click();
    await expect(needs.getByRole("list", { name: "Snoozed" })).toBeVisible();
    await snoozed.blur();
    await page.mouse.move(0, 0);
    await needs.locator(".pane-body").evaluate(el => { el.scrollTop = 0; });
    await expect(next).toBeInViewport({ ratio: 1 });
  });

  test("uses spare space in a stretched card before hiding its answers", async ({ page }) => {
    await page.setViewportSize({ width: 1660, height: 700 });
    await pinFonts(page);
    const [tall, short] = gateCards(2);
    const answers = ["Deploy now", "Save draft", "Wait"];
    const long = "Confirm the release and check the build and signature before proceeding with the next deployment step. ".repeat(4).trim();
    await serveCards(page, [
      { ...tall, text: "Which release target should we use?", options: [long] },
      { ...short, text: "What should we do?", options: answers },
    ]);
    const tile = card(page, "c1");
    await expect(tile).toBeVisible();
    const body = pane(page, "needs").locator(".pane-body");
    await expect.poll(() => body.evaluate(el => el.scrollHeight > el.clientHeight)).toBe(true);
    await expect(tile.locator(".nc-plus")).toBeHidden();
    await expectWhole(tile, answers);
  });

  test("keeps Up next from covering the card tools in a shortened pane", async ({ page }) => {
    await page.setViewportSize({ width: 1660, height: 1100 });
    await serveCards(page, gateCards(6).map(c => ({ ...c, label: `${c.label}: Confirm the release` })));
    const needs = pane(page, "needs");
    const body = needs.locator(".pane-body");
    const next = needs.getByRole("group", { name: "Up next" });
    await expect(next).toBeInViewport({ ratio: 1 });
    await body.evaluate(el => { el.style.maxHeight = `${el.clientHeight - 32}px`; });
    const tools = card(page, "c0").locator(".nc-quick");
    await expect(tools).toBeInViewport({ ratio: 1 });
    const row = await tools.boundingBox();
    expect((await next.boundingBox())!.y).toBeGreaterThanOrEqual(row!.y + row!.height);
    await next.getByRole("button", { name: /Show all/ }).click();
    await expect(needs.locator("article.nc")).toHaveCount(6);
  });

  test("lays tiles out in rows for wide, narrow and phone slots in dark and light", async ({ page }) => {
    await page.setViewportSize({ width: 2000, height: 1250 });
    await serveCards(page, gateCards(4, 1));
    const tiles = page.locator('[data-pane="needs"] article.nc');
    await expect(tiles).toHaveCount(4);
    const boxes = await tiles.evaluateAll((els) => els.map((el) => el.getBoundingClientRect()).map((r) => ({ y: r.top, h: r.height })));
    expect(new Set(boxes.map((b) => Math.round(b.y))).size).toBe(1);
    expect(new Set(boxes.map((b) => Math.round(b.h))).size).toBe(1);
    const replies = await tiles.locator(".nc-act").evaluateAll((els) => els.map((el) => Math.round(el.getBoundingClientRect().top)));
    expect(replies).toHaveLength(4);
    expect(new Set(replies).size).toBe(1);

    const c0 = card(page, "c0");
    const num = await c0.locator(".nc-num").evaluate((el) => parseFloat(getComputedStyle(el).fontSize));
    const title = await c0.locator(".nc-title").evaluate((el) => parseFloat(getComputedStyle(el).fontSize));
    expect(num).toBeGreaterThan(title);
    const dark = await c0.evaluate((el) => getComputedStyle(el).backgroundColor);
    await fromMenu(page, /^Theme: Dark/);
    await expect.poll(() => c0.evaluate((el) => getComputedStyle(el).backgroundColor)).not.toBe(dark);

    await page.setViewportSize({ width: 420, height: 844 });
    await page.locator("#vtab-dispatch").click();
    await expect(page.getByRole("tablist", { name: "Board sections" })).toBeVisible();
    await phoneSection(page, /^Needs you/);
    await expect(c0.locator(".nc-title")).toBeVisible();
    const narrowNum = await c0.locator(".nc-num").boundingBox();
    const narrowTitle = await c0.locator(".nc-title").boundingBox();
    const act = await c0.locator(".nc-act").boundingBox();
    expect(narrowNum && act && act.y >= narrowNum.y + narrowNum.height).toBe(true);
    expect(narrowTitle && act && narrowTitle.y >= act.y + act.height).toBe(true);
    await expect(c0.getByRole("button", { name: "More for c0 widgets#10" })).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  });

  for (const count of [1, 3]) {
    test(`keeps ${count} card${count > 1 ? "s at a full row's card width" : " at reading width"}, left-aligned`, async ({ page }) => {
      await page.setViewportSize({ width: 2000, height: 1250 });
      await serveCards(page, gateCards(count));
      const tiles = page.locator('[data-pane="needs"] article.nc');
      await expect(tiles).toHaveCount(count);
      const list = page.locator('[data-pane="needs"] .nc-list');
      const grid = await page.locator('[data-pane="needs"] .nc-hold').evaluate((el) => {
        const r = el.getBoundingClientRect();
        return { x: r.left, width: el.clientWidth, gap: parseFloat(getComputedStyle(el.querySelector(".nc-list")!).columnGap) };
      });
      const cols = Math.floor((grid.width + grid.gap) / (340 + grid.gap));
      expect(cols).toBeGreaterThan(3);
      const rowCard = count === 1 ? 464 : (grid.width - grid.gap * (cols - 1)) / cols;
      const boxes = await tiles.evaluateAll((els) => els.map((el) => el.getBoundingClientRect()).map((r) => ({ x: r.left, y: r.top, w: r.width, h: r.height })));
      boxes.forEach((b, i) => {
        expect(b.w).toBeCloseTo(rowCard, 0);
        expect(b.x).toBeCloseTo(grid.x + i * (rowCard + grid.gap), 0);
        expect(b.y).toBeCloseTo(boxes[0]!.y, 0);
        expect(b.h).toBeLessThan(400);
      });

      await slot(page, 260);
      const narrow = await list.evaluate((el) => el.clientWidth);
      const narrowBoxes = await tiles.evaluateAll((els) => els.map((el) => el.getBoundingClientRect().width));
      narrowBoxes.forEach((w) => expect(w).toBeCloseTo(narrow, 0));
    });
  }

  const choice = ["ship as is", "pin the directory", "refuse group-writable"];
  const rows = (tiles: Locator) =>
    tiles.evaluateAll((els) =>
      els.map((el) => {
        const top = (sel: string) => el.querySelector(sel)!.getBoundingClientRect().top;
        const r = el.getBoundingClientRect();
        return { y: Math.round(r.top), h: r.height, title: top(".nc-title"), answer: top(".nc-answer"), act: el.querySelector(".nc-act")!.getBoundingClientRect() };
      }),
    );

  test("wraps a three-way choice gate's answers whole beside the merge gates at every width", async ({ page }) => {
    await page.setViewportSize({ width: 2000, height: 1250 });
    const cards = gateCards(4);
    cards[1] = { ...cards[1]!, text: 'Reply "ship as is", "pin the directory" or "refuse group-writable" on the cache directory\'s mode.', options: choice };
    await serveCards(page, cards);
    const tiles = page.locator('[data-pane="needs"] article.nc');
    await expect(tiles).toHaveCount(4);
    const c1 = card(page, "c1");

    for (const width of [1800, 1500, 1100, 760, 650, 520, 440, 398, 300, 260]) {
      await slot(page, width);
      const boxes = await rows(tiles);
      for (const y of new Set(boxes.map((b) => b.y))) {
        const row = boxes.filter((b) => b.y === y);
        for (const b of row) {
          expect(b.h).toBeCloseTo(row[0]!.h, 0);
          expect(b.answer).toBeCloseTo(row[0]!.answer, 0);
        }
        const flat = row.filter((b) => Math.abs(b.act.height - row[0]!.act.height) < 1);
        for (const b of flat) expect(b.title).toBeCloseTo(flat[0]!.title, 0);
      }
      await expect(c1.locator(".nc-plus")).toBeHidden();
      await expectWhole(c1, choice);
      for (const id of ["c0", "c2", "c3"]) await expectWhole(card(page, id), ["merge", "hold"]);
    }
  });

  test("shows both answers of a two-way choice whole, the long one wrapped, instead of a +1 chip", async ({ page }) => {
    await page.setViewportSize({ width: 2000, height: 1250 });
    const two = ["approve", "make the task files an input instead"];
    const cards = gateCards(4);
    cards[1] = { ...cards[1]!, text: 'Reply "approve" or "make the task files an input instead".', options: two };
    await serveCards(page, cards);
    const tiles = page.locator('[data-pane="needs"] article.nc');
    await expect(tiles).toHaveCount(4);
    const c1 = card(page, "c1");

    for (const width of [1800, 1500, 1100, 760, 520, 440, 260]) {
      await slot(page, width);
      await expect(c1.locator(".nc-plus")).toBeHidden();
      await expectWhole(c1, two);
      await expect(c1.getByRole("button", { name: `${two[1]}, reply to c1 widgets#11` })).not.toHaveAttribute("title");
      expect(await c1.locator(".nc-opt-text").evaluateAll((els) => els.map((el) => getComputedStyle(el).textOverflow))).not.toContain("ellipsis");
    }
  });

  test("shows as many of eight long answers as four rows hold, the rest whole in the menu", async ({ page }) => {
    await page.setViewportSize({ width: 2000, height: 1250 });
    const cards = gateCards(3);
    cards[0] = { ...cards[0]!, options: eight };
    await serveCards(page, cards);
    const tiles = page.locator('[data-pane="needs"] article.nc');
    await expect(tiles).toHaveCount(3);
    const c0 = card(page, "c0");
    for (const width of [1800, 1100, 440, 260]) {
      await slot(page, width);
      const f = await faces(c0);
      expectApart(f);
      for (const a of f.answers) expect(a.clipped, a.text).toBe(false);
      const shown = f.answers.length;
      expect(shown).toBeGreaterThanOrEqual(1);
      expect(f.answers.map((a) => a.text)).toEqual(eight.slice(0, shown));
      const lines = new Set([...f.controls].map((b) => Math.round(b.y))).size;
      expect(lines).toBeLessThanOrEqual(4);
      await expect(c0.locator(".nc-plus")).toHaveText(`+${eight.length - shown}`);
    }
    const shown = await c0.locator(".nc-opts > .nc-answer:visible").count();
    await c0.getByRole("button", { name: `${eight.length - shown} more answers for c0 widgets#10` }).click();
    const menu = page.getByRole("menu", { name: "More for c0 widgets#10" });
    for (const o of eight.slice(shown)) await expect(menu.getByRole("menuitem", { name: `${o}, reply to c0 widgets#10` })).toHaveText(o);
    await menu.getByRole("menuitem", { name: `${eight[7]}, reply to c0 widgets#10` }).click();
    await expect(c0.getByText(`Sending “${eight[7]}” to widgets#10`)).toBeVisible();
  });

  test("aligns cards in each row whether titles and asks take one line or two, with or without an ask or ticket number", async ({ page }) => {
    await page.setViewportSize({ width: 2000, height: 1250 });
    const long = "Hold the deploy until the canary has run in every region and the dashboards stay green for a full day";
    const base = gateCards(7);
    const cards = [
      { ...base[0]!, label: "widgets#10: Ship the docs fix", text: "Merge #80?" },
      { ...base[1]!, label: `widgets#11: ${long}`, text: `${long}, then merge #81?` },
      { ...base[2]!, label: "widgets#12: Ship the docs fix", text: "" },
      { ...base[3]!, label: "release-notes", text: "Merge #83?" },
      { ...base[4]!, label: "release-notes", text: `${long}, then merge #84?` },
      { ...base[5]!, label: "widgets#15: Ship the docs fix", text: `${long}, then merge #85?` },
      { ...base[6]!, label: "widgets#16: Ship the docs fix once the canary has run, after [[card:c0]]", text: "Hold the deploy until the canary has run in every region, after [[card:c0]]", at: "2026-12-01T11:00:00Z" },
    ];
    await serveCards(page, cards);
    await showAll(page);
    const tiles = page.locator('[data-pane="needs"] article.nc');
    await expect(tiles).toHaveCount(7);

    const lines = (id: string, part: string) =>
      card(page, id)
        .locator(part)
        .evaluate((el) => {
          const range = document.createRange();
          range.selectNodeContents(el);
          return new Set([...range.getClientRects()].filter((r) => r.height > 0 && r.bottom <= el.getBoundingClientRect().bottom + 1).map((r) => Math.round(r.top))).size;
        });
    expect(await lines("c0", ".nc-title")).toBe(1);
    expect(await lines("c1", ".nc-title")).toBe(2);
    expect(await lines("c0", ".nc-q")).toBe(1);
    expect(await lines("c1", ".nc-q")).toBe(2);
    await expect(card(page, "c2").locator(".nc-q")).toHaveText("");
    await expect(card(page, "c3").locator(".nc-nokey")).toBeVisible();
    await expect(card(page, "c3").locator(".nc-num")).toHaveCount(0);
    for (const part of [".nc-title", ".nc-q"]) {
      const slot = card(page, "c6").locator(part);
      const [box, chip] = await Promise.all([slot.boundingBox(), slot.locator('.ref[data-ref="card"]').boundingBox()]);
      expect(chip!.y).toBeGreaterThan(box!.y + box!.height / 2 - 1);
      expect(chip!.y + chip!.height).toBeLessThanOrEqual(box!.y + box!.height + 0.5);
    }

    const boxes = await tiles.evaluateAll((els) =>
      els.map((el) => {
        const r = el.getBoundingClientRect();
        const opt = el.querySelector('button[data-opt="1"]')!.getBoundingClientRect();
        return { y: Math.round(r.top), h: r.height, opt: opt.top };
      }),
    );
    const rows = [...new Set(boxes.map((b) => b.y))].map((y) => boxes.filter((b) => b.y === y));
    expect(rows.some((row) => row.length > 1)).toBe(true);
    for (const row of rows) for (const b of row) {
      expect(b.h).toBeCloseTo(row[0]!.h, 0);
      expect(b.opt).toBeCloseTo(row[0]!.opt, 0);
    }

    await slot(page, 260);
    const list = await page.locator('[data-pane="needs"] .nc-list').evaluate((el) => el.clientWidth);
    const narrow = await tiles.evaluateAll((els) => els.map((el) => el.getBoundingClientRect()).map((r) => ({ x: Math.round(r.left), w: r.width })));
    expect(new Set(narrow.map((b) => b.x)).size).toBe(1);
    for (const b of narrow) expect(b.w).toBeCloseTo(list, 0);
  });

  test("reflows within narrow dock slots at a desktop viewport", async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 1100 });
    const cards = gateCards(2);
    cards[0] = {
      ...cards[0]!,
      text: "Pick the deploy region, here: https://github.com/acme/widgets/pull/80",
      options: ["Deploy to us-east and keep the canary running in the East", "Deploy to us-east and keep the canary running in the West"],
    };
    cards[1] = { ...cards[1]!, kind: "blocker", label: "widgets#916", options: [], text: "Sign in to GitLab, here: https://gitlab.acme.example/group/gizmo/-/merge_requests/48" };
    await serveCards(page, cards);
    const c0 = card(page, "c0");
    const c1 = card(page, "c1");
    const more = c0.getByRole("button", { name: "More for c0 widgets#10" });
    await more.click();
    await expect(page.getByRole("menuitem", { name: "Review PR #80 for c0 widgets#10" })).toBeVisible();
    await page.getByRole("menuitem", { name: "Reply in your own words to c0 widgets#10" }).click();
    await c0.getByRole("textbox").fill("Hold the deploy until the canary has run in both regions for a full day. ".repeat(5));
    await c0.getByRole("button", { name: "Send reply to c0 widgets#10" }).click();
    await expect(c0.getByRole("button", { name: /^Undo reply/ })).toBeVisible();
    const ask = await c0.locator(".nc-title").boundingBox();
    expect(ask && ask.width > 300).toBe(true);
    await c0.getByRole("button", { name: /^Undo reply/ }).click();

    for (const width of [440, 260]) {
      await slot(page, width);
      await expect(more).toBeVisible();
      await expect(c0.locator(".nc-pr")).toBeVisible();
      await expect(c0.locator(".nc-num")).toBeVisible();
      await expect(c1.locator(".nc-pr")).toHaveText("MR gitlab.acme.example/group/gizmo!48");
      const [tile, tags] = await Promise.all([c1.boundingBox(), c1.locator(".nc-tags").boundingBox()]);
      expect(tile && tags && tags.x >= tile.x && tags.x + tags.width <= tile.x + tile.width + 1).toBe(true);
      await expect(c0.locator(".nc-plus")).toBeHidden();
      await expectWhole(c0, ["Deploy to us-east and keep the canary running in the East", "Deploy to us-east and keep the canary running in the West"]);
      const pane = await page.locator('[data-pane="needs"]').boundingBox();
      const box = await c0.boundingBox();
      expect(pane && box && box.x + box.width <= pane.x + pane.width + 1).toBe(true);
    }
  });
});

test.describe("answers that overflow the row", () => {
  test.skip(({ isMobile }) => isMobile, "resizes a desktop viewport");
  const choice = ["ship as is", "pin the directory", "refuse group-writable", "rebuild the cache", "drop the cache", "ask the owner"];
  const c0 = (page: Page) => card(page, "c0");
  const chip = (page: Page) => c0(page).locator(".nc-plus");
  const answer = (page: Page, n: number) => c0(page).locator(`[data-opt="${n}"]`);
  async function labeledRun(page: Page, options: string[]) {
    await page.setViewportSize({ width: 1800, height: 900 });
    await pinFonts(page);
    await page.addInitScript(() => localStorage.setItem("t3board.labels", "on"));
    const gate = { ...gateCards(1)[0]!, options, text: "Run the epic?", run: { epic: "acme/widgets#10" } };
    const state = { ...boardState([gate]), flow: true };
    await serveBoard(page, state);
    await holdStream(page, state);
    const waitingByCause = { personOpenTickets: 0, personLaunchOffers: 0, dependency: 1, slot: 0 };
    await page.route(/\/api\/flow$/, (route) => route.fulfill({ status: 200, json: { ...flowOf([]), launch: "ask", waitingByCause } }));
    await page.route(/\/api\/flow\/runs\/preview$/, (route) => route.fulfill({ status: 200, json: { slots: 1, free: 1, optIn: [], start: [], wait: [], skipped: [] } }));
    await page.goto("./");
    await expect(page.getByText("Live", { exact: true })).toBeVisible();
    await expect(page.getByRole("group", { name: /1 on a dependency in the flow queue/ })).toBeVisible();
    await expect(c0(page).getByRole("button", { name: "More for c0 widgets#10" }).locator(".icon-btn-text")).toBeVisible();
  }

  async function choiceGate(page: Page, extra: Record<string, unknown> = {}) {
    await page.setViewportSize({ width: 1800, height: 900 });
    const cards = gateCards(1);
    cards[0] = { ...cards[0]!, options: choice, text: "Pick the cache policy.", ...extra };
    const posts = await serveCards(page, cards);
    await expect(page.getByText("Live", { exact: true })).toBeVisible();
    return posts;
  }

  test("a number key for a hidden answer opens the menu on that answer, never sending another", async ({ page }) => {
    const posts = await choiceGate(page);
    await slot(page, 300);
    await expect(chip(page)).toBeVisible();
    await expect(answer(page, 6)).toBeHidden();
    await c0(page).focus();
    await page.keyboard.press("1");
    await expect(answer(page, 1)).toBeFocused();
    await page.keyboard.press("6");
    await expect(page.getByRole("menuitem", { name: "ask the owner, reply to c0 widgets#10" })).toBeFocused();
    await expect(chip(page)).toHaveAttribute("aria-expanded", "true");
    await page.keyboard.press("Enter");
    await expect(c0(page).getByText("Sending “ask the owner” to widgets#10")).toBeVisible();
    await expect.poll(() => posts.map((p) => p.postDataJSON().text), { timeout: 8000 }).toEqual(["ask the owner"]);
  });

  test("never puts an answer or the +N chip under the age or More at any width", async ({ page }) => {
    await page.clock.setFixedTime("2026-12-10T12:00:00Z");
    await choiceGate(page);
    let chipped = false;
    for (let width = 240; width <= 700; width += 20) {
      await slot(page, width);
      const f = await faces(c0(page));
      expectApart(f);
      for (const a of f.answers) expect(a.clipped, `${width} ${a.text}`).toBe(false);
      expect(new Set(f.controls.map((b) => Math.round(b.y))).size).toBeLessThanOrEqual(4);
      expect(f.answers.map((a) => a.text)).toEqual(choice.slice(0, f.answers.length));
      chipped ||= f.answers.length < choice.length;
    }
    expect(chipped).toBe(true);
  });

  test("keeps every answer where it was when the age ticks from 59m to 1h 0m", async ({ page }) => {
    await page.clock.install({ time: "2026-12-10T12:00:00Z" });
    await choiceGate(page, { at: "2026-12-10T11:01:00Z" });
    const age = c0(page).locator(".nc-age");
    await expect(age).toHaveText("59m");
    const widths = [240, 300, 360, 420, 480, 560, 640, 700];
    const before = [];
    for (const width of widths) {
      await slot(page, width);
      before.push(await faces(c0(page)));
    }
    await page.clock.runFor(60_000);
    await expect(age).toHaveText("1h 0m");
    for (const [i, width] of widths.entries()) {
      await slot(page, width);
      expect(await faces(c0(page)), `${width}`).toEqual(before[i]);
    }
  });

  test("the +N chip says it is open and takes focus back on Escape", async ({ page }) => {
    await choiceGate(page);
    await slot(page, 300);
    await chip(page).focus();
    await page.keyboard.press("Enter");
    const menu = page.getByRole("menu", { name: "More for c0 widgets#10" });
    await expect(menu.getByRole("menuitem").first()).toBeFocused();
    await expect(chip(page)).toHaveAttribute("aria-expanded", "true");
    await page.keyboard.press("Escape");
    await expect(menu).toBeHidden();
    await expect(chip(page)).toBeFocused();
    await expect(chip(page)).toHaveAttribute("aria-expanded", "false");
  });

  test("moves focus to the +N chip when a narrowing pane hides the focused answer", async ({ page }) => {
    await choiceGate(page);
    await slot(page, 650);
    await expect(answer(page, 6)).toBeVisible();
    await answer(page, 6).focus();
    await slot(page, 300);
    await expect(answer(page, 6)).toBeHidden();
    await expect(chip(page)).toBeFocused();
  });

  test("a narrow Jira card shows the full project in preview before starting", async ({ page }) => {
    await pinFonts(page);
    const site = "jira.acme.example/teams/checkout";
    const project = "p-widgets-b";
    const url = `https://${site}/browse/PROJ-1`;
    const gate = {
      ...gateCards(1)[0]!,
      label: "PROJ-1",
      options: ["start run", "split serially"],
      text: `Start a flow run over the children of PROJ-1 (approve only if all PROJ children on ${site} belong in T3 project ${project})`,
      run: { epic: url, site, key: "PROJ-1", project, membership: "sha256:original" },
    };
    const state = { ...boardState([gate]), flow: true };
    await serveBoard(page, state);
    await holdStream(page, state);
    await page.route(/\/api\/flow$/, (route) => route.fulfill({ json: { ...flowOf([]), launch: "ask" } }));
    const writes: string[] = [];
    await page.route(/\/api\/(cards\/c0\/answer|flow\/runs)$/, (route) => {
      writes.push(route.request().url());
      return route.fulfill({ json: {} });
    });
    await page.route(/\/api\/flow\/runs\/preview$/, (route) => route.fulfill({ json: {
      target: { kind: "jiraMap", site, key: "PROJ-1", url },
      children: 1, membership: "sha256:fresh", membershipConfirmed: true, verdict: "complete",
      read: { verdict: "complete" }, slots: 2, free: 2,
      start: [{ site, key: "PROJ-2", url: `https://${site}/browse/PROJ-2`, status: "start", why: "Ready" }],
      wait: [], skipped: [], problems: [],
    } }));
    await page.goto("./");
    await expect(page.getByText("Live", { exact: true })).toBeVisible();
    await slot(page, 300);
    await answer(page, 1).click();
    const dialog = page.getByRole("dialog", { name: "Launch Jira map PROJ-1" });
    const scope = `Start only if every PROJ child on ${site} belongs in T3 project ${project}.`;
    await expect(dialog.getByText(scope, { exact: true })).toBeInViewport({ ratio: 1 });
    await expect(dialog.getByRole("button", { name: "Start run" })).toHaveAccessibleDescription(scope);
    await dialog.getByRole("button", { name: "Close" }).click();
    expect(writes).toEqual([]);

    await page.route(/\/api\/flow\/runs\/preview$/, (route) => route.fulfill({ json: {
      target: { kind: "jiraMap", site, key: "PROJ-1", url },
      children: 1, membership: "sha256:finished", membershipConfirmed: true, verdict: "complete",
      read: { verdict: "complete" }, slots: 2, free: 2, start: [], wait: [], problems: [],
      skipped: [{ site, key: "PROJ-2", url: `https://${site}/browse/PROJ-2`, status: "skipped", reason: "closed", why: "Done" }],
    } }));
    const closures: unknown[] = [];
    await page.route("**/api/cards/c0/close-empty-offer", (route) => {
      closures.push(route.request().postDataJSON());
      return route.fulfill({ json: { closed: true } });
    });
    await answer(page, 1).click();
    const closeOffer = dialog.getByRole("button", { name: "Close empty offer" });
    await expect(closeOffer).toBeVisible();
    expect(closures).toEqual([]);
    await closeOffer.click();
    await expect(dialog).toBeHidden();
    expect(closures).toEqual([{ at: gate.at, token: gate.token, membership: "sha256:finished" }]);
    expect(writes).toEqual([]);
  });

  test("moves Preview run into More when the labelled row has no room for it", async ({ page }) => {
    await labeledRun(page, ["start run", "split serially"]);
    await slot(page, 240);
    await expect(c0(page).locator('[data-part="runbtn"]')).toBeHidden();
    await expect(chip(page)).toBeHidden();
    await expectWhole(c0(page), ["start run", "split serially"]);
    await c0(page).getByRole("button", { name: "More for c0 widgets#10" }).click();
    await expect(page.getByRole("menuitem", { name: "Preview the run over widgets#10's sub-issues" })).toBeVisible();
    await slot(page, 1200);
    await expect(c0(page).locator('[data-part="runbtn"]')).toBeVisible();
  });

  test("shows a thread option and its siblings whole in a 240 px dock, with no hover needed", async ({ page, isMobile }) => {
    test.skip(isMobile, "hover");
    const base = gateCards(1)[0]!;
    const options = ["Open thread", "Nudge again", "Relaunch", "Close link"];
    await choiceGate(page, {
      kind: "blocker",
      link: "https://app.t3.codes/threads/p/idle",
      options,
      escalation: { reason: "idle", idleSince: base.at, nudges: 2, thread: base.ticket, recovered: false },
    });
    await page.setViewportSize({ width: 1800, height: 1000 });
    await slot(page, 240);
    const open = c0(page).locator('a[data-opt="1"]');
    await expect(open).toBeVisible();
    await expect(chip(page)).toBeHidden();
    await expectWhole(c0(page), options);
    await expect(open).not.toHaveAttribute("title");
    await open.hover();
    await page.waitForTimeout(200);
    await expect(page.getByRole("tooltip")).toHaveCount(0);
  });

  test("a second number key inside the menu picks that hidden answer and never switches views", async ({ page }) => {
    await choiceGate(page);
    await slot(page, 300);
    await expect(answer(page, 5)).toBeHidden();
    await c0(page).focus();
    await page.keyboard.press("6");
    const menu = page.getByRole("menu", { name: "More for c0 widgets#10" });
    await expect(menu.getByRole("menuitem", { name: "ask the owner, reply to c0 widgets#10" })).toBeFocused();
    await page.keyboard.press("5");
    await expect(menu.getByRole("menuitem", { name: "drop the cache, reply to c0 widgets#10" })).toBeFocused();
    await page.keyboard.press("1");
    await expect(menu).toBeVisible();
    await expect(c0(page)).toBeVisible();
  });

  test("hands focus from the +N chip to an answer when widening hides the chip", async ({ page }) => {
    await choiceGate(page);
    await slot(page, 300);
    await chip(page).focus();
    await page.keyboard.press("Enter");
    await page.keyboard.press("Escape");
    await expect(chip(page)).toBeFocused();
    await slot(page, 650);
    await expect(chip(page)).toBeHidden();
    await expect(answer(page, 1)).toBeFocused();
  });

  test("returns focus to the card when Preview run moved into More while its dialog was open", async ({ page }) => {
    await labeledRun(page, ["start run", "split serially"]);
    await slot(page, 1200);
    await c0(page).locator('[data-part="runbtn"]').click();
    const dialog = page.getByRole("dialog");
    await expect(dialog).toBeVisible();
    await slot(page, 240);
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden();
    await expect(c0(page)).toBeFocused();
  });

  test("returns focus to the card when widening hides the +N chip that opened Preview run", async ({ page }) => {
    await labeledRun(page, choice);
    await slot(page, 240);
    await chip(page).click();
    await page.getByRole("menuitem", { name: "Preview the run over widgets#10's sub-issues" }).click();
    const dialog = page.getByRole("dialog");
    await expect(dialog).toBeVisible();
    await slot(page, 650);
    await expect(chip(page)).toBeHidden();
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden();
    await expect(c0(page)).toBeFocused();
  });

  test("keeps an open More menu on screen when narrowing moves answers into it", async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    const cards = gateCards(1);
    cards[0] = { ...cards[0]!, options: Array.from({ length: 4 }, (_, i) => `Deploy option ${"ABCD"[i]!.repeat(2)} now`) };
    await serveCards(page, cards);
    await slot(page, 900);
    await expect(answer(page, 4)).toBeVisible();
    await c0(page).getByRole("button", { name: "More for c0 widgets#10" }).focus();
    await page.keyboard.press("Enter");
    const menu = page.getByRole("menu", { name: "More for c0 widgets#10" });
    await expect(menu.getByRole("menuitem").first()).toBeFocused();
    await slot(page, 240);
    await expect(chip(page)).toBeVisible();
    await expect(menu.getByRole("menuitem", { name: "Deploy option DD now, reply to c0 widgets#10" })).toBeAttached();
    await expect
      .poll(() => menu.evaluate((el) => el.getBoundingClientRect().bottom <= window.innerHeight && (el.scrollHeight > el.clientHeight || el.lastElementChild!.getBoundingClientRect().bottom <= window.innerHeight)))
      .toBe(true);
  });
});

const needsPane = (page: Page) => page.locator('.pane[data-pane="needs"]');

async function apart(page: Page, toast: Locator, other: Locator) {
  const [x, y, body] = await Promise.all([toast.boundingBox(), other.boundingBox(), needsPane(page).locator(".pane-body").boundingBox()]);
  expect(x && y && body).toBeTruthy();
  const top = Math.max(y!.y, body!.y);
  const bottom = Math.min(y!.y + y!.height, body!.y + body!.height);
  const clear = x!.y >= bottom || top >= x!.y + x!.height || x!.x >= y!.x + y!.width || y!.x >= x!.x + x!.width;
  expect(clear).toBe(true);
}

async function docked(page: Page, toast: Locator) {
  await expect(needsPane(page).locator(".nc-toast")).toHaveCount(0);
  expect(await toast.evaluate((el) => getComputedStyle(el.parentElement!).position)).toBe("fixed");
  await toast.evaluate((el) => Promise.all(el.getAnimations().map((a) => a.finished)));
  const box = (await toast.boundingBox())!;
  const view = page.viewportSize()!;
  const { bar, hit } = await toast.evaluate((el) => {
    const t = el.getBoundingClientRect();
    const bars = [...document.querySelectorAll<HTMLElement>(".app > .top, .app > .tele")];
    const tabs = document.querySelector<HTMLElement>(".phone-bar");
    const controls = [...bars, ...(tabs ? [tabs] : [])].flatMap((b) => [...b.querySelectorAll<HTMLElement>("button, a, [role=tab], input")]);
    const hit = controls
      .map((c) => [c, c.getBoundingClientRect()] as const)
      .filter(([, r]) => r.width > 0 && r.height > 0 && r.left < t.right && t.left < r.right && r.top < t.bottom && t.top < r.bottom)
      .map(([c]) => c.getAttribute("aria-label") ?? c.textContent);
    return { bar: Math.max(...bars.map((b) => b.getBoundingClientRect().bottom)), hit };
  });
  expect(hit).toEqual([]);
  expect(box.y).toBeGreaterThanOrEqual(bar);
  expect(box.y - bar).toBeLessThanOrEqual(16);
  expect(box.x).toBeGreaterThanOrEqual(0);
  expect(box.x + box.width).toBeLessThanOrEqual(view.width);
  if (view.width <= 720) {
    expect(Math.abs(box.x + box.width / 2 - view.width / 2)).toBeLessThanOrEqual(1);
    expect(box.width).toBeGreaterThanOrEqual(view.width - 33);
  } else {
    expect(box.width).toBeLessThanOrEqual(400);
    expect(view.width - (box.x + box.width)).toBeLessThanOrEqual(24);
  }
}

async function opaqueInEveryTheme(page: Page, toast: Locator) {
  const root = await page.evaluate(() => [document.documentElement.dataset.theme, document.documentElement.dataset.layout]);
  for (const theme of ["dark", "light"]) {
    for (const layout of ["dispatch", "workspace"]) {
      await page.evaluate(
        ([t, l]) => {
          document.documentElement.dataset.theme = t;
          document.documentElement.dataset.layout = l;
        },
        [theme, layout],
      );
      expect(await toast.evaluate((el) => getComputedStyle(el).backgroundColor), `${theme} ${layout}`).toMatch(/^rgb\(\d+, \d+, \d+\)$/);
    }
  }
  await page.evaluate(([t, l]) => {
    document.documentElement.dataset.theme = t;
    document.documentElement.dataset.layout = l;
  }, root);
}

test("floats a done notice below the top bar, opaque, then fades it, without moving a card", async ({ page }) => {
  await page.clock.install();
  const cards = gateCards(4);
  cards[0] = { ...cards[0]!, options: Array.from({ length: 8 }, (_, i) => `Deploy option ${i + 1} to every region and keep the canary running`) };
  await serveCards(page, cards);
  await expandDecisions(page);
  const tiles = page.locator("article.nc");
  await expect(tiles).toHaveCount(4);
  const spots = () =>
    tiles.evaluateAll((els) =>
      els.map((el) => {
        const body = el.closest(".pane-body") as HTMLElement;
        const at = el.getBoundingClientRect();
        const frame = body.getBoundingClientRect();
        return [el.getAttribute("data-card"), Math.round(at.left - frame.left), Math.round(at.top - frame.top + body.scrollTop)];
      }),
    );
  const last = tiles.last();
  const before = await spots();

  await last.getByRole("button", { name: /^merge, reply to / }).click();
  await page.clock.runFor(5000);
  await page.mouse.move(0, 0);
  const toast = page.locator(".nc-toast");
  await expect(toast).toHaveText(/widgets#\d+ answered: merge/, { timeout: 8000 });
  const link = toast.getByRole("link", { name: "Activity & Settled" });
  await expect(link).toHaveAttribute("href", "#activity");
  await link.focus();
  expect(await spots()).toEqual(before);
  await tiles.first().scrollIntoViewIfNeeded();
  await docked(page, toast);
  await opaqueInEveryTheme(page, toast);

  await toBottom(page);
  const onScreen = () => tiles.evaluateAll((els) => els.map((el) => Math.round(el.getBoundingClientRect().top)));
  const held = await onScreen();
  await link.blur();
  await page.clock.runFor(5000);
  await expect(toast).toBeHidden();
  expect(await onScreen()).toEqual(held);
  expect(await spots()).toEqual(before);
});

test("centres the done notice through the phone layout's widths and sets it right beyond them", async ({ page, isMobile }) => {
  test.skip(isMobile, "resizes a desktop window");
  for (const width of [700, 760]) {
    await page.setViewportSize({ width, height: 800 });
    await serveQuick(page, gateCards(2));
    await card(page, "c1").getByRole("button", { name: /^merge, reply to / }).click();
    const toast = page.locator(".nc-toast");
    await expect(toast).toBeVisible({ timeout: 8000 });
    await toast.hover();
    await docked(page, toast);
    await page.unrouteAll({ behavior: "ignoreErrors" });
  }
});

test("keeps every stacked done notice's dismiss button reachable on a short screen", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 235 });
  await serveQuick(page, gateCards(3));
  for (const id of ["c0", "c1", "c2"]) await card(page, id).getByRole("button", { name: /^merge, reply to / }).evaluate((el) => (el as HTMLButtonElement).click());
  const toast = page.locator(".nc-toast");
  await expect(toast).toHaveCount(3, { timeout: 8000 });
  await expect(page.locator(".done-dock")).toHaveAttribute("data-full", "");
  const [dock, tabs] = await Promise.all([page.locator(".done-dock").boundingBox(), page.locator(".phone-bar").boundingBox()]);
  expect(dock!.y + dock!.height).toBeLessThanOrEqual(tabs!.y);
  const last = toast.last();
  await last.hover();
  const dismiss = last.getByRole("button", { name: "Dismiss this notice" });
  await dismiss.click();
  await expect(toast).toHaveCount(2);
});

test("keeps a done notice clear of the phone tabs when Dispatch comes back", async ({ page, isMobile }) => {
  test.skip(!isMobile, "uses the phone tab strip");
  await serveQuick(page, gateCards(2));
  await card(page, "c1").getByRole("button", { name: /^merge, reply to / }).click();
  await page.locator("#vtab-activity").click();
  const toast = page.locator(".nc-toast");
  await expect(toast).toBeVisible({ timeout: 8000 });
  await toast.hover();
  await page.locator("#vtab-dispatch").press("Enter");
  await expect(page.locator(".phone-bar")).toBeVisible();
  await toast.hover();
  await docked(page, toast);
});

test("shows a done notice on phone Glance, above the phone bar", async ({ page, isMobile }) => {
  test.skip(!isMobile, "uses the phone tab strip");
  await serveQuick(page, gateCards(2));
  await card(page, "c1").getByRole("button", { name: /^merge, reply to / }).click();
  const toast = page.locator(".nc-toast");
  await expect(toast).toBeVisible({ timeout: 8000 });
  await toast.hover();
  await phoneSection(page, "Glance");
  await expect(page.locator(".phone-overview")).toBeVisible();
  await toast.hover();
  const [notice, tabs] = await Promise.all([toast.boundingBox(), page.locator(".phone-bar").boundingBox()]);
  expect(notice!.y + notice!.height).toBeLessThanOrEqual(tabs!.y);
  await docked(page, toast);
});

test("shows a new done notice at the top of a scrolled stack, keeps a focused one in view, and keeps the scroll when one goes", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 235 });
  await serveQuick(page, gateCards(6));
  const toast = page.locator(".nc-toast");
  const dock = page.locator(".done-dock");
  const answer = (id: string) => card(page, id).getByRole("button", { name: /^merge, reply to / }).evaluate((el) => (el as HTMLButtonElement).click());
  for (const [i, id] of ["c0", "c1", "c2"].entries()) {
    await answer(id);
    await expect(toast).toHaveCount(i + 1, { timeout: 8000 });
  }
  await dock.hover();
  await dock.evaluate((el) => (el.scrollTop = el.scrollHeight));
  await answer("c3");
  await expect(toast.first()).toHaveText(/widgets#13 answered: merge/, { timeout: 8000 });
  expect(await dock.evaluate((el) => el.scrollTop)).toBe(0);

  const link = toast.last().getByRole("link", { name: "Activity & Settled" });
  await link.focus();
  await answer("c4");
  await expect(toast.first()).toHaveText(/widgets#14 answered: merge/, { timeout: 8000 });
  await expect(link).toBeFocused();
  const [frame, at] = await Promise.all([dock.boundingBox(), link.boundingBox()]);
  expect(at!.y).toBeGreaterThanOrEqual(frame!.y);
  expect(at!.y + at!.height).toBeLessThanOrEqual(frame!.y + frame!.height);

  const kept = await dock.evaluate((el) => el.scrollTop);
  expect(kept).toBeGreaterThan(0);
  await toast.first().getByRole("button", { name: "Dismiss this notice" }).evaluate((el) => (el as HTMLButtonElement).click());
  await expect(toast.first()).not.toHaveText(/widgets#14/);
  await expect(link).toBeFocused();
  const after = await Promise.all([dock.boundingBox(), link.boundingBox()]);
  expect(after[1]!.y).toBeGreaterThanOrEqual(after[0]!.y);
  expect(after[1]!.y + after[1]!.height).toBeLessThanOrEqual(after[0]!.y + after[0]!.height);
});

test("keeps Needs you held while a done notice appears under a still pointer", async ({ page, isMobile }) => {
  test.skip(isMobile, "points a mouse at a desktop pane");
  const cards = gateCards(12);
  const state = { ...boardState(cards), service: { undoSecs: 1 } };
  await serveBoard(page, state);
  const push = await liveStream(page, state);
  await page.route(/\/api\/cards\/[^/]+\/answer$/, (route) => route.fulfill({ status: 200, json: { ok: true } }));
  await page.goto("./");
  await showAll(page);
  await expect(page.locator("article.nc")).toHaveCount(12);
  const hold = (await needsPane(page).locator(".nc-hold").boundingBox())!;
  const at = { x: hold.x + hold.width - 200, y: hold.y + 20 };
  await page.mouse.move(at.x, at.y);
  for (const id of ["c0", "c1"]) await card(page, id).locator('button[data-opt="1"]').evaluate((el) => (el as HTMLButtonElement).click());
  await page.locator("#vtab-dispatch").focus();
  const toast = page.locator(".nc-toast");
  await expect(toast).toHaveCount(2, { timeout: 8000 });
  await page.locator(".done-dock").evaluate((el) => Promise.all(el.getAnimations({ subtree: true }).map((a) => a.finished)));
  expect(await page.evaluate(({ x, y }) => !!document.elementFromPoint(x, y)?.closest(".done-dock"), at)).toBe(true);
  await page.mouse.move(at.x + 1, at.y);
  const before = await card(page, "c1").boundingBox();
  await push({ ...state, rev: 2, cards: cards.slice(1) });
  await expect(needsPane(page).locator(".nc-gone")).toHaveCount(1);
  await page.waitForTimeout(1500);
  expect(await card(page, "c1").boundingBox()).toEqual(before);
});

test("leaves a scrolled pane and its cards still while a done notice appears and fades", async ({ page }) => {
  const cards = gateCards(12);
  const state = { ...boardState(cards), service: { undoSecs: 1 } };
  await serveBoard(page, state);
  const push = await liveStream(page, state);
  await page.route(/\/api\/cards\/[^/]+\/answer$/, (route) => route.fulfill({ status: 200, json: { ok: true } }));
  await page.goto("./");
  await showAll(page);
  const tiles = page.locator("article.nc");
  await expect(tiles).toHaveCount(12);
  const body = needsPane(page).locator(".pane-body");
  const target = "c6";
  await body.evaluate((el, id) => {
    const btn = el.querySelector(`article[data-card="${id}"] button[data-opt="1"]`)!.getBoundingClientRect();
    const frame = el.getBoundingClientRect();
    el.scrollTop += Math.round(btn.top - frame.top - (frame.height - btn.height) / 2);
  }, target);
  expect(await body.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
  await body.evaluate((el, skip) => {
    const w = window as unknown as { __frames: string[]; __stop: boolean };
    w.__frames = [];
    w.__stop = false;
    const sample = () => {
      const cards = [...el.querySelectorAll<HTMLElement>("article.nc")].filter((c) => c.dataset.card !== skip);
      const boxes = cards.map((c) => {
        const r = c.getBoundingClientRect();
        return `${c.dataset.card}:${Math.round(r.left)},${Math.round(r.top)},${Math.round(r.width)}x${Math.round(r.height)}`;
      });
      w.__frames.push(`${el.scrollTop}|${document.querySelector(".nc-toast") ? "toast" : "none"}|${boxes.join(" ")}`);
      if (!w.__stop) requestAnimationFrame(sample);
    };
    sample();
  }, target);

  await card(page, target).getByRole("button", { name: /^merge, reply to / }).click();
  await page.mouse.move(0, 0);
  const toast = page.locator(".nc-toast");
  await expect(toast).toHaveText(/answered: merge/, { timeout: 8000 });
  await push({ ...boardState(cards.filter((c) => c.id !== target)), service: { undoSecs: 1 }, rev: 2 });
  await expect(needsPane(page).locator(".nc-gone")).toBeFocused();
  await toast.hover();
  await docked(page, toast);
  await page.mouse.move(0, 0);
  await expect(toast).toBeHidden({ timeout: 8000 });
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  const frames = await page.evaluate(() => {
    const w = window as unknown as { __frames: string[]; __stop: boolean };
    w.__stop = true;
    return w.__frames;
  });
  const states = frames.map((f) => f.split("|"));
  expect(states.some(([, t]) => t === "toast")).toBe(true);
  expect(states.at(-1)![1]).toBe("none");
  const still = new Set(states.map(([top, , boxes]) => `${top}|${boxes}`));
  expect([...still]).toEqual([`${states[0]![0]}|${states[0]![2]}`]);
});

async function expandPhoneCards(page: Page) {
  const needs = needsPane(page);
  await needs.getByRole("button", { name: /^Show all \d+$/ }).tap();
  await expect(needs.locator("article.nc").nth(1)).toBeFocused();
  await card(page, "c0").focus();
  await needs.locator(".pane-body").evaluate(el => el.scrollTop = 0);
}

test("keeps the next card whole above the phone tabs when a tapped tall card resolves under a done notice", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  const cards = gateCards(6);
  cards[0] = { ...cards[0]!, options: Array.from({ length: 8 }, (_, i) => `Deploy option ${i + 1} to every region and keep the canary running`) };
  const state = { ...boardState(cards), service: { undoSecs: 5 } };
  await serveBoard(page, state);
  const push = await liveStream(page, state);
  await page.route(/\/api\/cards\/[^/]+\/answer$/, (route) => route.fulfill({ status: 200, json: { ok: true } }));
  await page.goto("./");
  await page.setViewportSize({ width: 390, height: 580 });
  await expandPhoneCards(page);
  const body = needsPane(page).locator(".pane-body");
  const next = card(page, "c1");
  await expect(next).toBeAttached();
  const [frame, below] = await Promise.all([body.boundingBox(), next.boundingBox()]);
  expect(below!.y + below!.height).toBeGreaterThan(frame!.y + frame!.height);

  await card(page, "c0").locator('button[data-opt="1"]').tap();
  const toast = page.locator(".nc-toast");
  await expect(toast).toHaveText(/answered: Deploy option 1/, { timeout: 8000 });
  await push({ ...boardState(cards.slice(1)), service: { undoSecs: 5 }, rev: 2 });
  await expect(next).toBeFocused({ timeout: 8000 });
  await expect(toast).toBeVisible();
  await next.evaluate((el) => Promise.all(el.closest("li")!.getAnimations().map((a) => a.finished)));
  expect(await body.evaluate((el) => el.scrollTop)).toBe(0);
  const [view, tabs, box] = await Promise.all([body.boundingBox(), page.locator(".phone-bar").boundingBox(), next.boundingBox()]);
  expect(box!.y).toBeGreaterThanOrEqual(view!.y);
  expect(box!.y + box!.height).toBeLessThanOrEqual(Math.min(view!.y + view!.height, tabs!.y));
});

async function noticeFrames(page: Page) {
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
}

async function noticeLayout(page: Page) {
  await page.evaluate(() => Promise.all(document.getAnimations()
    .filter((a) => !(a instanceof CSSAnimation && a.animationName === "nc-arrive") && Number(a.effect?.getComputedTiming().endTime) < 1000)
    .map((a) => a.finished)));
}

async function holdNotices(page: Page) {
  await page.locator(".nc-toast").evaluateAll((all) => all.forEach((el) => el.dispatchEvent(new PointerEvent("pointerover", { bubbles: true, pointerType: "mouse" }))));
}

const noticeUndoMs = 3000;
const touchAndIdleMs = 6000;

async function noticeBoard(page: Page, cards: unknown[]) {
  await page.clock.install();
  const state = (next: unknown[], rev: number) => ({ ...boardState(next), rev, service: { undoSecs: noticeUndoMs / 1000 } });
  const initial = state(cards, 1);
  await serveBoard(page, initial);
  const emit = await liveStream(page, initial);
  const push = (next: unknown[], rev: number) => emit(state(next, rev));
  const resolve = async (next: unknown[]) => {
    await push(next, 2);
    await expect(needsPane(page).locator(".nc-item[data-gone]").first()).toBeAttached();
    await page.clock.runFor(touchAndIdleMs - noticeUndoMs);
  };
  return { push, resolve };
}

async function answerTop(page: Page, late = false, answer = "merge", compact = false) {
  const cards = gateCards(6);
  cards[0] = { ...cards[0]!, options: [answer, "hold"] };
  const { push, resolve } = await noticeBoard(page, cards);
  const { sent, answered } = await heldReply(page, "c0");
  if (!late) answered();
  await page.goto("./");
  if (compact) {
    await expect(needsPane(page).locator("article.nc")).toHaveCount(1);
    await expect(needsPane(page).locator(".nc-total")).toHaveText("5 more");
  } else {
    await expandPhoneCards(page);
    await page.clock.runFor(500);
    await expect(card(page, "c1")).toBeAttached();
  }
  await card(page, "c0").locator('button[data-opt="1"]').tap();
  await page.clock.runFor(noticeUndoMs);
  return { sent, drop: () => resolve(cards.slice(1)), answered, push, cards };
}

async function clearOfNotice(page: Page, ids: string[], status = "Merge sent widgets#10") {
  const toast = page.locator(".nc-toast");
  const body = needsPane(page).locator(".pane-body");
  await expect(card(page, ids[0]!)).toBeFocused();
  await expect(toast).toBeVisible();
  await noticeLayout(page);
  expect(await body.evaluate((el) => el.scrollTop)).toBe(0);
  const [note, view] = await Promise.all([toast.boundingBox(), body.boundingBox()]);
  const boxes = await Promise.all(ids.map((id) => card(page, id).boundingBox()));
  for (const [i, box] of boxes.entries()) {
    expect(box!.y, `${ids[i]} starts below the notice`).toBeGreaterThanOrEqual(note!.y + note!.height);
    expect(box!.y, `${ids[i]} starts in the pane`).toBeLessThan(view!.y + view!.height);
  }
  expect(new Set(boxes.map((b) => Math.round(b!.y))).size).toBe(1);
  await expect(needsPane(page).locator(".nc-clear")).toHaveText(status);
  await page.clock.runFor(5000);
  await expect(toast).toBeHidden();
  expect(await Promise.all(ids.map((id) => card(page, id).boundingBox()))).toEqual(boxes);
  expect(await body.evaluate((el) => el.scrollTop)).toBe(0);
}

test("advances the phone decision and counter together under a done notice", async ({ page, isMobile }) => {
  test.skip(!isMobile);
  const { drop } = await answerTop(page, false, "merge", true);
  await expect(page.locator(".nc-toast")).toHaveText(/widgets#10 answered: merge/);
  await drop();
  await clearOfNotice(page, ["c1"]);
  await expect(needsPane(page).locator("article.nc")).toHaveCount(1);
  await expect(needsPane(page).locator(".nc-total")).toHaveText("4 more");
});

test("keeps the next card clear of a phone done notice when the top card resolves, and still when it fades", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  const { drop } = await answerTop(page);
  await expect(page.locator(".nc-toast")).toHaveText(/widgets#10 answered: merge/);
  await drop();
  await clearOfNotice(page, ["c1"]);
  const [view, box] = await Promise.all([needsPane(page).locator(".pane-body").boundingBox(), card(page, "c1").boundingBox()]);
  expect(box!.y + box!.height).toBeLessThanOrEqual(view!.y + view!.height);
});

test("keeps both cards of a landscape phone's top row clear of the done notice when the top card resolves", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  await page.setViewportSize({ width: 844, height: 390 });
  const { drop } = await answerTop(page);
  await expect(page.locator(".nc-toast")).toHaveText(/widgets#10 answered: merge/);
  await drop();
  await clearOfNotice(page, ["c1", "c2"]);
});

test("keeps the next card still and clear of a phone done notice whose answer response lands after the card is gone", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  const { sent, drop, answered } = await answerTop(page, true);
  await sent;
  await drop();
  await expect(card(page, "c0")).toHaveCount(0);
  await page.clock.runFor(7000);
  await noticeLayout(page);
  const before = await card(page, "c1").boundingBox();
  answered();
  await expect(page.locator(".nc-toast")).toHaveText(/widgets#10 answered: merge/);
  expect(await card(page, "c1").boundingBox()).toEqual(before);
  await clearOfNotice(page, ["c1"], "c0 resolved");
});

test("keeps the next card clear of a phone done notice when the held change is applied from the Needs you tab", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  const { push, cards } = await answerTop(page);
  await expect(page.locator(".nc-toast")).toHaveText(/widgets#10 answered: merge/);
  await push([...cards.slice(1), gateCards(7)[6]!], 2);
  await expect(needsPane(page).locator(".nc-item[data-gone]")).toHaveCount(1);
  await phoneSection(page, /^Needs you, .*waiting$/);
  await clearOfNotice(page, ["c1"]);
});

test("keeps the next card clear of a late done notice through a later board change", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  const { sent, drop, answered, push, cards } = await answerTop(page, true);
  await sent;
  await drop();
  await expect(card(page, "c0")).toHaveCount(0);
  await page.clock.runFor(7000);
  await noticeLayout(page);
  await push(cards.slice(1, 5), 3);
  await expect(card(page, "c5")).toHaveCount(0);
  await page.clock.runFor(2000);
  const before = await card(page, "c1").boundingBox();
  answered();
  const toast = page.locator(".nc-toast");
  await expect(toast).toHaveText(/widgets#10 answered: merge/);
  await noticeLayout(page);
  const [note, box] = await Promise.all([toast.boundingBox(), card(page, "c1").boundingBox()]);
  expect(box).toEqual(before);
  expect(box!.y).toBeGreaterThanOrEqual(note!.y + note!.height);
});

async function twoNotices(page: Page) {
  const cards = gateCards(6);
  const { resolve } = await noticeBoard(page, cards);
  const { sent, answered } = await heldReply(page, "c1");
  await page.goto("./");
  await expandPhoneCards(page);
  await page.clock.runFor(500);
  await card(page, "c0").locator('button[data-opt="1"]').tap();
  await card(page, "c1").locator('button[data-opt="1"]').tap();
  await page.clock.runFor(noticeUndoMs);
  await sent;
  const toast = page.locator(".nc-toast");
  await expect(toast).toHaveCount(1);
  await holdNotices(page);
  await resolve(cards.slice(2));
  await expect(needsPane(page).locator(".nc-clear")).toHaveText("Merge sent widgets#10");
  await noticeLayout(page);
  return { answered, toast, body: needsPane(page).locator(".pane-body") };
}

test("keeps the next card still and clear when a second done notice lands after the cards", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  const { answered, toast } = await twoNotices(page);
  const before = await card(page, "c2").boundingBox();
  answered();
  await expect(toast).toHaveCount(2);
  await holdNotices(page);
  await noticeLayout(page);
  const [dock, box] = await Promise.all([page.locator(".done-dock").boundingBox(), card(page, "c2").boundingBox()]);
  expect(box).toEqual(before);
  expect(box!.y).toBeGreaterThanOrEqual(dock!.y + dock!.height);
  await expect(toast.first()).toBeInViewport();
  await page.evaluate(() => new Promise((done) => {
    window.dispatchEvent(new Event("resize"));
    requestAnimationFrame(() => requestAnimationFrame(done));
  }));
  expect(await card(page, "c2").boundingBox()).toEqual(before);
});

test("keeps the next card clear of the done notices after the pane scrolls away and back", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  const { answered, toast, body } = await twoNotices(page);
  const before = await card(page, "c2").boundingBox();
  await body.evaluate((el) => el.scrollTo({ top: el.querySelector(".nc-clear")!.getBoundingClientRect().bottom - el.getBoundingClientRect().top + 10 }));
  await noticeFrames(page);
  answered();
  await expect(toast).toHaveCount(2);
  await holdNotices(page);
  await noticeLayout(page);
  await page.setViewportSize({ width: 390, height: 900 });
  await noticeFrames(page);
  await body.evaluate((el) => el.scrollTo({ top: 0 }));
  await noticeFrames(page);
  const [dock, box] = await Promise.all([page.locator(".done-dock").boundingBox(), card(page, "c2").boundingBox()]);
  await expect(toast).toHaveCount(2);
  expect(box).toEqual(before);
  expect(dock!.y + dock!.height).toBeLessThanOrEqual(box!.y);
});

test("keeps the next card clear of a taller second done notice while the whole line is in view", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  const cards = gateCards(6);
  cards[1] = { ...cards[1]!, options: ["Hold the deploy until the canary has run in both regions for a full day and the error budget recovers", "hold"] };
  const { resolve } = await noticeBoard(page, cards);
  const { sent, answered } = await heldReply(page, "c1");
  await page.goto("./");
  await expandPhoneCards(page);
  await page.clock.runFor(500);
  await card(page, "c0").locator('button[data-opt="1"]').tap();
  await card(page, "c1").getByRole("button", { name: /^Hold the deploy .*, reply to c1/ }).tap();
  await needsPane(page).locator(".pane-body").evaluate((el) => el.scrollTo({ top: 0 }));
  await noticeFrames(page);
  await page.clock.runFor(noticeUndoMs);
  await sent;
  const toast = page.locator(".nc-toast");
  await expect(toast).toHaveCount(1);
  await resolve(cards.slice(2));
  await expect(needsPane(page).locator(".nc-clear")).toHaveText("Merge sent widgets#10");
  await noticeLayout(page);
  const first = (await toast.boundingBox())!.height;
  const before = await card(page, "c2").boundingBox();
  answered();
  await expect(toast).toHaveCount(2);
  await holdNotices(page);
  await noticeLayout(page);
  const [dock, newest, box] = await Promise.all([page.locator(".done-dock").boundingBox(), toast.first().boundingBox(), card(page, "c2").boundingBox()]);
  expect(newest!.height).toBeGreaterThan(first);
  expect(box).toEqual(before);
  expect(dock!.y + dock!.height).toBeLessThanOrEqual(box!.y);
});

test("keeps the done notice stack to the newest notice while the pane is scrolled partway past the dashed line", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  const { answered, toast, body } = await twoNotices(page);
  await body.evaluate((el) => el.scrollTo({ top: 12 }));
  await noticeFrames(page);
  const [line, view] = await Promise.all([needsPane(page).locator(".nc-clear").boundingBox(), body.boundingBox()]);
  expect(line!.y).toBeLessThan(view!.y);
  expect(line!.y + line!.height).toBeGreaterThan(view!.y);
  answered();
  await expect(toast).toHaveCount(2);
  await holdNotices(page);
  await noticeLayout(page);
  await noticeFrames(page);
  const [dock, newest] = await Promise.all([page.locator(".done-dock").boundingBox(), toast.first().boundingBox()]);
  expect(newest!.y + newest!.height).toBeLessThanOrEqual(dock!.y + dock!.height + 1);
  expect(dock!.y + dock!.height).toBeLessThanOrEqual(Math.max(line!.y + line!.height, newest!.y + newest!.height) + 1);
});

async function stackedNotices(page: Page) {
  const cards = gateCards(8);
  const { resolve } = await noticeBoard(page, cards);
  await page.route(/\/api\/cards\/[^/]+\/answer$/, (route) => route.fulfill({ status: 200, json: { ok: true } }));
  await page.goto("./");
  await expandPhoneCards(page);
  await page.clock.runFor(500);
  const body = needsPane(page).locator(".pane-body");
  for (const id of ["c2", "c1", "c0"]) await card(page, id).locator('button[data-opt="1"]').tap();
  await body.evaluate((el) => el.scrollTo({ top: 0 }));
  await noticeFrames(page);
  await page.clock.runFor(noticeUndoMs);
  await expect(page.locator(".nc-toast")).toHaveCount(3);
  await holdNotices(page);
  await resolve(cards.slice(3));
  await expect(card(page, "c3")).toBeFocused();
  await expect(page.locator(".nc-toast")).toHaveCount(3);
  await noticeLayout(page);
  return body;
}

for (const height of [390, 300]) {
  test(`keeps a ${height} px tall landscape phone's top row in view and clear of three stacked done notices`, async ({ page }, testInfo) => {
    test.skip(testInfo.project.name !== "phone");
    await page.setViewportSize({ width: 844, height });
    const body = await stackedNotices(page);
    expect(await body.evaluate((el) => el.scrollTop)).toBe(0);
    const [dock, view, first, second] = await Promise.all([page.locator(".done-dock").boundingBox(), body.boundingBox(), card(page, "c3").boundingBox(), card(page, "c4").boundingBox()]);
    for (const box of [first, second]) {
      expect(box!.y).toBeGreaterThanOrEqual(dock!.y + dock!.height);
      expect(box!.y).toBeLessThan(view!.y + view!.height - 40);
    }
    expect(Math.round(first!.y)).toBe(Math.round(second!.y));
    await page.locator(".nc-toast").first().getByRole("button", { name: "Dismiss this notice" }).focus();
    await page.keyboard.press("Enter");
    await expect(page.locator(".nc-toast")).toHaveCount(2);
    await expect(card(page, "c3")).toBeFocused();
    expect(await body.evaluate((el) => el.scrollTop)).toBe(0);
    expect(await card(page, "c3").boundingBox()).toEqual(first);
    if (height === 300) {
      await page.getByRole("button", { name: /^Search and filters/ }).tap();
      await expect.poll(async () => { const [v, b] = await Promise.all([body.boundingBox(), card(page, "c3").boundingBox()]); return v!.y + v!.height - b!.y; }).toBeGreaterThan(40);
      return;
    }
    await page.setViewportSize({ width: 844, height: 300 });
    const view2 = await body.boundingBox();
    await expect.poll(async () => (await card(page, "c3").boundingBox())!.y).toBeLessThan(view2!.y + view2!.height - 40);
    const box2 = await card(page, "c3").boundingBox();
    await expect.poll(async () => { const d = await page.locator(".done-dock").boundingBox(); return d!.y + d!.height; }).toBeLessThanOrEqual(box2!.y);
    await expect(page.locator(".nc-toast").first().getByRole("button", { name: "Dismiss this notice" })).toBeInViewport({ ratio: 1 });
  });
}

test("keeps a landscape phone's top row in view when the pane shrinks while scrolled away from three stacked done notices", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  await page.setViewportSize({ width: 844, height: 390 });
  const body = await stackedNotices(page);
  await body.evaluate((el) => el.scrollTo({ top: 60 }));
  await noticeFrames(page);
  expect(await body.evaluate((el) => el.scrollTop)).toBe(60);
  await page.setViewportSize({ width: 844, height: 300 });
  await noticeFrames(page);
  await body.evaluate((el) => el.scrollTo({ top: 0 }));
  await noticeFrames(page);
  const view = await body.boundingBox();
  await expect.poll(async () => (await card(page, "c3").boundingBox())!.y).toBeLessThan(view!.y + view!.height - 40);
});

async function heldReply(page: Page, id: string) {
  let answered: () => void = () => {};
  const reply = new Promise<void>((done) => (answered = done));
  let asked: () => void = () => {};
  const sent = new Promise<void>((done) => (asked = done));
  await page.route(/\/api\/cards\/[^/]+\/answer$/, async (route) => {
    if (route.request().url().includes(`/${id}/`)) {
      asked();
      await reply;
    }
    await route.fulfill({ status: 200, json: { ok: true } });
  });
  return { sent, answered };
}

async function stillAndClear(page: Page, id: string, answered: () => void) {
  await noticeLayout(page);
  const before = await card(page, id).boundingBox();
  answered();
  const toast = page.locator(".nc-toast");
  await expect(toast).toHaveText(/answered: merge/);
  await noticeLayout(page);
  const [note, box] = await Promise.all([toast.boundingBox(), card(page, id).boundingBox()]);
  expect(box).toEqual(before);
  expect(box!.y).toBeGreaterThanOrEqual(note!.y + note!.height);
}

test("keeps a landscape phone's new top row clear of a late notice for the right-hand card when one board drops the whole row", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  await page.setViewportSize({ width: 844, height: 390 });
  const cards = gateCards(6);
  const { resolve } = await noticeBoard(page, cards);
  const { sent, answered } = await heldReply(page, "c1");
  await page.goto("./");
  await expandPhoneCards(page);
  await page.clock.runFor(500);
  await card(page, "c1").locator('button[data-opt="1"]').tap();
  await page.clock.runFor(noticeUndoMs);
  await sent;
  await resolve(cards.slice(2));
  await expect(card(page, "c1")).toHaveCount(0);
  await expect(needsPane(page).locator(".nc-clear")).toHaveText("c0 resolved");
  await stillAndClear(page, "c3", answered);
});

async function emptyAfterReply(page: Page) {
  const cards = gateCards(2);
  const { push, resolve } = await noticeBoard(page, cards.slice(0, 1));
  const { sent, answered } = await heldReply(page, "c0");
  await page.goto("./");
  await card(page, "c0").locator('button[data-opt="1"]').tap();
  await page.clock.runFor(noticeUndoMs);
  await sent;
  await resolve([]);
  await expect(page.locator(".all-clear")).toBeVisible();
  return { refill: () => push(cards.slice(1), 3), answered };
}

test("keeps the first new card clear of a late notice whose card emptied the list", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  const { refill, answered } = await emptyAfterReply(page);
  await page.clock.runFor(1500);
  await refill();
  await expect(card(page, "c1")).toBeVisible();
  await expect(needsPane(page).locator(".nc-clear")).toHaveText("c0 resolved");
  await stillAndClear(page, "c1", answered);
});

test("keeps the first new card clear of a done notice that showed after its card emptied the list", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  const { refill, answered } = await emptyAfterReply(page);
  answered();
  const toast = page.locator(".nc-toast");
  await expect(toast).toHaveText(/answered: merge/);
  await refill();
  await expect(needsPane(page).locator(".nc-clear")).toHaveText("c0 resolved");
  await noticeLayout(page);
  const [note, box] = await Promise.all([toast.boundingBox(), card(page, "c1").boundingBox()]);
  expect(box!.y).toBeGreaterThanOrEqual(note!.y + note!.height);
});

test("keeps a done notice whole when Search and filters opens on a phone with the line up", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  const { drop } = await answerTop(page);
  const toast = page.locator(".nc-toast");
  await expect(toast).toHaveText(/widgets#10 answered: merge/);
  await drop();
  await expect(needsPane(page).locator(".nc-clear")).toHaveText("Merge sent widgets#10");
  await page.getByRole("button", { name: /^Search and filters/ }).tap();
  await expect(toast.getByRole("button", { name: "Dismiss this notice" })).toBeInViewport({ ratio: 1 });
  expect(await page.locator(".done-dock").evaluate((el) => el.scrollHeight <= el.clientHeight + 1)).toBe(true);
});

test("keeps a done notice whole when a phone turns from landscape to portrait with the line up", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  await page.setViewportSize({ width: 844, height: 390 });
  const { drop } = await answerTop(page);
  const toast = page.locator(".nc-toast");
  await expect(toast).toHaveText(/widgets#10 answered: merge/);
  await holdNotices(page);
  await drop();
  await expect(needsPane(page).locator(".nc-clear")).toHaveText("Merge sent widgets#10");
  const next = card(page, "c1");
  await noticeLayout(page);
  const landscape = await toast.boundingBox();
  for (const width of [390, 320]) {
    await page.setViewportSize({ width, height: 844 });
    await noticeFrames(page);
    await expect(toast.getByRole("button", { name: "Dismiss this notice" })).toBeInViewport({ ratio: 1 });
    expect(await page.locator(".done-dock").evaluate((el) => el.scrollHeight <= el.clientHeight + 1)).toBe(true);
    const [note, box] = await Promise.all([toast.boundingBox(), next.boundingBox()]);
    expect(box!.y).toBeGreaterThanOrEqual(note!.y + note!.height);
    expect(box!.y + box!.height).toBeLessThanOrEqual(844);
    if (width === 320) expect(note!.height).toBeGreaterThan(landscape!.height);
  }
});

for (const scrolled of [8, 24]) {
  test(`keeps a done notice whole when a phone turns from landscape to portrait with the line up and the pane scrolled ${scrolled} px`, async ({ page }, testInfo) => {
    test.skip(testInfo.project.name !== "phone");
    await page.setViewportSize({ width: 844, height: 390 });
    const { drop } = await answerTop(page, false, "merge the whole stack now");
    const toast = page.locator(".nc-toast");
    await expect(toast).toHaveText(/widgets#10 answered: merge the whole stack now/);
    await drop();
    await expect(needsPane(page).locator(".nc-clear")).toHaveText("Back to worker widgets#10");
    await toast.getByRole("link", { name: "Activity & Settled" }).focus();
    const body = needsPane(page).locator(".pane-body");
    await body.evaluate((el, top) => el.scrollTo({ top }), scrolled);
    await noticeLayout(page);
    const wide = (await toast.boundingBox())!.height;
    await page.setViewportSize({ width: 390, height: 844 });
    await expect.poll(async () => (await toast.boundingBox())!.height).toBeGreaterThan(wide);
    await noticeLayout(page);
    expect(await body.evaluate((el) => el.scrollTop)).toBe(scrolled);
    await expect(toast.getByRole("button", { name: "Dismiss this notice" })).toBeInViewport({ ratio: 1 });
    expect(await page.locator(".done-dock").evaluate((el) => el.scrollHeight <= el.clientHeight + 1)).toBe(true);
    const [note, box] = await Promise.all([toast.boundingBox(), card(page, "c1").boundingBox()]);
    expect(box!.y).toBeGreaterThanOrEqual(note!.y + note!.height);
  });
}

test("keeps a late done notice whole when a short landscape phone turns to portrait", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  await page.setViewportSize({ width: 844, height: 277 });
  const { sent, drop, answered } = await answerTop(page, true, "merge the whole stack now");
  await sent;
  await drop();
  await expect(card(page, "c0")).toHaveCount(0);
  await page.clock.runFor(7000);
  answered();
  const toast = page.locator(".nc-toast");
  await expect(toast).toHaveText(/widgets#10 answered: merge the whole stack now/);
  await expect(needsPane(page).locator(".nc-clear")).toBeAttached();
  await toast.getByRole("link", { name: "Activity & Settled" }).focus();
  const wide = (await toast.boundingBox())!.height;
  await page.setViewportSize({ width: 320, height: 844 });
  await expect.poll(async () => (await toast.boundingBox())!.height).toBeGreaterThan(wide);
  await expect.poll(() => page.locator(".done-dock").evaluate((el) => el.scrollHeight <= el.clientHeight + 1)).toBe(true);
  await noticeLayout(page);
  await expect(toast.getByRole("button", { name: "Dismiss this notice" })).toBeInViewport({ ratio: 1 });
  const [note, box] = await Promise.all([toast.boundingBox(), card(page, "c1").boundingBox()]);
  expect(box!.y).toBeGreaterThanOrEqual(note!.y + note!.height);
});

test("keeps the dashed line the notice's height when a phone turns with the line scrolled out of view", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  await page.setViewportSize({ width: 844, height: 390 });
  const { drop } = await answerTop(page);
  const toast = page.locator(".nc-toast");
  await expect(toast).toHaveText(/widgets#10 answered: merge/);
  await drop();
  await expect(needsPane(page).locator(".nc-clear")).toHaveText("Merge sent widgets#10");
  await toast.getByRole("link", { name: "Activity & Settled" }).focus();
  await noticeLayout(page);
  const body = needsPane(page).locator(".pane-body");
  await body.evaluate((el) => el.scrollTo({ top: 120 }));
  await noticeFrames(page);
  expect(await body.evaluate((el) => el.scrollTop)).toBe(120);
  await page.setViewportSize({ width: 500, height: 844 });
  await noticeFrames(page);
  await noticeFrames(page);
  await body.evaluate((el) => el.scrollTo({ top: 0 }));
  await noticeFrames(page);
  const [note, box] = await Promise.all([toast.boundingBox(), card(page, "c1").boundingBox()]);
  expect(box!.y).toBeGreaterThanOrEqual(note!.y + note!.height);
  expect(box!.y).toBeLessThanOrEqual(note!.y + note!.height + 16);
});

test("follows Activity & Settled from the keyboard into the view and lets the done notice fade", async ({ page }) => {
  await page.clock.install();
  await serveQuick(page, gateCards(2));
  await card(page, "c1").getByRole("button", { name: /^merge, reply to / }).click();
  await page.clock.runFor(1000);
  await page.mouse.move(0, 0);
  const toast = page.locator(".nc-toast");
  await expect(toast).toBeVisible({ timeout: 8000 });
  const link = toast.getByRole("link", { name: "Activity & Settled" });
  await link.focus();
  await link.press("Enter");
  await expect(page.locator("#vtab-activity")).toHaveAttribute("aria-selected", "true");
  await expect.poll(() => page.evaluate(() => !!document.activeElement?.closest(".nc-toast"))).toBe(false);
  await page.clock.runFor(5000);
  await expect(toast).toBeHidden();
});

test("moves focus off the done notice when Activity & Settled is followed from the Activity view", async ({ page }) => {
  await page.clock.install();
  await serveQuick(page, gateCards(2));
  await card(page, "c1").getByRole("button", { name: /^merge, reply to / }).click();
  await page.clock.runFor(1000);
  const toast = page.locator(".nc-toast");
  await expect(toast).toBeVisible({ timeout: 8000 });
  await page.locator("#vtab-activity").click();
  await expect(page.locator("#vtab-activity")).toHaveAttribute("aria-selected", "true");
  await page.mouse.move(0, 0);
  const link = toast.getByRole("link", { name: "Activity & Settled" });
  await link.focus();
  await link.press("Enter");
  await expect.poll(() => page.evaluate(() => !!document.activeElement?.closest(".nc-toast"))).toBe(false);
  await page.clock.runFor(5000);
  await expect(toast).toBeHidden();
});

test("leaves the view alone when Activity & Settled is ctrl-clicked", async ({ page, isMobile }) => {
  test.skip(isMobile, "uses a desktop modifier click");
  await serveQuick(page, gateCards(2));
  await card(page, "c1").getByRole("button", { name: /^merge, reply to / }).click();
  const toast = page.locator(".nc-toast");
  await expect(toast).toBeVisible({ timeout: 8000 });
  const opened = page.context().waitForEvent("page");
  await toast.getByRole("link", { name: "Activity & Settled" }).click({ modifiers: ["ControlOrMeta"] });
  await (await opened).close();
  await expect(page.locator("#vtab-dispatch")).toHaveAttribute("aria-selected", "true");
});

test("moves focus to the view tab when a done notice is dismissed while another pane is maximized", async ({ page, isMobile }) => {
  test.skip(isMobile, "maximizes a desktop pane");
  await serveQuick(page, gateCards(2));
  await card(page, "c1").getByRole("button", { name: /^merge, reply to / }).click();
  const toast = page.locator(".nc-toast");
  await expect(toast).toBeVisible({ timeout: 8000 });
  await page.getByRole("button", { name: "Maximize Issues in progress" }).click();
  const dismiss = toast.getByRole("button", { name: "Dismiss this notice" });
  await dismiss.focus();
  await dismiss.press("Enter");
  await expect(toast).toBeHidden();
  await expect(page.locator("#vtab-dispatch")).toBeFocused();
});

test("keeps the done notice beneath an open details drawer", async ({ page }) => {
  await serveQuick(page, gateCards(2));
  await card(page, "c1").getByRole("button", { name: /^merge, reply to / }).click();
  const toast = page.locator(".nc-toast");
  await expect(toast).toBeVisible({ timeout: 8000 });
  await toast.getByRole("link", { name: "Activity & Settled" }).focus();
  await card(page, "c0").locator(".nc-title").click();
  await expect(page.locator(".insp-scrim")).toBeVisible();
  const box = (await toast.boundingBox())!;
  const top = await page.evaluate(([x, y]) => !!document.elementFromPoint(x!, y!)?.closest(".nc-toast"), [box.x + box.width / 2, box.y + box.height / 2]);
  expect(top).toBe(false);
});

test("moves focus to Expand Needs you when a done notice is dismissed under a collapsed pane", async ({ page, isMobile }) => {
  test.skip(isMobile, "collapses a desktop pane");
  await serveQuick(page, gateCards(2));
  await card(page, "c1").getByRole("button", { name: /^merge, reply to / }).click();
  const toast = page.locator(".nc-toast");
  await expect(toast).toBeVisible({ timeout: 8000 });
  await page.getByRole("button", { name: "Collapse Needs you" }).press("Enter");
  const dismiss = toast.getByRole("button", { name: "Dismiss this notice" });
  await dismiss.focus();
  await dismiss.press("Enter");
  await expect(toast).toBeHidden();
  await expect(page.getByRole("button", { name: "Expand Needs you" })).toBeFocused();
});

test.describe("top bottleneck badge", () => {
  const held = (n: number) => Array.from({ length: n }, (_, i) => `acme/widgets#${i + 60}`);
  const longFlow = (n: number) => ({
    ...flowOf([0, 0, 0, 0], 1),
    topBottleneck: { issueId: issue(1), cardId: "c1", initiativeId: null, directCount: n, directIssues: held(n), transitiveCount: n, transitiveIssues: held(n), crossScopeIssues: [] },
  });

  async function serveBottleneck(page: Page, n = 8, count = 4, shape: (cards: ReturnType<typeof gateCards>) => unknown[] = (c) => c) {
    const state = { ...boardState(shape(gateCards(count))), flow: true };
    await serveBoard(page, state);
    await holdStream(page, state);
    await page.route(/\/api\/flow$/, (route) => route.fulfill({ status: 200, json: longFlow(n) }));
    await page.goto("./");
    await expandDecisions(page);
    await expect(page.locator('[data-pane="needs"] article.nc')).toHaveCount(count);
    return card(page, "c1").getByRole("button", { name: new RegExp(`^widgets#11 is the top bottleneck: widgets#11 holds ${n} direct`) });
  }

  const tip = (page: Page) => page.locator(".nc-bn-tip");

  test("keeps the badge's tile as tall as its neighbours at every grid width", async ({ page, isMobile }) => {
    test.skip(isMobile, "resizes a desktop viewport");
    await page.setViewportSize({ width: 2000, height: 1250 });
    const badge = await serveBottleneck(page, 8, 4, (cards) => cards.map((c, i) => (i === 3 ? { ...c, moveOffer: true } : i < 2 ? { ...c, link: `https://app.t3.codes/threads/p/t${i}` } : c)));
    await expect(badge).toBeVisible();
    await expect(card(page, "c1").getByRole("link", { name: "Open thread widgets#11 for c1" })).toBeVisible();
    await expect(card(page, "c3").getByRole("button", { name: /^Discuss / })).toHaveCount(0);
    await expect(card(page, "c1").getByRole("button", { name: /^Inspect/ })).toHaveCount(0);
    const tiles = page.locator('[data-pane="needs"] article.nc');
    for (const labels of [false, true]) {
      if (labels) await fromMenu(page, "Show text labels");
      for (const width of [1800, 1100, 790, 786, 720, 412, 401, 400, 399, 380, 300, 260]) {
        await slot(page, width);
        const heights = await tiles.evaluateAll((els) => els.map((el) => Math.round(el.getBoundingClientRect().height)));
        const bare = await page.evaluate(() => {
          const slots = [...document.querySelectorAll<HTMLElement>("article.nc .nc-bn-slot")];
          for (const el of slots) el.style.display = "none";
          const h = [...document.querySelectorAll<HTMLElement>('[data-pane="needs"] article.nc')].map((el) => Math.round(el.getBoundingClientRect().height));
          for (const el of slots) el.style.display = "";
          return h;
        });
        expect(heights, `labels ${labels}, width ${width}, with the badge and without`).toEqual(bare);
        expect(new Set(heights.slice(0, 3)).size, `labels ${labels}, width ${width}: ${heights.join(", ")}`).toBe(1);
        const [b, quick, before] = await Promise.all([
          card(page, "c1").locator(".nc-bn-slot").boundingBox(),
          card(page, "c1").locator(".nc-quick").boundingBox(),
          card(page, "c1").locator(".nc-quick > .icon-btn-wrap").last().boundingBox(),
        ]);
        expect(b!.width, `width ${width}: the badge keeps room to be seen and tapped`).toBeGreaterThanOrEqual(32);
        expect(b!.y + b!.height).toBeLessThanOrEqual(quick!.y + quick!.height + 0.5);
        expect(b!.x + b!.width).toBeLessThanOrEqual(quick!.x + quick!.width + 0.5);
        if (Math.abs(b!.y + b!.height / 2 - (before!.y + before!.height / 2)) < before!.height / 2) expect(b!.x, `width ${width}`).toBeGreaterThanOrEqual(before!.x + before!.width);
        const hit = await page.evaluate(([x, y]) => document.elementFromPoint(x!, y!)?.closest(".nc-bn") === null, [before!.x + before!.width - 2, before!.y + before!.height / 2]);
        expect(hit, `width ${width}: the quick action's right edge is its own`).toBe(true);
      }
    }
  });

  test("shows the full chain on hover and on keyboard focus", async ({ page, isMobile }) => {
    test.skip(isMobile, "uses a mouse and a desktop keyboard");
    await page.setViewportSize({ width: 1280, height: 900 });
    const badge = await serveBottleneck(page);
    const name = (await badge.getAttribute("aria-label"))!;
    const chain = name.slice(name.indexOf(": ") + 2);
    await expect(tip(page)).toHaveCount(0);
    await badge.hover();
    await expect(tip(page)).toBeVisible();
    await expect(tip(page)).toHaveText(chain);
    const [t, b] = await Promise.all([tip(page).boundingBox(), badge.boundingBox()]);
    expect(t!.x).toBeGreaterThanOrEqual(0);
    expect(t!.x + t!.width).toBeLessThanOrEqual(1280);
    expect(t!.y >= b!.y + b!.height || t!.y + t!.height <= b!.y).toBe(true);
    expect(await tip(page).evaluate((el) => el.scrollHeight <= el.clientHeight && el.scrollWidth <= el.clientWidth)).toBe(true);
    await page.mouse.move(0, 0);
    await expect(tip(page)).toHaveCount(0);
    await card(page, "c1").getByRole("button", { name: /^Discuss / }).focus();
    await page.keyboard.press("Tab");
    await expect(badge).toBeFocused();
    await expect(tip(page)).toHaveText(chain);
    await page.keyboard.press("Escape");
    await expect(tip(page)).toHaveCount(0);
  });

  test("keeps a chain taller than the viewport inside it, scrollable by wheel and keys", async ({ page, isMobile }) => {
    test.skip(isMobile, "uses a mouse and a desktop keyboard");
    await page.setViewportSize({ width: 1280, height: 720 });
    const badge = await serveBottleneck(page, 150);
    await badge.hover();
    await expect(tip(page)).toBeVisible();
    const [t, chip] = await Promise.all([tip(page).boundingBox(), badge.locator(".nc-bn-chip").boundingBox()]);
    expect(t!.y).toBeGreaterThanOrEqual(0);
    expect(t!.y + t!.height).toBeLessThanOrEqual(720);
    expect(t!.y >= chip!.y + chip!.height || t!.y + t!.height <= chip!.y).toBe(true);
    const hit = await page.evaluate(([x, y]) => !!document.elementFromPoint(x!, y!)?.closest(".nc-bn"), [chip!.x + chip!.width / 2, chip!.y + chip!.height / 2]);
    expect(hit).toBe(true);
    expect(await tip(page).evaluate((el) => el.scrollHeight > el.clientHeight)).toBe(true);
    await tip(page).hover();
    await page.mouse.wheel(0, 200);
    await expect.poll(() => tip(page).evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
    await page.mouse.move(0, 0);
    await expect(tip(page)).toHaveCount(0);
    await card(page, "c1").getByRole("button", { name: /^Discuss / }).focus();
    await page.keyboard.press("Tab");
    await expect(badge).toBeFocused();
    await page.keyboard.press("ArrowDown");
    await expect.poll(() => tip(page).evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
  });

  test("keeps the chain open while the pointer moves onto it, and Escape closes a hovered chain", async ({ page, isMobile }) => {
    test.skip(isMobile, "uses a mouse and a desktop keyboard");
    await page.setViewportSize({ width: 1280, height: 900 });
    const badge = await serveBottleneck(page);
    await badge.hover();
    await expect(tip(page)).toBeVisible();
    const t = await tip(page).boundingBox();
    await page.mouse.move(t!.x + t!.width / 2, t!.y + t!.height / 2, { steps: 8 });
    await page.waitForTimeout(400);
    await expect(tip(page)).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(tip(page)).toHaveCount(0);
    await expect(badge).not.toBeFocused();
    await page.mouse.move(0, 0);
    await card(page, "c1").getByRole("button", { name: /^Discuss / }).focus();
    await page.keyboard.press("Tab");
    await page.keyboard.press("Escape");
    await expect(tip(page)).toHaveCount(0);
    await badge.hover();
    await expect(tip(page)).toBeVisible();
  });

  test("moves a pinned chain with its badge when the grid reflows", async ({ page, isMobile }) => {
    test.skip(isMobile, "resizes a desktop viewport");
    await page.setViewportSize({ width: 1900, height: 1000 });
    const badge = await serveBottleneck(page);
    await badge.click();
    await page.mouse.move(0, 0);
    await expect(tip(page)).toBeVisible();
    const offset = async () => {
      const [t, b] = await Promise.all([tip(page).boundingBox(), badge.boundingBox()]);
      return Math.round(t!.x + t!.width - (b!.x + b!.width));
    };
    const was = await offset();
    const x = (await badge.boundingBox())!.x;
    await page.setViewportSize({ width: 1450, height: 1000 });
    await expect.poll(async () => (await badge.boundingBox())!.x).not.toBe(x);
    await expect.poll(offset).toBe(was);
    await slot(page, 800);
    await expect.poll(offset).toBe(was);
  });

  test("puts a pinned chain back beside its badge after the badge scrolls out and back", async ({ page, isMobile }) => {
    test.skip(isMobile, "uses a mouse");
    await page.setViewportSize({ width: 900, height: 700 });
    const badge = await serveBottleneck(page, 8, 12);
    await badge.click();
    await page.mouse.move(0, 0);
    await expect(tip(page)).toBeVisible();
    const scroller = page.locator('[data-pane="needs"] .pane-body');
    const right = async () => {
      const [t, b] = await Promise.all([tip(page).boundingBox(), badge.boundingBox()]);
      return Math.round(t!.x + t!.width - (b!.x + b!.width));
    };
    const was = await right();
    const at = await scroller.evaluate((el) => el.scrollTop);
    await scroller.evaluate((el) => (el.scrollTop = el.scrollHeight));
    await expect(tip(page)).toBeHidden();
    await scroller.evaluate((el, top) => (el.scrollTop = top), at);
    await expect(tip(page)).toBeVisible();
    expect(await right()).toBe(was);
  });

  test("swallows a tap on the pinned chain so nothing under it answers", async ({ page, isMobile }) => {
    test.skip(!isMobile, "taps a touch screen");
    await page.clock.install();
    const posts: string[] = [];
    await page.route(/\/api\/cards\/[^/]+\/(answer|dismiss)$/, async (route) => {
      posts.push(new URL(route.request().url()).pathname);
      await route.fulfill({ status: 200, json: { ok: true } });
    });
    const badge = await serveBottleneck(page, 60);
    await badge.tap();
    await expect(tip(page)).toBeVisible();
    const covered = await page.evaluate(() => {
      const t = document.querySelector<HTMLElement>(".nc-bn-tip")!.getBoundingClientRect();
      for (const b of document.querySelectorAll<HTMLElement>("article.nc .nc-answer")) {
        const r = b.getBoundingClientRect();
        const x = r.left + r.width / 2;
        const y = r.top + r.height / 2;
        if (x > t.left && x < t.right && y > t.top && y < t.bottom) return { x, y, name: b.getAttribute("aria-label") };
      }
      return null;
    });
    expect(covered, "the chain covers an answer button").not.toBeNull();
    await page.touchscreen.tap(covered!.x, covered!.y);
    await expect(tip(page)).toBeVisible();
    await page.clock.runFor(6000);
    expect(posts, `tapped over ${covered!.name}`).toEqual([]);
  });

  test("keeps the badge's touch target off the quick actions beside it, with text labels on", async ({ page, isMobile }) => {
    test.skip(!isMobile, "taps a touch screen");
    const badge = await serveBottleneck(page);
    await fromMenu(page, "Show text labels");
    const discuss = card(page, "c1").getByRole("button", { name: /^Discuss / });
    const [b, d] = await Promise.all([badge.boundingBox(), discuss.boundingBox()]);
    const apart = b!.x >= d!.x + d!.width || b!.y >= d!.y + d!.height || b!.y + b!.height <= d!.y;
    expect(apart).toBe(true);
    await page.touchscreen.tap(d!.x + d!.width - 4, d!.y + d!.height - 4);
    await expect(tip(page)).toHaveCount(0);
  });

  test("keeps every tile's quick icons 44px targets on one line beside the badge", async ({ page }, testInfo) => {
    test.skip(testInfo.project.name !== "phone");
    const badge = await serveBottleneck(page, 8, 4, (cards) => cards.map((c, i) => ({ ...c, link: `https://app.t3.codes/threads/p/t${i}` })));
    await expect(badge).toBeVisible();
    for (const labels of [false, true]) {
      if (labels) await fromMenu(page, "Show text labels");
      for (const width of [390, 320]) {
        await page.setViewportSize({ width, height: 844 });
        for (const id of ["c0", "c1", "c2", "c3"]) {
          const icons = card(page, id).locator(".nc-quick").locator(".nc-full, .nc-thr, .nc-rep, .nc-dis");
          await expect(icons).toHaveCount(4);
          const boxes = await icons.evaluateAll((els) => els.map((el) => el.getBoundingClientRect().toJSON() as DOMRect));
          const at = `labels ${labels}, width ${width}, ${id}`;
          for (const b of boxes) {
            expect(b.width, at).toBeGreaterThanOrEqual(44);
            expect(b.height, at).toBeGreaterThanOrEqual(44);
          }
          expect(new Set(boxes.map((b) => Math.round(b.top))).size, `${at}: one line`).toBe(1);
          for (let i = 1; i < boxes.length; i++) expect(boxes[i]!.left, at).toBeGreaterThanOrEqual(boxes[i - 1]!.right - 0.5);
          const tile = (await card(page, id).boundingBox())!;
          expect(boxes.at(-1)!.right, at).toBeLessThanOrEqual(tile.x + tile.width);
        }
        const [slotBox, last] = await Promise.all([card(page, "c1").locator(".nc-bn-slot").boundingBox(), card(page, "c1").locator(".nc-dis").boundingBox()]);
        expect(Math.abs(slotBox!.y + slotBox!.height / 2 - (last!.y + last!.height / 2)), `labels ${labels}, width ${width}: the badge shares the row`).toBeLessThan(last!.height / 2);
        expect(slotBox!.x, `labels ${labels}, width ${width}`).toBeGreaterThanOrEqual(last!.x + last!.width - 0.5);
      }
    }
  });

  for (const icons of [4, 3]) {
    test(`keeps ${icons} quick icons 44px targets on one line and the badge whole in a narrow touch pane`, async ({ page }, testInfo) => {
      test.skip(testInfo.project.name !== "phone");
      await page.setViewportSize({ width: 800, height: 900 });
      const badge = await serveBottleneck(page, 8, 4, (cards) => cards.map((c, i) => (icons === 4 || i !== 1 ? { ...c, link: `https://app.t3.codes/threads/p/t${i}` } : c)));
      await fromMenu(page, "Edit layout");
      await page.getByLabel("Presets").selectOption({ label: "Classic 3-Column" });
      await page.getByRole("toolbar", { name: "Edit layout" }).getByRole("button", { name: "Done" }).click();
      const scroller = page.locator('[data-pane="needs"] .pane-body');
      for (const labels of [false, true]) {
        if (labels) await fromMenu(page, "Show text labels");
        await badge.scrollIntoViewIfNeeded();
        const row = (await card(page, "c1").locator(".nc-quick").boundingBox())!;
        const at = `labels ${labels}, row ${row.width}px`;
        expect(row.width, "the pane is too narrow for four 44px targets beside the badge").toBeLessThan(4 * 44 + 34);
        for (const id of ["c0", "c1", "c2", "c3"]) {
          const boxes = await card(page, id).locator(".nc-quick").locator(".nc-full, .nc-thr, .nc-rep, .nc-dis").evaluateAll((els) => els.map((el) => el.getBoundingClientRect().toJSON() as DOMRect));
          expect(boxes, `${at}, ${id}`).toHaveLength(id === "c1" ? icons : 4);
          for (const x of boxes) {
            expect(x.width, `${at}, ${id}`).toBeGreaterThanOrEqual(44);
            expect(x.height, `${at}, ${id}`).toBeGreaterThanOrEqual(44);
          }
          expect(new Set(boxes.map((x) => Math.round(x.top))).size, `${at}, ${id}: one line`).toBe(1);
        }
        const [b, tile, last] = await Promise.all([badge.boundingBox(), card(page, "c1").boundingBox(), card(page, "c1").locator(".nc-quick > .icon-btn-wrap").last().boundingBox()]);
        expect(b!.x + b!.width, `${at}: the badge stays inside its tile`).toBeLessThanOrEqual(tile!.x + tile!.width);
        const beside = b!.x >= last!.x + last!.width - 0.5 && Math.abs(b!.y + b!.height / 2 - (last!.y + last!.height / 2)) < last!.height / 2;
        expect(beside, `${at}: the badge ${icons === 3 ? "shares" : "leaves"} the icons' line`).toBe(icons === 3);
        if (!beside) expect(b!.y, `${at}: the badge sits under the icons`).toBeGreaterThanOrEqual(last!.y + last!.height - 0.5);
        const edge = await page.evaluate(([x, y]) => !!document.elementFromPoint(x!, y!)?.closest(".nc-bn"), [b!.x + b!.width - 2, b!.y + b!.height / 2]);
        expect(edge, `${at}: the badge's right edge is its own`).toBe(true);
        expect(await scroller.evaluate((el) => el.scrollWidth - el.clientWidth), at).toBeLessThanOrEqual(0);
      }
    });
  }

  test("shows the full chain on a tap", async ({ page, isMobile }) => {
    test.skip(!isMobile, "taps a touch screen");
    const badge = await serveBottleneck(page);
    await badge.tap();
    await expect(tip(page)).toBeVisible();
    await expect(tip(page)).toContainText("widgets#11 holds 8 direct");
    await card(page, "c0").locator(".nc-top").tap();
    await expect(tip(page)).toHaveCount(0);
  });
});

test.describe("holding cards still while the pane is in use", () => {
  async function setUp(page: Page, how: "hover" | "focus" | "none", bnAt: number | null = null, width = 0) {
    await page.clock.install();
    await page.setViewportSize({ width: 2000, height: 1250 });
    await page.addInitScript(() => {
      const seen: number[] = [];
      Object.assign(window, { __moves: seen });
      const animate = Element.prototype.animate;
      Element.prototype.animate = function (frames, opts) {
        seen.push(typeof opts === "number" ? opts : Number(opts?.duration ?? 0));
        return animate.call(this, frames, opts);
      };
    });
    const cards = gateCards(4);
    const first = { ...boardState(cards), flow: true };
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    let flow = flowOf([0, 0, 0, 0], bnAt);
    let flows = 0;
    await page.route(/\/api\/flow$/, (route) => {
      flows += 1;
      return route.fulfill({ status: 200, json: flow });
    });
    await page.goto("./");
    const needs = page.locator('[data-pane="needs"]');
    await expect(needs.locator("article.nc")).toHaveCount(4);
    if (width) await slot(page, width);
    const target = card(page, "c2");
    if (how === "hover") await target.locator(".nc-top").hover();
    else if (how === "focus") {
      await target.getByRole("button", { name: /^merge, reply to / }).focus();
      await page.mouse.move(0, 0);
    }
    const before = await boxes(page, "c2");
    const release = async () => {
      if (how === "hover") await page.mouse.move(0, 0);
      else await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
      await page.clock.runFor(1000);
    };
    return {
      cards,
      first,
      emit,
      needs,
      before,
      release,
      setFlow: (next: unknown) => (flow = next as typeof flow),
      flows: () => flows,
    };
  }

  async function boxes(page: Page, id: string) {
    const c = card(page, id);
    return [await c.boundingBox(), await c.getByRole("button", { name: /^merge, reply to / }).boundingBox()];
  }

  async function still(page: Page, id: string, before: Awaited<ReturnType<typeof boxes>>) {
    const now = await boxes(page, id);
    for (const [i, b] of before.entries()) {
      for (const k of ["x", "y", "width", "height"] as const) expect(now[i]![k]).toBeCloseTo(b![k], 0);
    }
  }

  const order = (page: Page) => page.locator('[data-pane="needs"] article.nc').evaluateAll((els) => els.map((el) => el.getAttribute("data-card")));

  for (const how of ["hover", "focus"] as const) {
    test(`keeps the ${how === "hover" ? "hovered" : "focused"} card still when a higher-ranked card arrives`, async ({ page, isMobile }) => {
      test.skip(isMobile, "uses a wide desktop pane");
      const s = await setUp(page, how);
      const blocker = { ...s.cards[0]!, id: "c9", kind: "blocker", label: "widgets#19", ticket: "thread-9", token: "tok-9", text: "CI is red", options: [] };
      await s.emit({ ...s.first, rev: 2, cards: [...s.cards, blocker] });
      await expect(s.needs.getByRole("button", { name: "Show 1 new - 1 blocker in Needs you" })).toBeVisible();
      await page.clock.runFor(1500);
      await still(page, "c2", s.before);
      await s.release();
      await expect.poll(() => order(page)).toEqual(["c9", "c0", "c1", "c2"]);
      await expect(s.needs.getByRole("button", { name: "Show all 5" })).toBeVisible();
    });

    test(`keeps the ${how === "hover" ? "hovered" : "focused"} card still when an earlier card resolves`, async ({ page, isMobile }) => {
      test.skip(isMobile, "uses a wide desktop pane");
      const s = await setUp(page, how);
      const gone = await card(page, "c0").boundingBox();
      await s.emit({ ...s.first, rev: 2, cards: s.cards.slice(1) });
      const stand = s.needs.locator(".nc-gone");
      await expect(stand).toHaveText("c0 resolved");
      await page.clock.runFor(5000);
      await still(page, "c2", s.before);
      const box = await stand.boundingBox();
      expect(box!.height).toBeCloseTo(gone!.height, 0);
      expect(box!.y).toBeCloseTo(gone!.y, 0);
      await s.release();
      await expect.poll(() => order(page)).toEqual(["c1", "c2", "c3"]);
      await expect(stand).toHaveCount(0);
    });

    test(`keeps the ${how === "hover" ? "hovered" : "focused"} card still when impact ranks change`, async ({ page, isMobile }) => {
      test.skip(isMobile, "uses a wide desktop pane");
      const s = await setUp(page, how);
      const was = s.flows();
      s.setFlow(flowOf([0, 0, 1, 5]));
      await s.emit({ ...s.first, rev: 2 });
      await expect.poll(() => s.flows()).toBeGreaterThan(was);
      await expect(s.needs.locator(".nc-wait")).toHaveText("Order updates when you move away");
      await still(page, "c2", s.before);
      expect(await order(page)).toEqual(["c0", "c1", "c2", "c3"]);
      await page.evaluate(() => ((window as unknown as { __moves: number[] }).__moves.length = 0));
      await s.release();
      await expect.poll(() => order(page)).toEqual(["c3", "c2", "c0", "c1"]);
      const moves = await page.evaluate(() => (window as unknown as { __moves: number[] }).__moves);
      expect(moves.length).toBeGreaterThan(0);
      for (const ms of moves) expect(ms).toBeLessThanOrEqual(200);
    });
  }

  async function resolveC1(page: Page, s: Awaited<ReturnType<typeof setUp>>, how: "answer" | "snooze", keys: boolean) {
    const posted = page.waitForRequest(/\/api\/cards\/c1\/(answer|snooze)$/, { timeout: 10_000 });
    await page.route(/\/api\/cards\/[^/]+\/(answer|snooze)$/, (route) => route.fulfill({ status: 200, json: { ok: true, card: "c1" } }));
    const c1 = card(page, "c1");
    if (how === "snooze") {
      await c1.getByRole("button", { name: "More for c1 widgets#11" }).click();
      await page.getByRole("menuitem", { name: "Snooze 1 hour, c1 widgets#11" }).click();
    } else if (keys) {
      await c1.getByRole("button", { name: /^merge, reply to c1 / }).focus();
      await page.keyboard.press("Enter");
    } else await c1.getByRole("button", { name: /^merge, reply to c1 / }).click();
    if (how === "answer") await page.clock.runFor(5000);
    await posted;
    const rest = s.cards.filter((c) => c.id !== "c1");
    const asleep = { ...s.cards[1]!, snoozedUntil: new Date(Date.now() + 3600_000).toISOString() };
    await s.emit({ ...s.first, rev: 2, cards: how === "snooze" ? [...rest, asleep] : rest });
    const stand = s.needs.locator(".nc-gone");
    await expect(stand).toHaveText(how === "snooze" ? "c1 snoozed" : "Merge sent widgets#11");
    await expect(stand).toBeFocused();
    return stand;
  }

  async function pointAt(page: Page, at: Locator, steps = 4) {
    const box = (await at.boundingBox())!;
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2, { steps });
  }

  for (const how of ["answer", "snooze"] as const) {
    test(`keeps the stand-in a mouse ${how} left while the pointer is anywhere in Needs you, and clears it once the pointer moves to Initiatives and stays out the idle second`, async ({ page, isMobile }) => {
      test.skip(isMobile, "points a mouse at a desktop pane");
      const s = await setUp(page, "hover");
      const stand = await resolveC1(page, s, how, false);
      await page.clock.runFor(1500);
      await expect(stand).toHaveCount(1);
      const title = s.needs.locator(".pane-title");
      await pointAt(page, title);
      await page.clock.runFor(1500);
      await expect(stand).toHaveCount(1);
      const initiatives = page.locator('.pane[data-pane="initiatives"]');
      await pointAt(page, initiatives);
      await page.clock.runFor(300);
      await pointAt(page, title);
      await page.clock.runFor(1500);
      await expect(stand).toHaveCount(1);
      await pointAt(page, initiatives);
      await page.clock.runFor(1000);
      await expect(stand).toHaveCount(0);
      await expect(s.needs.locator(".nc-wait")).toHaveCount(0);
      expect(await order(page)).toEqual(["c0", "c2", "c3"]);
    });
  }

  test("holds a hovered Needs you title again once the pane is expanded under the pointer", async ({ page, isMobile }) => {
    test.skip(isMobile, "points a mouse at a desktop pane");
    const s = await setUp(page, "hover");
    await s.needs.getByRole("button", { name: "Collapse Needs you" }).click();
    await expect(s.needs).toHaveAttribute("data-folded", /.+/);
    await page.clock.runFor(1500);
    await s.needs.getByRole("button", { name: "Expand Needs you" }).click();
    await expect(s.needs).not.toHaveAttribute("data-folded");
    await page.clock.runFor(1500);
    const blocker = { ...s.cards[0]!, id: "c9", kind: "blocker", label: "widgets#19", ticket: "thread-9", token: "tok-9", text: "CI is red", options: [] };
    await s.emit({ ...s.first, rev: 2, cards: [...s.cards, blocker] });
    await expect(s.needs.getByRole("button", { name: "Show 1 new - 1 blocker in Needs you" })).toBeVisible();
    expect(await order(page)).toEqual(["c0", "c1", "c2", "c3"]);
  });

  test("lets go of Needs you after Collapse and Expand are tapped", async ({ page, isMobile }) => {
    test.skip(!isMobile, "taps a touch screen");
    const s = await setUp(page, "none");
    await s.needs.getByRole("button", { name: "Collapse Needs you" }).tap();
    await expect(s.needs).toHaveAttribute("data-folded", /.+/);
    await s.needs.getByRole("button", { name: "Expand Needs you" }).tap();
    await expect(s.needs).not.toHaveAttribute("data-folded");
    await page.clock.runFor(6500);
    const blocker = { ...s.cards[0]!, id: "c9", kind: "blocker", label: "widgets#19", ticket: "thread-9", token: "tok-9", text: "CI is red", options: [] };
    await s.emit({ ...s.first, rev: 2, cards: [...s.cards, blocker] });
    await expect.poll(() => order(page)).toEqual(["c9", "c0", "c1", "c2"]);
  });

  test("holds Needs you again when the pointer comes straight to its title after another window had focus", async ({ page, isMobile }) => {
    test.skip(isMobile, "points a mouse at a desktop pane");
    const s = await setUp(page, "hover");
    await page.evaluate(() => window.dispatchEvent(new Event("blur")));
    await pointAt(page, page.locator('.pane[data-pane="initiatives"]'));
    await pointAt(page, s.needs.locator(".pane-title"), 1);
    await page.mouse.move(...(await s.needs.locator(".pane-title").boundingBox().then((b) => [b!.x + 4, b!.y + b!.height / 2] as const)));
    await page.clock.runFor(1500);
    const blocker = { ...s.cards[0]!, id: "c9", kind: "blocker", label: "widgets#19", ticket: "thread-9", token: "tok-9", text: "CI is red", options: [] };
    await s.emit({ ...s.first, rev: 2, cards: [...s.cards, blocker] });
    await expect(s.needs.getByRole("button", { name: "Show 1 new - 1 blocker in Needs you" })).toBeVisible();
    expect(await order(page)).toEqual(["c0", "c1", "c2", "c3"]);
  });

  test("keeps holding on the stand-in a keyboard answer left after the pointer moves to Initiatives", async ({ page, isMobile }) => {
    test.skip(isMobile, "uses a wide desktop pane");
    const s = await setUp(page, "focus");
    const stand = await resolveC1(page, s, "answer", true);
    await pointAt(page, page.locator('.pane[data-pane="initiatives"]'));
    await page.clock.runFor(2000);
    await expect(stand).toHaveCount(1);
    await expect(stand).toBeFocused();
    await s.release();
    await expect(stand).toHaveCount(0);
  });

  test("keeps the hovered card still in a narrow single column when an earlier card resolves", async ({ page, isMobile }) => {
    test.skip(isMobile, "uses a desktop pane");
    const s = await setUp(page, "hover", null, 260);
    const xs = await s.needs.locator("article.nc").evaluateAll((els) => new Set(els.map((el) => Math.round(el.getBoundingClientRect().left))).size);
    expect(xs).toBe(1);
    const gone = await card(page, "c1").boundingBox();
    await s.emit({ ...s.first, rev: 2, cards: [s.cards[0], ...s.cards.slice(2)] });
    await expect(s.needs.locator(".nc-gone")).toHaveText("c1 resolved");
    await page.clock.runFor(1500);
    await still(page, "c2", s.before);
    expect((await s.needs.locator(".nc-gone").boundingBox())!.height).toBeCloseTo(gone!.height, 0);
  });

  test("keeps the card still when an earlier card's answers change and the bottleneck moves rows, then settles", async ({ page, isMobile }) => {
    test.skip(isMobile, "uses a wide desktop pane");
    const s = await setUp(page, "hover", 1);
    await expect(card(page, "c1").getByText("Top bottleneck")).toBeVisible();
    const before = await boxes(page, "c2");
    const was = s.flows();
    s.setFlow(flowOf([0, 0, 0, 0], 3));
    const changed = { ...s.cards[0]!, token: "tok-0b", options: ["ship it now", "wait for the canary in every region"] };
    await s.emit({ ...s.first, rev: 2, cards: [changed, ...s.cards.slice(1)] });
    await expect(s.needs.locator(".nc-gone")).toContainText("c0 changed");
    await expect.poll(() => s.flows()).toBeGreaterThan(was);
    await page.clock.runFor(1500);
    await still(page, "c2", before);
    await expect(card(page, "c1").getByText("Top bottleneck")).toBeVisible();
    await expect(card(page, "c3").getByText("Top bottleneck")).toHaveCount(0);
    await s.release();
    await expect(card(page, "c3").getByText("Top bottleneck")).toBeVisible();
    await expect(card(page, "c1").getByText("Top bottleneck")).toHaveCount(0);
    await expect(card(page, "c0").getByRole("button", { name: "ship it now, reply to c0 widgets#10" })).toBeVisible();
    expect(await order(page)).toEqual(["c0", "c1", "c2", "c3"]);
  });

  test("keeps the frozen bottleneck line on its card's stand-in when that card changes", async ({ page, isMobile }) => {
    test.skip(isMobile, "uses a wide desktop pane");
    const s = await setUp(page, "hover", 1);
    await expect(card(page, "c1").getByText("Top bottleneck")).toBeVisible();
    const changed = { ...s.cards[1]!, token: "tok-1b" };
    await s.emit({ ...s.first, rev: 2, cards: [s.cards[0]!, changed, ...s.cards.slice(2)] });
    const standIn = s.needs.getByRole("group", { name: "c1 changed" });
    await expect(standIn).toContainText("Top bottleneck");
    await still(page, "c2", s.before);
    await s.release();
    await expect(card(page, "c1").getByText("Top bottleneck")).toBeVisible();
  });

  test("moves cards into place with no slide when the owner asks for reduced motion", async ({ page, isMobile }) => {
    test.skip(isMobile, "uses a wide desktop pane");
    await page.emulateMedia({ reducedMotion: "reduce" });
    const s = await setUp(page, "hover");
    s.setFlow(flowOf([0, 0, 1, 5]));
    await s.emit({ ...s.first, rev: 2 });
    await expect(s.needs.locator(".nc-wait")).toHaveText("Order updates when you move away");
    await s.release();
    await expect.poll(() => order(page)).toEqual(["c3", "c2", "c0", "c1"]);
    expect(await page.evaluate(() => (window as unknown as { __moves: number[] }).__moves)).toEqual([]);
  });
});

async function letGo(page: Page) {
  await page.mouse.move(0, 0);
  await page.evaluate(() => {
    (document.activeElement as HTMLElement | null)?.blur();
    const body = document.querySelector<HTMLElement>('.pane[data-pane="needs"] .pane-body');
    if (body) body.scrollTop = 0;
  });
}

async function serveQuick(page: Page, cards: unknown[]) {
  const state = { ...boardState(cards), service: { undoSecs: 1 } };
  await serveBoard(page, state);
  await holdStream(page, state);
  await page.route(/\/api\/cards\/[^/]+\/(answer|dismiss)$/, (route) => route.fulfill({ status: 200, json: { ok: true } }));
  await page.goto("./");
  await expandDecisions(page);
}

const toBottom = (page: Page) =>
  needsPane(page)
    .locator(".pane-body")
    .evaluate(
      (el) =>
        new Promise<void>((done) => {
          el.scrollTop = el.scrollHeight;
          requestAnimationFrame(() => requestAnimationFrame(() => done()));
        }),
    );

test("keeps cards still when a second confirmation stacks above a done notice", async ({ page }) => {
  const cards = gateCards(4);
  cards[3] = { ...cards[3]!, options: ["Hold the deploy until the canary has run in both regions for a full day and the error budget recovers", "hold"] };
  await serveQuick(page, cards);
  const tiles = page.locator("article.nc");
  await card(page, "c3").getByRole("button", { name: /^Hold the deploy .*, reply to c3/ }).click();
  const toast = page.locator(".nc-toast");
  await expect(toast).toHaveText(/widgets#13 answered: Hold the deploy/, { timeout: 8000 });
  await toast.hover();
  await toast.evaluate((el) => Promise.all(el.getAnimations().map((x) => x.finished)));
  const first = (await toast.boundingBox())!;

  await card(page, "c2").getByRole("button", { name: "merge, reply to c2 widgets#12" }).evaluate((el) => (el as HTMLButtonElement).click());
  await toBottom(page);
  const tops = () => tiles.evaluateAll((els) => els.slice(0, 3).map((el) => Math.round(el.getBoundingClientRect().top)));
  const held = await tops();
  await expect(toast).toHaveText([/widgets#12 answered: merge/, /widgets#13 answered: Hold the deploy/], { timeout: 8000 });
  await toast.evaluateAll((els) => Promise.all(els.flatMap((el) => el.getAnimations()).map((x) => x.finished)));
  const [top, below] = await Promise.all([toast.first().boundingBox(), toast.last().boundingBox()]);
  expect(Math.round(top!.y)).toBe(Math.round(first.y));
  expect(below!.y).toBeGreaterThanOrEqual(top!.y + top!.height);
  await docked(page, toast.first());
  expect(await tops()).toEqual(held);
});

test("shows the focused card when a done notice is dismissed from the bottom of the list", async ({ page }) => {
  const cards = gateCards(4);
  cards[0] = { ...cards[0]!, options: Array.from({ length: 8 }, (_, i) => `Deploy option ${i + 1} to every region and keep the canary running`) };
  await serveQuick(page, cards);
  await card(page, "c3").getByRole("button", { name: "merge, reply to c3 widgets#13" }).click();
  const toast = page.locator(".nc-toast");
  await expect(toast).toHaveText(/widgets#13 answered: merge/, { timeout: 8000 });
  const dismiss = toast.getByRole("button", { name: "Dismiss this notice" });
  await dismiss.focus();
  await toBottom(page);
  await dismiss.press("Enter");
  await expect(toast).toBeHidden();
  const first = card(page, "c0");
  await expect(first).toBeFocused();
  const [box, body] = await Promise.all([first.boundingBox(), needsPane(page).locator(".pane-body").boundingBox()]);
  expect(box!.y).toBeLessThan(body!.y + body!.height);
  expect(box!.y + box!.height).toBeGreaterThan(body!.y);
});

test("keeps the pane's scroll when a done notice is dismissed with a click or tap", async ({ page }) => {
  const cards = gateCards(4);
  cards[0] = { ...cards[0]!, options: Array.from({ length: 8 }, (_, i) => `Deploy option ${i + 1} to every region and keep the canary running`) };
  await serveQuick(page, cards);
  await card(page, "c3").getByRole("button", { name: "merge, reply to c3 widgets#13" }).click();
  const toast = page.locator(".nc-toast");
  await expect(toast).toHaveText(/widgets#13 answered: merge/, { timeout: 8000 });
  await toast.hover();
  await toBottom(page);
  const body = needsPane(page).locator(".pane-body");
  const top = await body.evaluate((el) => el.scrollTop);
  expect(top).toBeGreaterThan(0);
  await toast.getByRole("button", { name: "Dismiss this notice" }).click();
  await expect(toast).toBeHidden();
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  expect(await body.evaluate((el) => el.scrollTop)).toBe(top);
});

test("shows the focused card when dismissing a done notice leaves a list that fits", async ({ page, isMobile }) => {
  test.skip(isMobile, "sizes a desktop pane");
  const cards: unknown[] = gateCards(2);
  cards[0] = { ...(cards[0] as object), kind: "blocker", ticket: null, text: "Blocked.", options: [] };
  cards[1] = { ...(cards[1] as object), label: `${"wide-repository-name-".repeat(4)}#123`, options: ["Deploy to all regions after both canaries complete and the error budget recovers", "hold"] };
  await serveQuick(page, cards);
  await needsPane(page).evaluate((el) => {
    const frame = el as HTMLElement;
    frame.style.width = "240px";
    const body = frame.querySelector<HTMLElement>(".pane-body")!;
    body.style.flex = "none";
    body.style.height = "100px";
    const content = body.scrollHeight;
    body.style.flex = "";
    body.style.height = "";
    frame.style.height = `${content + frame.querySelector(".pane-bar")!.getBoundingClientRect().height + 2}px`;
  });
  await card(page, "c1")
    .getByRole("button", { name: /^Deploy to all regions/ })
    .evaluate((el) => (el as HTMLButtonElement).click());
  const toast = page.locator(".nc-toast");
  await expect(toast).toContainText("answered:", { timeout: 8000 });
  const dismiss = toast.getByRole("button", { name: "Dismiss this notice" });
  await dismiss.focus();
  await toBottom(page);
  await dismiss.press("Enter");
  await expect(toast).toBeHidden();
  const first = card(page, "c0");
  await expect(first).toBeFocused();
  const [box, body] = await Promise.all([first.boundingBox(), needsPane(page).locator(".pane-body").boundingBox()]);
  expect(box!.y + box!.height).toBeGreaterThan(body!.y);
  expect(box!.y).toBeLessThan(body!.y + body!.height);
});

test("keeps cards still when a done notice rewraps before it fades", async ({ page }) => {
  await page.clock.install();
  const cards = gateCards(4);
  cards[3] = { ...cards[3]!, options: ["Hold the deploy until the canary has run in both regions for a full day and the error budget recovers", "hold"] };
  await serveQuick(page, cards);
  const tiles = page.locator("article.nc");
  await card(page, "c3").getByRole("button", { name: /^Hold the deploy .*, reply to c3/ }).click();
  await page.clock.runFor(1000);
  const toast = page.locator(".nc-toast");
  await expect(toast).toHaveText(/widgets#13 answered: Hold the deploy/, { timeout: 8000 });
  await page.mouse.move(0, 0);
  const link = toast.getByRole("link", { name: "Activity & Settled" });
  await link.focus();
  await page.setViewportSize({ width: 600, height: 844 });
  const wide = (await toast.boundingBox())!.height;
  await page.setViewportSize({ width: 300, height: 844 });
  await expect.poll(async () => (await toast.boundingBox())!.height).toBeGreaterThan(wide);
  await toBottom(page);
  const tops = () => tiles.evaluateAll((els) => els.map((el) => Math.round(el.getBoundingClientRect().top)));
  const held = await tops();
  await link.blur();
  await page.clock.runFor(5000);
  await expect(toast).toBeHidden();
  expect(await tops()).toEqual(held);
});

test("keeps a wrapped done notice's controls reachable in a minimum-height pane", async ({ page, isMobile }) => {
  test.skip(isMobile, "sizes a desktop pane");
  const cards = gateCards(1);
  cards[0] = { ...cards[0]!, options: ["Hold the deploy until the canary has run in both regions for a full day and the error budget recovers", "hold"] };
  await serveCards(page, cards);
  await slot(page, 240);
  await needsPane(page).evaluate((el) => {
    (el as HTMLElement).style.height = "120px";
  });
  await card(page, "c0").getByRole("button", { name: /^Hold the deploy .*, reply to c0/ }).click();
  const toast = page.locator(".nc-toast");
  await expect(toast).toBeVisible({ timeout: 8000 });
  const dismiss = toast.getByRole("button", { name: "Dismiss this notice" });
  await dismiss.focus();
  expect(await needsPane(page).evaluate((el) => el.scrollTop)).toBe(0);
  const btn = await dismiss.boundingBox();
  const view = page.viewportSize()!;
  expect(btn).toBeTruthy();
  expect(btn!.y).toBeGreaterThanOrEqual(0);
  expect(btn!.y + btn!.height).toBeLessThanOrEqual(view.height);
  await dismiss.press("Enter");
  await expect(toast).toBeHidden();
});

test("floats a done notice clear of the all-clear message, and keeps it when Needs you collapses", async ({ page, isMobile }) => {
  await page.clock.install();
  const state = boardState(gateCards(1));
  await serveBoard(page, state);
  const push = await liveStream(page, state);
  await page.route(/\/api\/cards\/[^/]+\/answer$/, (route) => route.fulfill({ status: 200, json: { ok: true } }));
  await page.goto("./");

  await card(page, "c0").getByRole("button", { name: /^merge, reply to / }).click();
  await page.clock.runFor(5000);
  const toast = page.locator(".nc-toast");
  await expect(toast).toHaveText(/widgets#10 answered: merge/, { timeout: 8000 });
  const link = toast.getByRole("link", { name: "Activity & Settled" });
  await push({ ...boardState([]), rev: 2 });
  await letGo(page);
  await link.focus();
  await page.clock.runFor(1500);
  const clear = page.locator(".all-clear");
  await expect(clear).toBeVisible({ timeout: 10000 });
  await expect(toast).toBeVisible();
  await docked(page, toast);
  if (!isMobile) await apart(page, toast, clear);
  await opaqueInEveryTheme(page, toast);

  if (isMobile) return;
  await page.getByRole("button", { name: "Collapse Needs you" }).press("Enter");
  await expect(toast).toBeVisible();
  await docked(page, toast);
});

test("discusses a worker card from the icon, More menu and row menu, keeps it open as asked, and shows the thread's answer", async ({ page }) => {
  const cards = gateCards(2).map((c) => ({ ...c, worker: { thread: `worker-${c.id}`, label: `${c.label} PR 3/3`, link: null, gate: "review" } }));
  const state = { ...boardState(cards), service: { undoSecs: 1 } };
  await serveBoard(page, state);
  const push = await liveStream(page, state);
  const posts: Request[] = [];
  await page.route(/\/api\/cards\/[^/]+\/(answer|discuss|dismiss)$/, async (route) => {
    posts.push(route.request());
    await route.fulfill({ status: 200, json: { ok: true, asked: route.request().url().endsWith("/discuss") } });
  });
  await page.goto("./");
  await expandDecisions(page);
  const c1 = card(page, "c1");
  await c1.getByRole("button", { name: "More for c1 widgets#11" }).click();
  await page.getByRole("menuitem", { name: "Discuss c1 widgets#11" }).click();
  await expect(c1.getByRole("textbox", { name: "Ask about c1 widgets#11" })).toBeFocused();
  await c1.getByRole("textbox").press("Escape");
  await c1.locator(".nc-title").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Discuss c1 widgets#11" }).click();
  await expect(c1.getByRole("textbox", { name: "Ask about c1 widgets#11" })).toBeFocused();
  await c1.getByRole("textbox").press("Escape");

  const c0 = card(page, "c0");
  const question = "What's the purpose of the bootlog check?";

  await c0.getByRole("button", { name: "Discuss c0 widgets#10" }).click();
  const box = c0.getByRole("textbox", { name: "Ask about c0 widgets#10" });
  await expect(box).toBeFocused();
  await box.fill(question);
  await box.press("Enter");
  await expect(c0.getByText(`Asking widgets#10 “${question}”`)).toBeVisible();
  await expect.poll(() => posts.length, { timeout: 8000 }).toBe(1);
  expect(posts[0]?.url()).toMatch(/\/api\/cards\/c0\/discuss$/);
  expect(posts[0]?.postDataJSON()).toEqual({ text: question, at: "2026-12-01T10:00:00Z", token: "tok-0" });
  await expect(c0.getByRole("textbox")).toHaveCount(0);

  const ask = { id: "a1", text: question, at: "2026-12-01T10:20:00Z", atLocal: "2026-12-01 03:20" };
  await push({ ...state, rev: 2, cards: [{ ...cards[0], asked: [ask] }, cards[1]] });
  await letGo(page);
  await expect(c0).toHaveAttribute("data-asked", "waiting", { timeout: 10000 });
  await expect(c0.locator(".nc-asktag")).toHaveText("Asked");
  const thread = c0.getByRole("region", { name: "Your questions on this card" });
  await expect(thread.getByText(question)).toBeVisible();
  await expect(thread.getByText("Waiting for widgets#10 to answer")).toBeVisible();

  const answer = "It proves the canary booted on the new head before the merge.";
  await push({ ...state, rev: 3, cards: [{ ...cards[0], asked: [{ ...ask, answer: { text: answer, by: "widgets#10", at: "2026-12-01T10:25:00Z", atLocal: "2026-12-01 03:25" } }] }, cards[1]] });
  await letGo(page);
  await expect(c0.locator(".nc-asktag")).toHaveText("Answered", { timeout: 10000 });
  await expect(thread.getByText("widgets#10 answered")).toBeVisible();
  await expect(thread.getByText(answer)).toBeVisible();
  await expect(thread.locator("time").first()).toHaveAttribute("datetime", "2026-12-01T10:20:00Z");

  await c0.getByRole("button", { name: "merge, reply to c0 widgets#10" }).click();
  await expect.poll(() => posts.length, { timeout: 8000 }).toBe(2);
  expect(posts[1]?.url()).toMatch(/\/api\/cards\/c0\/answer$/);
  expect(posts[1]?.postDataJSON()).toMatchObject({ text: "merge" });
});

test("folds a phone card's questions into one row, and keeps the fold through a live refresh", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  const long = "The canary is still collecting boot logs on the new head, so leave it running. ".repeat(4).trim();
  const answer = (at: string) => ({ text: long, by: "widgets#10", at, atLocal: "" });
  const asked = [
    { id: "a0", text: "Where do we stand currently on the canary and the boot log check?", at: "2026-12-01T09:20:00Z", atLocal: "", answer: answer("2026-12-01T09:25:00Z") },
    { id: "a1", text: "Am I supposed to leave it collecting, or merge now and watch the next deploy?", at: "2026-12-01T09:40:00Z", atLocal: "", answer: answer("2026-12-01T09:45:00Z") },
    { id: "a2", text: "Does the hold change anything for the release tonight?", at: "2026-12-01T09:50:00Z", atLocal: "", answer: answer("2026-12-01T09:55:00Z") },
  ];
  const cards = gateCards(1);
  const state = boardState([{ ...cards[0], asked }]);
  await serveBoard(page, state);
  const push = await liveStream(page, state);
  await page.goto("./");
  const c0 = card(page, "c0");
  const summary = c0.getByRole("button", { name: /^3 questions asked · last / });
  await expect(summary).toHaveAttribute("aria-expanded", "false");
  await expect(c0.locator(".nc-ask")).toHaveCount(0);
  const view = page.viewportSize()!;
  const folded = (await c0.boundingBox())!;
  expect(folded.y).toBeGreaterThanOrEqual(0);
  expect(folded.y + folded.height).toBeLessThanOrEqual(view.height);
  expect((await summary.boundingBox())!.height).toBeGreaterThanOrEqual(44);

  await summary.tap();
  await expect(summary).toHaveAttribute("aria-expanded", "true");
  for (const q of await c0.locator(".nc-ask-head").all()) await q.tap();
  await expect(c0.locator(".nc-ans")).toHaveCount(3);
  const open = (await c0.boundingBox())!;
  expect(open.y + open.height).toBeGreaterThan(view.height);
  const q0 = c0.getByRole("button", { name: /^You asked .*Where do we stand/ });
  await q0.tap();
  await expect(q0).toHaveAttribute("aria-expanded", "false");

  await letGo(page);
  await push({ ...state, rev: 2, cards: [{ ...cards[0], token: "tok-0.1", asked }] });
  await expect(page.locator('[data-pane="needs"] .nc-item[data-key*="tok-0.1"]')).toHaveCount(1, { timeout: 10000 });
  await expect(summary).toHaveAttribute("aria-expanded", "true");
  await expect(q0).toHaveAttribute("aria-expanded", "false");
  await expect(c0.locator(".nc-ans")).toHaveCount(2);

  await page.waitForTimeout(450);
  await summary.tap();
  await expect(summary).toHaveAttribute("aria-expanded", "false");
  await expect(c0.locator(".nc-ask")).toHaveCount(0);
});

for (const held of [true, false]) {
  test(`ignores a tap on a card that ${held ? "a held" : "a live"} answer's opened fold moved under the finger`, async ({ page }, testInfo) => {
    test.skip(testInfo.project.name !== "phone");
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.setViewportSize({ width: 390, height: 950 });
    const cards = gateCards(3);
    const long = "The canary is still collecting boot logs on the new head. ".repeat(6).trim();
    const done = { id: "a0", text: "Where do we stand currently?", at: "2026-12-01T10:13:00Z", atLocal: "", answer: { text: long, by: "widgets#10", at: "2026-12-01T10:13:00Z", atLocal: "" } };
    const waiting = { id: "a1", text: "Am I supposed to leave it collecting, or merge now?", at: "2026-12-01T10:14:00Z", atLocal: "" };
    const state = { ...boardState([{ ...cards[0], asked: [done, waiting] }, ...cards.slice(1)]), service: { undoSecs: 1 } };
    await serveBoard(page, state);
    const push = await liveStream(page, state);
    const posts: Request[] = [];
    await page.route(/\/api\/cards\/[^/]+\/answer$/, async (route) => {
      posts.push(route.request());
      await route.fulfill({ status: 200, json: { ok: true } });
    });
    await page.goto("./");
    await showAll(page);
    await letGo(page);
    const first = card(page, "c0");
    const summary = first.locator(".nc-asked-sum");
    const next = page.getByRole("button", { name: "merge, reply to c1 widgets#11" });
    const third = page.getByRole("button", { name: "merge, reply to c2 widgets#12" });
    await expect(summary).toHaveAttribute("aria-expanded", "false");
    const old = (await next.boundingBox())!;
    const aim = (await third.boundingBox())!;
    if (held) await summary.focus();
    await push({ ...state, rev: 2, cards: [{ ...cards[0], asked: [done, { ...waiting, answer: { ...done.answer, at: "2026-12-01T10:15:00Z" } }] }, ...cards.slice(1)] });
    if (held) await phoneSection(page, /Needs you,.*update.*waiting/);
    await page.waitForFunction(() => document.querySelectorAll('[data-card="c0"] .nc-ans').length === 1);
    const moved = (await next.boundingBox())!;
    expect(moved.y - old.y).toBeGreaterThan(40);
    const low = Math.max(aim.y, moved.y);
    const high = Math.min(aim.y + aim.height, moved.y + moved.height);
    expect(high).toBeGreaterThan(low);
    await page.touchscreen.tap(aim.x + aim.width / 2, (high + low) / 2);
    await page.waitForTimeout(600);
    await expect(page.getByRole("button", { name: /^Undo reply/ })).toHaveCount(0);
    expect(posts).toHaveLength(0);
  });
}

test("keeps focus on the title-bar new button after the pointer leaves", async ({ page, isMobile }) => {
  test.skip(isMobile, "the phone keeps the strip above the cards");
  const cards = gateCards(2);
  const first = boardState(cards);
  const push = await liveStream(page, first);
  await serveBoard(page, first);
  await page.goto("./");
  const needs = pane(page, "needs");
  await needs.locator('article[data-card="c0"] .nc-title').hover();
  await push({ ...first, rev: 2, cards: [...cards, gateCards(3, 3)[2]!] });
  const shown = needs.locator(".pane-bar").getByRole("button", { name: "Show 1 new - 1 blocker in Needs you" });
  await expect(shown).toBeVisible();
  await shown.focus();
  await page.mouse.move(0, 0);
  await page.waitForTimeout(1500);
  await expect(shown).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(needs.locator('article[data-card="c2"]')).toBeVisible();
});

test("fits a held blocker and a card update in the strip of a 240 px Needs you pane", async ({ page, isMobile }) => {
  test.skip(isMobile, "the phone shows one pane at a time");
  const cards = gateCards(2);
  const ask = { id: "a1", text: "Why hold?", at: "2026-12-01T10:20:00Z", atLocal: "" };
  const first = boardState([{ ...cards[0], asked: [ask] }, cards[1]]);
  const push = await liveStream(page, first);
  await serveBoard(page, first);
  await page.goto("./");
  const needs = pane(page, "needs");
  await slot(page, 240);
  await needs.locator('article[data-card="c0"] .nc-title').hover();
  const blocker = { ...gateCards(3, 3)[2], kind: "blocker", options: [] };
  const answer = { text: "The canary is still booting.", by: "widgets#10", at: "2026-12-01T10:25:00Z", atLocal: "" };
  await push({ ...first, rev: 2, cards: [{ ...cards[0], asked: [{ ...ask, answer }] }, cards[1], blocker] });
  const update = needs.getByRole("button", { name: "Show 1 card update in Needs you" });
  await expect(update).toBeVisible();
  await expect(needs.getByRole("button", { name: "Show 1 new - 1 blocker in Needs you" })).toBeVisible();
  const [u, strip] = await Promise.all([update.boundingBox(), needs.locator(".nc-strip").boundingBox()]);
  expect(u!.x + u!.width).toBeLessThanOrEqual(strip!.x + strip!.width + 0.5);
  await update.focus();
  await page.keyboard.press("Enter");
  await expect(needs.getByText("The canary is still booting.")).toBeVisible();
  await expect(needs.locator('article[data-card="c0"]')).toBeFocused();
  await expect(needs.locator('article[data-card="c2"]')).toHaveCount(0);
});

for (const n of [1, 2, 6]) {
  test(`${n > 4 ? "fills" : "keeps"} the Needs you row with ${n} ${n === 1 ? "ask" : "asks"}${n > 4 ? " and leaves no empty grid track" : " at card width"}`, async ({ page, isMobile }) => {
    test.skip(isMobile, "measures a wide desktop grid");
    await page.setViewportSize({ width: 2000, height: 1250 });
    await serveCards(page, gateCards(n));
    const list = page.locator('[data-pane="needs"] .nc-list');
    const tiles = list.locator("article.nc");
    const shown = Math.min(n, 4);
    await expect(tiles).toHaveCount(shown);
    const row = async () => {
      const [l, boxes] = await Promise.all([page.locator('[data-pane="needs"] .nc-hold').boundingBox(), tiles.evaluateAll((els) => els.map((el) => el.getBoundingClientRect()).map((r) => ({ y: r.y, right: r.right })))]);
      const first = boxes.filter((b) => Math.abs(b.y - boxes[0]!.y) < 1);
      return { right: l!.x + l!.width, last: Math.max(...first.map((b) => b.right)) };
    };
    const fit = await row();
    if (n > 4) expect(Math.abs(fit.right - fit.last), `the first row ends at the list's edge`).toBeLessThan(1.5);
    else expect(fit.right - fit.last, `empty columns keep their room`).toBeGreaterThan(340);
    const all = page.getByRole("button", { name: /^Show all / });
    if (n <= 4) {
      await expect(all).toHaveCount(0);
      return;
    }
    await expect(all).toHaveAccessibleName(`Show all ${n}`);
    await expect(all).toHaveText("Show all");
    await all.click();
    await expect(tiles).toHaveCount(n);
    await expect(card(page, "c4")).toBeFocused();
    const fewer = page.getByRole("button", { name: "Show fewer" });
    await fewer.focus();
    await fewer.press("Enter");
    await expect(tiles).toHaveCount(4);
    await expect(page.getByRole("button", { name: `Show all ${n}` })).toBeFocused();
  });
}

test.describe("decision target", () => {
  function targetCards() {
    const [a, b, c, d, e, f] = gateCards(6);
    return [
      { ...a!, id: "x", repo: "acme/catalog", label: "catalog#48", text: '**ACTION NEEDED:** reply "merge" to merge #807, here: https://github.com/acme/storefront/pull/807' },
      { ...b!, id: "w", label: "widgets#12", text: '**ACTION NEEDED:** reply "merge" to merge #48, here: https://github.com/acme/widgets/pull/48' },
      { ...c!, id: "g", repo: "acme/gizmo", label: "gizmo#12", text: '**ACTION NEEDED:** reply "merge" to merge #48, here: https://github.com/acme/gizmo/pull/48' },
      { ...d!, id: "u", kind: "report", options: [], text: "Both https://github.com/acme/widgets/pull/152 and https://github.com/acme/gizmo/pull/152 fail the same check." },
      { ...e!, id: "k", kind: "blocker", options: ["fix main first", "merge past it"], label: "PROJ-7", repo: null, text: "Main is red on the save test." },
      { ...f!, id: "b", repo: null, label: "PROJ-8", text: "Merge #81 at d4db97c?\nChecks are green." },
    ];
  }

  test("names each tile's exact target in full, or says it is unclear, without a hover", async ({ page, isMobile }) => {
    if (!isMobile) await page.setViewportSize({ width: 1280, height: 800 });
    await serveCards(page, targetCards());
    await showAll(page);
    const want: [string, string][] = [
      ["x", "Merge PR acme/storefront#807?"],
      ["w", "Merge PR acme/widgets#48?"],
      ["g", "Merge PR acme/gizmo#48?"],
      ["u", "Which one: PR acme/widgets#152 or PR acme/gizmo#152? See Full message."],
      ["k", "Your call on issue PROJ-7"],
      ["b", "Merge PR #81 from which repository? See Full message."],
    ];
    for (const [id, text] of want) {
      const line = card(page, id).locator(".nc-target");
      await line.scrollIntoViewIfNeeded();
      await expect(line).toBeVisible();
      await expect(line).toHaveText(text);
      expect(await line.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0);
    }
    await expect(card(page, "x").locator(".nc-key")).toHaveText(/^#48\s*catalog$/);
    for (const id of ["u", "b"]) await expect(card(page, id).locator(".nc-target")).toHaveAttribute("data-sure", "false");
  });

  test("sends a merge to the card whose repository it names when two PRs share a number", async ({ page }) => {
    const posts = await serveCards(page, targetCards().slice(1, 3));
    await expandDecisions(page);
    await card(page, "g").getByRole("button", { name: "merge, reply to g gizmo#12" }).click();
    await expect(card(page, "g").getByText("Sent “merge” to gizmo#12. Waiting for the ticket.")).toBeVisible({ timeout: 8000 });
    expect(posts).toHaveLength(1);
    expect(posts[0]?.url()).toMatch(/\/api\/cards\/g\/answer$/);
    expect(posts[0]?.postDataJSON()).toMatchObject({ text: "merge", token: "tok-2" });
    await expect(card(page, "w").getByRole("button", { name: "merge, reply to w widgets#12" })).toBeVisible();
  });

  test("states a duplicate decision's consequence once, keeps both its tiles' targets apart and sends the exact answer", async ({ page }) => {
    const [a, b] = gateCards(2);
    const text = "**ACTION NEEDED:** console#982 may already cover this CI timeout. Launching starts a second worker on the same tests.";
    const posts = await serveCards(page, [
      { ...a!, id: "d", repo: "acme/console", label: "console#985", options: duplicate, text },
      { ...b!, id: "e", repo: "acme/billing", label: "billing#985", options: duplicate, text },
    ]);
    await expandDecisions(page);
    await expect(card(page, "d").locator(".nc-target")).toHaveText("Your call on issue acme/console#985");
    await expect(card(page, "e").locator(".nc-target")).toHaveText("Your call on issue acme/billing#985");
    for (const id of ["d", "e"]) {
      await expect(card(page, id).getByText("second worker")).toHaveCount(1);
      await expect(card(page, id).getByRole("button", { name: /^Close #985 as duplicate of #982, reply to/ })).toHaveText("Close #985 as duplicate of #982");
    }
    await card(page, "e").getByRole("button", { name: /^Close #985 as duplicate of #982, reply to/ }).click();
    await expect.poll(() => posts.length, { timeout: 8000 }).toBe(1);
    expect(posts[0]?.url()).toMatch(/\/api\/cards\/e\/answer$/);
    expect(posts[0]?.postDataJSON()).toMatchObject({ text: "Close #985 as duplicate of #982" });
  });

  test("starts the answers level across a row when one tile's target wraps", async ({ page, isMobile }) => {
    test.skip(isMobile, "needs tiles side by side");
    await page.setViewportSize({ width: 1280, height: 800 });
    const [a, b] = gateCards(2);
    await serveCards(page, [
      { ...a!, id: "s", label: "widgets#12", text: '**ACTION NEEDED:** reply "merge" to merge #48, here: https://github.com/acme/widgets/pull/48' },
      { ...b!, id: "l", label: "widgets#13", text: "Both https://github.com/acme/widgets/pull/152 and https://gitlab.acme.example/group/gizmo/-/merge_requests/152 fail the same check. Reply merge or hold." },
    ]);
    const short = card(page, "s");
    const long = card(page, "l");
    await expect(long.locator(".nc-target")).toHaveAttribute("data-sure", "false");
    const lines = async (el: typeof short) => el.locator(".nc-target-in").evaluate((n) => Math.round(n.getBoundingClientRect().height / 18));
    expect(await lines(long)).toBeGreaterThan(await lines(short));
    await expect.poll(async () => {
      const [x, y] = await Promise.all([short, long].map((el) => el.locator(".nc-act").evaluate((n) => n.getBoundingClientRect().top)));
      return Math.abs((x ?? 0) - (y ?? 0));
    }).toBeLessThanOrEqual(1);
  });

  test("starts the answers level across a row when one tile's top line wraps", async ({ page, isMobile }) => {
    test.skip(isMobile, "needs tiles side by side");
    await page.setViewportSize({ width: 900, height: 800 });
    const [a, b] = gateCards(2);
    await serveCards(page, [
      { ...a!, id: "s", label: "widgets#12", text: '**ACTION NEEDED:** reply "merge" to merge #48, here: https://github.com/acme/widgets/pull/48' },
      { ...b!, id: "l", kind: "blocker", repo: "acme/an-unusually-long-repository-name-for-the-board", label: "an-unusually-long-repository-name-for-the-board#13", text: '**ACTION NEEDED:** reply "merge" to merge #48, here: https://github.com/acme/an-unusually-long-repository-name-for-the-board/pull/48' },
    ]);
    const short = card(page, "s");
    const long = card(page, "l");
    const tops = async () => Promise.all([short, long].map((el) => el.locator(".nc-act").evaluate((n) => n.getBoundingClientRect().top)));
    const heads = await Promise.all([short, long].map((el) => el.locator(".nc-top").evaluate((n) => n.getBoundingClientRect().height)));
    const [x0, y0] = await Promise.all([short, long].map((el) => el.evaluate((n) => n.getBoundingClientRect().top)));
    expect(Math.abs((x0 ?? 0) - (y0 ?? 0))).toBeLessThanOrEqual(1);
    expect(heads[1]).toBeGreaterThan((heads[0] ?? 0) + 4);
    await expect.poll(async () => {
      const [x, y] = await tops();
      return Math.abs((x ?? 0) - (y ?? 0));
    }).toBeLessThanOrEqual(1);
  });

  test("tabs past the target line from the answers to Full message and returns focus from its dialog", async ({ page, isMobile }) => {
    test.skip(isMobile, "uses a desktop keyboard");
    await page.setViewportSize({ width: 1280, height: 800 });
    await serveCards(page, targetCards().slice(0, 2));
    const x = card(page, "x");
    for (const id of ["x", "w"]) {
      await expect(card(page, id).locator(".nc-target")).toBeVisible();
      await expect(card(page, id).locator(".nc-plus")).toBeHidden();
    }
    await x.getByRole("button", { name: "merge, reply to x catalog#48" }).focus();
    for (const name of ["hold, reply to x catalog#48", "More for x catalog#48", "Open full message"]) {
      await page.keyboard.press("Tab");
      await expect(x.getByRole("button", { name })).toBeFocused();
    }
    await page.keyboard.press("Enter");
    const dialog = page.getByRole("dialog", { name: "catalog#48" });
    await expect(dialog).toBeVisible();
    await expect(dialog.locator(".nc-dlg-kind")).toHaveText("Full message");
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden();
    await expect(x.getByRole("button", { name: "Open full message" })).toBeFocused();
  });
});

test("snoozes a card from its more menu, keeps it in Snoozed (1), and brings it back at the wake time", async ({ page, isMobile }) => {
  await page.clock.install({ time: Date.parse("2026-12-01T10:30:00Z") });
  const cards = gateCards(2);
  const state = boardState(cards);
  await serveBoard(page, state);
  const push = await liveStream(page, state);
  const posts: Request[] = [];
  await page.route(/\/api\/cards\/[^/]+\/snooze$/, async (route) => {
    posts.push(route.request());
    await route.fulfill({ status: 200, json: { card: "c0" } });
  });
  await page.goto("./");
  const needs = pane(page, "needs");
  const c0 = card(page, "c0");
  const press = (l: Locator) => (isMobile ? l.tap() : l.click());
  await expect(c0).toBeVisible();
  await expect(page).toHaveTitle("(2) Inspan");

  await press(c0.getByRole("button", { name: "More for c0 widgets#10" }));
  await press(page.getByRole("menuitem", { name: "Snooze 1 hour, c0 widgets#10" }));
  await expect.poll(() => posts.length).toBe(1);
  expect(posts[0]?.url()).toMatch(/\/api\/cards\/c0\/snooze$/);
  const sent = posts[0]?.postDataJSON() as { until: string; token: string; at: string };
  expect(sent.token).toBe("tok-0");
  expect(sent.at).toBe("2026-12-01T10:00:00Z");
  const until = Date.parse(sent.until);
  expect(until - (await page.evaluate(() => Date.now()))).toBeGreaterThan(59 * 60_000);

  await push({ ...state, rev: 2, cards: [{ ...cards[0]!, snoozedUntil: sent.until, readyWhen: "the canary finishes" }, cards[1]] });
  await expect(page).toHaveTitle("(1) Inspan");
  await letGo(page);
  await page.clock.runFor(5000);
  await expect(c0).toHaveCount(0);
  await expect(card(page, "c1")).toBeVisible();

  const head = needs.getByRole("button", { name: "Snoozed (1)" });
  await expect(head).toBeVisible();
  await press(head);
  const row = needs.getByRole("list", { name: "Snoozed" }).getByRole("listitem");
  await expect(row).toContainText("widgets#10");
  await expect(row).toContainText("Ready when: the canary finishes");
  await expect(row).toContainText(/Wakes in (59m|1h 0m), at \d\d:\d\d/);
  await expect(row.getByRole("button", { name: "Wake c0 widgets#10 now" })).toBeVisible();

  await letGo(page);
  await page.clock.runFor(until - (await page.evaluate(() => Date.now())) + 1000);
  await expect(c0).toBeVisible();
  await expect(page).toHaveTitle("(2) Inspan");
  await expect(needs.getByRole("button", { name: /^Snoozed/ })).toHaveCount(0);
});

test.describe("settling once the last decision clears", () => {
  type Spot = [number, number];
  interface Frame {
    receipts: Spot[];
    inBar: boolean;
    flying: boolean;
    initiatives: number;
    standIn: boolean;
    empty: boolean;
  }
  interface Drop {
    start: Spot;
    path: Spot[];
    end: Spot;
  }
  type Act = "answer" | "dismiss";

  const LINGER_MS = 1500;
  const WORD: Record<Act, string> = { answer: "Back to worker", dismiss: "Dismissed" };
  const at = "2026-12-01T10:00:00Z";
  const worker = (k: number) => ({ thread: `worker-${k}`, label: `widgets#10 PR ${k}/2`, part: `${k}/2`, status: "running", done: false, gate: null, upAt: at, lastProgressAt: at, pr: { url: `https://github.com/acme/widgets/pull/8${k}`, number: 80 + k, state: "open", checks: "pending" }, workers: [] });
  const ticket = { thread: "thread-0", label: "widgets#10", issue: "acme/widgets#10", repo: "acme/widgets", title: "Split the deploy", status: "running", done: false, workers: [worker(1), worker(2)], upAt: at, lastProgressAt: at };

  async function setUp(page: Page, count = 1, snoozed = true) {
    await pinFonts(page);
    const cards = gateCards(count + 1).map((c) => ({ ...c, options: ["approve", "hold"], text: "Approve the split?\nTwo PRs." }));
    const asleep = snoozed ? [{ ...cards[count]!, snoozedUntil: new Date(Date.now() + 3600_000).toISOString() }] : [];
    const first = { ...boardState([...cards.slice(0, count), ...asleep]), service: { undoSecs: 1 } };
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.route(/\/api\/cards\/[^/]+\/(answer|dismiss)$/, (route) => route.fulfill({ status: 200, json: { ok: true } }));
    await page.goto("./");
    await expect(needsPane(page).locator("article.nc")).toHaveCount(count);
    const clear = (rev: number, ...left: string[]) => emit({ ...first, rev, tree: [ticket], cards: [...cards.slice(0, count).filter((c) => left.includes(c.id)), ...asleep] });
    return { clear, initiatives: page.locator('.pane[data-pane="initiatives"]') };
  }

  async function decide(page: Page, id: string, act: Act = "answer", how: "mouse" | "keys" = "mouse") {
    const posted = page.waitForResponse(/\/api\/cards\/[^/]+\/(answer|dismiss)$/);
    if (act === "dismiss") {
      await card(page, id).getByRole("button", { name: new RegExp(`^More for ${id} `) }).click();
      await page.getByRole("menuitem", { name: new RegExp(`^Dismiss ${id} `) }).click();
    } else {
      const button = card(page, id).getByRole("button", { name: new RegExp(`^approve, reply to ${id} `) });
      if (how === "mouse") await button.click();
      else {
        await button.focus();
        await page.keyboard.press("Enter");
      }
    }
    await posted;
  }

  const watchFrames = (page: Page) =>
    page.evaluate(() => {
      const frames: Frame[] = [];
      const drops: Drop[] = [];
      Object.assign(window, { __frames: frames, __drops: drops });
      const known = new Map<Element, Drop>();
      const spot = (el: Element): Spot => {
        const box = el.getBoundingClientRect();
        return [box.left, box.top];
      };
      const beat = document.createElement("i");
      Object.assign(beat.style, { position: "fixed", visibility: "hidden", width: "1px", height: "1px" });
      document.body.append(beat);
      const beforePaint = new ResizeObserver(() => {
        const chips = [...document.querySelectorAll(".dc-sent:not(.dc-ghost)")];
        const ghosts = [...document.querySelectorAll(".dc-ghost")];
        for (const ghost of ghosts) {
          let drop = known.get(ghost);
          if (!drop) {
            const flight = ghost.getAnimations()[0]?.effect as KeyframeEffect | undefined;
            const from = new DOMMatrix(String(flight?.getKeyframes()[0]?.transform));
            const { left, top } = getComputedStyle(ghost);
            const end: Spot = [parseFloat(left), parseFloat(top)];
            drop = { start: [end[0] + from.e, end[1] + from.f], path: [], end };
            known.set(ghost, drop);
            drops.push(drop);
          }
          drop.path.push(spot(ghost));
        }
        const frame = {
          receipts: chips.map((chip) => spot(chip).map(Math.round) as Spot),
          inBar: chips.length > 0 && chips.every((chip) => chip.closest(".pane-bar")),
          flying: ghosts.length > 0,
          initiatives: Math.round(document.querySelector('.pane[data-pane="initiatives"]')?.getBoundingClientRect().top ?? 0),
          standIn: !!document.querySelector(".nc-gone"),
          empty: !!document.querySelector('.pane[data-pane="needs"] .all-clear'),
        };
        if (JSON.stringify(frame) !== JSON.stringify(frames.at(-1))) frames.push(frame);
      });
      beforePaint.observe(beat);
      const tick = () => {
        beat.style.width = beat.style.width === "1px" ? "2px" : "1px";
        requestAnimationFrame(tick);
      };
      requestAnimationFrame(tick);
    });

  const seen = (page: Page) => page.evaluate(() => (window as unknown as { __frames: Frame[] }).__frames);
  const drops = (page: Page) => page.evaluate(() => (window as unknown as { __drops: Drop[] }).__drops);

  async function landed(page: Page, ...receipts: string[]) {
    await expect(needsPane(page).locator(".nc-gone")).toHaveText(receipts.at(-1)!);
    await expect(page.locator(".dc-sent:not(.dc-ghost)")).toHaveText(receipts);
    await expect(page.locator(".dc-ghost")).toHaveCount(0);
    await watchFrames(page);
  }

  async function lingers(page: Page) {
    await page.waitForTimeout(LINGER_MS);
    const frames = await seen(page);
    expect(frames).toHaveLength(1);
    expect(frames[0]).toMatchObject({ inBar: true, standIn: true, empty: false, flying: false });
  }

  function goesDown({ start, path, end }: Drop) {
    expect(path.length).toBeGreaterThan(2);
    let last = start[1];
    for (const [, y] of path) {
      expect(y).toBeGreaterThan(last - 1);
      expect(y).toBeLessThan(end[1] + 2);
      last = y;
    }
  }

  async function settlesOnce(page: Page, { still = false } = {}) {
    await expect(needsPane(page).locator(".all-clear")).toBeVisible();
    await page.waitForTimeout(900);
    const frames = await seen(page);
    expect(frames).toHaveLength(still ? 2 : 3);
    const held = frames[0]!;
    const settled = frames.slice(1);
    expect(held).toMatchObject({ inBar: true, standIn: true, empty: false, flying: false });
    const { receipts, initiatives } = settled[0]!;
    for (const frame of settled) expect(frame).toMatchObject({ receipts, initiatives, inBar: false, standIn: false, empty: true });
    expect(settled.map((frame) => frame.flying)).toEqual(still ? [false] : [true, false]);
    expect(initiatives).toBeLessThan(held.initiatives - 100);
    const fell = await drops(page);
    expect(fell).toHaveLength(still ? 0 : held.receipts.length);
    for (const [i, drop] of fell.entries()) {
      for (const axis of [0, 1] as const) {
        expect(Math.abs(drop.start[axis] - held.receipts[i]![axis])).toBeLessThan(2);
        expect(Math.abs(drop.end[axis] - receipts[i]![axis])).toBeLessThan(2);
      }
      goesDown(drop);
    }
    return fell;
  }

  async function dropsFrom(page: Page, top: number, bottom: number) {
    await expect(needsPane(page).locator(".all-clear")).toBeVisible();
    await expect.poll(async () => (await drops(page)).length).toBe(1);
    await expect(page.locator(".dc-ghost")).toHaveCount(0);
    const [drop] = (await drops(page)) as [Drop];
    expect(drop.start[1]).toBeGreaterThanOrEqual(top);
    expect(drop.start[1]).toBeLessThan(bottom);
    expect(drop.end[1] - drop.start[1]).toBeGreaterThan(20);
    goesDown(drop);
    return drop;
  }

  async function clearsAway(page: Page, clear: (rev: number) => Promise<void>, act: Act) {
    await decide(page, "c0", act);
    await page.mouse.move(0, 0);
    await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
    await page.waitForTimeout(LINGER_MS);
    await watchFrames(page);
    await clear(2);
  }

  async function pointAt(page: Page, at: Locator) {
    const box = (await at.boundingBox())!;
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2, { steps: 4 });
  }

  test.describe("in Stacked Dispatch", () => {
    test.skip(({ isMobile }) => isMobile, "Needs you fits its cards on Stacked Dispatch");
    test.beforeEach(({ page }) => page.setViewportSize({ width: 1440, height: 900 }));

    for (const act of ["answer", "dismiss"] as const) {
      for (const motion of ["no-preference", "reduce"] as const) {
        test(`drops the receipt from the title bar as Initiatives moves up, once the pointer lingers and then leaves (${act}, motion ${motion})`, async ({ page }) => {
          await page.emulateMedia({ reducedMotion: motion });
          const { clear, initiatives } = await setUp(page);
          await decide(page, "c0", act);
          await pointAt(page, card(page, "c0"));
          await clear(2);
          await landed(page, `${WORD[act]} widgets#10`);
          await lingers(page);
          await pointAt(page, initiatives);
          await lingers(page);
          await page.mouse.move(0, 0);
          const fell = await settlesOnce(page, { still: motion === "reduce" });
          for (const { start, end } of fell) expect(end[1] - start[1]).toBeGreaterThan(20);
        });
      }

      test(`drops the receipt from the title bar when the card clears with the pointer already away (${act})`, async ({ page }) => {
        const { clear } = await setUp(page, 1, false);
        const bar = (await needsPane(page).locator(".pane-bar").boundingBox())!;
        await clearsAway(page, clear, act);
        await expect(needsPane(page).locator(".all-clear")).toBeVisible();
        await page.waitForTimeout(900);
        const frames = (await seen(page)).slice(1);
        const last = frames.at(-1)!;
        for (const frame of frames) expect(frame).toMatchObject({ receipts: last.receipts, initiatives: last.initiatives, standIn: false, empty: true });
        const [drop, ...more] = (await drops(page)) as [Drop];
        expect(more).toEqual([]);
        expect(drop.start[1]).toBeGreaterThanOrEqual(bar.y);
        expect(drop.start[1]).toBeLessThan(bar.y + bar.height);
        goesDown(drop);
      });
    }

    test("settles in one move a second after the pointer leaves the panes", async ({ page }) => {
      const { clear } = await setUp(page);
      await decide(page, "c0");
      await clear(2);
      await landed(page, "Back to worker widgets#10");
      await page.mouse.move(0, 0);
      await settlesOnce(page);
    });

    test("settles in one move from the keyboard, though the work below changed height", async ({ page }) => {
      const { clear } = await setUp(page);
      await needsPane(page).locator(".pane-title").hover();
      await decide(page, "c0", "answer", "keys");
      await clear(2);
      await landed(page, "Back to worker widgets#10");
      await expect(needsPane(page).locator(".nc-gone")).toBeFocused();
      await page.mouse.move(0, 0);
      await settlesOnce(page);
      await expect(needsPane(page).locator(".all-clear")).toBeFocused();
    });

    for (const where of ["its dashed line", "the pane's title bar"] as const) {
      test(`settles in one move when nothing else is left in the pane and focus is on ${where}`, async ({ page }) => {
        const { clear } = await setUp(page, 1, false);
        await needsPane(page).locator(".pane-title").hover();
        await decide(page, "c0", "answer", "keys");
        await clear(2);
        await landed(page, "Back to worker widgets#10");
        const focus = where === "its dashed line" ? needsPane(page).locator(".nc-gone") : needsPane(page).getByRole("button", { name: "Maximize Needs you" });
        await focus.focus();
        await page.mouse.move(0, 0);
        await settlesOnce(page);
        await expect(where === "its dashed line" ? needsPane(page).locator(".all-clear") : focus).toBeFocused();
      });
    }

    test("keeps everything still while keyboard focus is in Initiatives, then settles in one move", async ({ page }) => {
      const { clear, initiatives } = await setUp(page);
      await page.mouse.move(0, 0);
      await decide(page, "c0", "answer", "keys");
      const control = initiatives.getByRole("button", { name: "Maximize Initiatives" });
      await control.focus();
      await clear(2);
      await landed(page, "Back to worker widgets#10");
      await lingers(page);
      await expect(control).toBeFocused();
      await control.blur();
      await settlesOnce(page);
    });

    test("keeps the other card usable, never shows the empty state until both are cleared, then drops both receipts", async ({ page }) => {
      const { clear, initiatives } = await setUp(page, 2);
      await watchFrames(page);
      await decide(page, "c0");
      await clear(2, "c1");
      await expect(needsPane(page).locator(".nc-gone")).toHaveText("Back to worker widgets#10");
      const other = card(page, "c1").getByRole("button", { name: /^approve, reply to c1 / });
      await expect(other).toBeEnabled();
      await pointAt(page, initiatives);
      await expect(needsPane(page).locator(".nc-gone")).toHaveCount(0);
      await expect(other).toBeEnabled();
      await page.waitForTimeout(500);
      await decide(page, "c1", "dismiss");
      for (const frame of await seen(page)) expect(frame.empty).toBe(false);
      await pointAt(page, card(page, "c1"));
      await clear(3);
      await landed(page, "Back to worker widgets#10", "Dismissed widgets#11");
      await pointAt(page, initiatives);
      await lingers(page);
      await page.mouse.move(0, 0);
      expect(await settlesOnce(page)).toHaveLength(2);
    });
  });

  test("drops the receipt from the title bar in the Workspace layout", async ({ page, isMobile }) => {
    test.skip(isMobile, "phones have one layout");
    const { clear } = await setUp(page);
    await pickLayout(page, "workspace");
    const bar = (await needsPane(page).locator(".pane-bar").boundingBox())!;
    await clearsAway(page, clear, "dismiss");
    await dropsFrom(page, bar.y, bar.y + bar.height);
  });

  test("drops the receipt from the top of the pane on a phone", async ({ page, isMobile }) => {
    test.skip(!isMobile, "only phones show the pane without a title bar");
    const { clear } = await setUp(page);
    await clearsAway(page, clear, "dismiss");
    const top = (await needsPane(page).boundingBox())!.y;
    await dropsFrom(page, top - 40, top);
  });
});
