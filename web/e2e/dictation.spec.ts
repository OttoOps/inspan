import { expect, test, type Page } from "@playwright/test";
import { boardState, gateCards, liveStream, pane, serveBoard, watchCsp } from "./board";
import { VOICE_HEARD, VOICE_PREVIEW, VOICE_TICKET } from "./voiceSocket";

const MODELS = {
  instanceLabels: { "claude-1": "Claude" },
  ticket: { mode: "model", instanceId: "claude-1", model: "opus", source: "default" },
  ask: { mode: "model", instanceId: "claude-1", model: "sonnet", source: "board" },
  projects: [],
  repoOverrides: [],
};

test.use({ launchOptions: { args: ["--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream"] }, permissions: ["microphone"] });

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

async function serve(page: Page) {
  await serveBoard(page, boardState());
  await page.route(/\/api\/models$/, (route) => route.fulfill({ status: 200, json: MODELS }));
}

const drawer = (page: Page) => page.getByRole("dialog", { name: /Launch tickets|Ask your agent/ });

async function fakeVoice(page: Page, heard: string, cleaned: string) {
  await page.route(/\/api\/voice\/status$/, (route) => route.fulfill({ status: 200, json: { available: true, supportsStreaming: true } }));
  await page.route(/\/api\/voice\/stream-ticket$/, (route) => route.fulfill({ status: 200, json: { ticket: "tk1", expiresAt: "" } }));
  await page.route(/\/api\/voice\/post-process$/, (route) => route.fulfill({ status: 200, json: { text: cleaned } }));
  await page.routeWebSocket(/\/api\/voice\/stream/, (ws) => {
    ws.onMessage((m) => {
      if (typeof m !== "string") return ws.send(JSON.stringify({ type: "update", text: { committed: heard, tentative: "" } }));
      const msg = JSON.parse(m) as { type: string };
      if (msg.type === "start") ws.send(JSON.stringify({ type: "ready" }));
      if (msg.type === "finish") ws.send(JSON.stringify({ type: "finished", text: heard }));
    });
  });
}

test("asks the dictated question when Enter is pressed while recording", async ({ page }) => {
  await serve(page);
  await fakeVoice(page, "why is ci red", "Why is CI red?");
  const asked: unknown[] = [];
  await page.route(/\/api\/ask$/, (route) => {
    asked.push(route.request().postDataJSON());
    return route.fulfill({ status: 200, json: { id: "a1" } });
  });
  await page.goto("");
  await page.keyboard.press("a");
  const d = drawer(page);
  const q = d.getByRole("textbox", { name: "Question about the board, or work to launch in a project" });
  await q.fill("Quick one:");
  await d.getByRole("button", { name: "Dictate your question", exact: true }).click();
  await expect(d.getByRole("group", { name: "Dictation" })).toContainText("why is ci red");
  await q.press("Enter");
  await expect.poll(() => asked).toEqual([{ question: "Quick one: Why is CI red?" }]);
  await expect(q).toHaveValue("");
});

test("launches the dictated ref when Ctrl+Enter is pressed while recording", async ({ page }) => {
  await serve(page);
  await fakeVoice(page, "acme widgets 12", "acme/widgets#12");
  const launched: unknown[] = [];
  await page.route(/\/api\/launch$/, (route) => {
    launched.push((route.request().postDataJSON() as { issues: unknown }).issues);
    return route.fulfill({ status: 200, json: { results: [{ issue: "acme/widgets#12", ok: true, label: "widgets#12", resolution: "ref" }] } });
  });
  await page.goto("");
  await page.keyboard.press("l");
  const d = drawer(page);
  const box = d.getByRole("textbox", { name: "Issues to launch, one per line" });
  await d.getByRole("button", { name: "Dictate issues to launch", exact: true }).click();
  await expect(d.getByRole("group", { name: "Dictation" })).toContainText("acme widgets 12");
  await box.press("Control+Enter");
  await expect.poll(() => launched).toEqual([["acme/widgets#12"]]);
});

test("streams the fake microphone through the PCM worklet and a real same-origin socket", async ({ page }) => {
  await serve(page);
  await page.route(/\/api\/voice\/status$/, (route) => route.fulfill({ status: 200, json: { available: true, supportsStreaming: true } }));
  await page.route(/\/api\/voice\/stream-ticket$/, (route) => route.fulfill({ status: 200, json: { ticket: VOICE_TICKET, expiresAt: "" } }));
  const cleaned: { transcript?: string }[] = [];
  await page.route(/\/api\/voice\/post-process$/, (route) => {
    cleaned.push(route.request().postDataJSON() as { transcript?: string });
    return route.fulfill({ status: 200, json: { text: "Why is CI red?" } });
  });
  const sockets: string[] = [];
  page.on("websocket", (ws) => sockets.push(new URL(ws.url()).pathname));
  await page.goto("");
  await page.keyboard.press("a");
  const d = drawer(page);
  await d.getByRole("button", { name: "Dictate your question", exact: true }).click();
  const box = d.getByRole("group", { name: "Dictation" });
  await expect(box).toContainText("Recording");
  await expect(box).toContainText(VOICE_PREVIEW.committed + VOICE_PREVIEW.tentative);
  await d.getByRole("button", { name: "Stop dictating" }).click();
  const q = d.getByRole("textbox", { name: "Question about the board, or work to launch in a project" });
  await expect(q).toHaveValue("Why is CI red?");
  await expect(box).toBeHidden();
  expect(sockets).toEqual(["/api/voice/stream"]);
  expect(cleaned[0]?.transcript).toBe(VOICE_HEARD);
});

test("asks a question dictated during an earlier ask once that ask is done, keeping later edits", async ({ page }) => {
  await serve(page);
  await fakeVoice(page, "why is ci red", "Why is CI red?");
  const asked: unknown[] = [];
  let release = () => {};
  const held = new Promise<void>((done) => (release = done));
  await page.route(/\/api\/ask$/, async (route) => {
    asked.push(route.request().postDataJSON());
    if (asked.length === 1) await held;
    return route.fulfill({ status: 200, json: { id: `a${asked.length}` } });
  });
  await page.goto("");
  await page.keyboard.press("a");
  const d = drawer(page);
  const q = d.getByRole("textbox", { name: "Question about the board, or work to launch in a project" });
  await q.fill("First?");
  await q.press("Enter");
  await expect.poll(() => asked.length).toBe(1);
  await q.fill("");
  await d.getByRole("button", { name: "Dictate your question", exact: true }).click();
  await expect(d.getByRole("group", { name: "Dictation" })).toContainText("why is ci red");
  await q.press("Enter");
  await expect(q).toHaveValue("Why is CI red?");
  expect(asked).toHaveLength(1);
  await q.fill("Next draft");
  release();
  await expect.poll(() => asked).toEqual([{ question: "First?" }, { question: "Why is CI red?" }]);
  await expect(q).toHaveValue("Next draft");
});

test("says why the microphone is off when T3 Code has no speech model", async ({ page }) => {
  await serve(page);
  await page.route(/\/api\/voice\/status$/, (route) => route.fulfill({ status: 200, json: { available: true, state: "missing-model" } }));
  await page.goto("");
  await page.keyboard.press("l");
  const mic = drawer(page).getByRole("button", { name: /^Dictate issues to launch, unavailable: no speech model is installed/ });
  await expect(mic).toHaveAttribute("aria-disabled", "true");
});

async function replyBoard(page: Page) {
  const state = { ...boardState(gateCards(1)), service: { undoSecs: 1 } };
  await page.route(/\/api\/models$/, (route) => route.fulfill({ status: 200, json: MODELS }));
  await page.route(/\/api\/state/, (route) => route.fulfill({ status: 200, json: state }));
  const emit = await liveStream(page, state);
  const answers: unknown[] = [];
  await page.route(/\/api\/cards\/[^/]+\/answer$/, (route) => {
    answers.push(route.request().postDataJSON());
    return route.fulfill({ status: 200, json: { ok: true } });
  });
  await page.goto("");
  const tile = pane(page, "needs").locator("article.nc").first();
  await tile.getByRole("button", { name: "More for c0 widgets#10" }).click();
  await page.getByRole("menuitem", { name: "Reply in your own words to c0 widgets#10" }).click();
  return { state, emit, answers, tile };
}

test("sends a dictated card reply once the text is in when Send is pressed while recording", async ({ page }) => {
  await fakeVoice(page, "merge after the release", "Merge after the release.");
  const { answers, tile } = await replyBoard(page);
  await tile.getByRole("button", { name: "Dictate a reply to c0 widgets#10", exact: true }).click();
  await expect(tile.getByRole("group", { name: "Dictation" })).toContainText("merge after the release");
  await tile.getByRole("button", { name: "Send reply to c0 widgets#10" }).click();
  await expect(tile).toContainText("Sending “Merge after the release.” to widgets#10");
  await expect.poll(() => answers).toEqual([expect.objectContaining({ text: "Merge after the release." })]);
});

test("holds a dictated card reply back when the card changes while recording", async ({ page }) => {
  await fakeVoice(page, "merge it", "Merge it.");
  const { state, emit, answers, tile } = await replyBoard(page);
  const input = tile.getByRole("textbox", { name: "Reply to c0 widgets#10" });
  await tile.getByRole("button", { name: "Dictate a reply to c0 widgets#10", exact: true }).click();
  await expect(tile.getByRole("group", { name: "Dictation" })).toContainText("merge it");
  const [card] = gateCards(1);
  await emit({ ...state, rev: 2, cards: [{ ...card, token: "tok-moved", text: "Merge #81 at e5ec08d?" }] });
  const tiles = pane(page, "needs").locator("article.nc");
  await expect(tiles).toHaveCount(2);
  const held = pane(page, "needs").locator("article.nc[data-stale]");
  await expect(held).toHaveCount(1);
  await expect(held.getByRole("group", { name: "Dictation" })).toContainText("Recording");
  await held.getByRole("textbox", { name: "Reply to c0 widgets#10" }).press("Enter");
  await expect(held.getByRole("textbox", { name: "Reply to c0 widgets#10" })).toHaveValue("Merge it.");
  await expect(held.getByRole("group", { name: "Dictation" })).toContainText("This decision changed while you dictated.");
  await expect(input).toHaveValue("Merge it.");
  await page.waitForTimeout(1500);
  expect(answers).toEqual([]);
  await held.getByRole("group", { name: "Dictation" }).getByRole("button", { name: "Close" }).click();
  await expect(tiles).toHaveCount(1);
  await expect(pane(page, "needs").locator("article.nc[data-stale]")).toHaveCount(0);
});

test("sends a dictated card reply when a filter hides its card mid-dictation", async ({ page }) => {
  await fakeVoice(page, "merge it", "Merge it.");
  const { answers, tile } = await replyBoard(page);
  await tile.getByRole("button", { name: "Dictate a reply to c0 widgets#10", exact: true }).click();
  await expect(tile.getByRole("group", { name: "Dictation" })).toContainText("merge it");
  await page.getByRole("searchbox", { name: "Search the board" }).fill("zzzqqq");
  const held = pane(page, "needs").locator("article.nc");
  await expect(held).toHaveCount(1);
  await expect(held).not.toHaveAttribute("data-stale");
  await held.getByRole("textbox", { name: "Reply to c0 widgets#10" }).press("Enter");
  await expect.poll(() => answers).toEqual([expect.objectContaining({ text: "Merge it." })]);
});
