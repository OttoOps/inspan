import { expect, test, type Page } from "@playwright/test";
import { boardState, fromMenu, gateCards, holdStream, liveStream, pane, phoneSection, searchBox, serveBoard, watchCsp } from "./board";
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

test("launches a dictated ref with the This launch only choice it was asked with after the drawer closes", async ({ page }) => {
  await serveBoard(page, boardState());
  const pools = [{ name: "claude", driver: "claudeAgent", model: "opus", strategy: "weighted", members: [{ instanceId: "claude-1" }] }];
  await page.route(/\/api\/models$/, (route) => route.fulfill({ status: 200, json: { ...MODELS, pools } }));
  await fakeVoice(page, "acme widgets 12", "acme/widgets#12");
  let release = () => {};
  const held = new Promise<void>((r) => (release = r));
  await page.route(/\/api\/voice\/post-process$/, async (route) => {
    await held;
    return route.fulfill({ status: 200, json: { text: "acme/widgets#12" } });
  });
  const launched: unknown[] = [];
  await page.route(/\/api\/launch$/, (route) => {
    launched.push(route.request().postDataJSON());
    return route.fulfill({ status: 200, json: { results: [{ issue: "acme/widgets#12", ok: true, label: "widgets#12", resolution: "ref" }] } });
  });
  await page.goto("");
  await page.keyboard.press("l");
  const d = drawer(page);
  await d.getByRole("button", { name: "This launch only", exact: true }).click();
  await d.getByRole("group", { name: "This launch only", exact: true }).getByRole("button", { name: "Pool" }).click();
  const box = d.getByRole("textbox", { name: "Issues to launch, one per line" });
  await d.getByRole("button", { name: "Dictate issues to launch", exact: true }).click();
  await expect(d.getByRole("group", { name: "Dictation" })).toContainText("acme widgets 12");
  await box.press("Control+Enter");
  await d.getByRole("button", { name: "Close Launch and Ask" }).click();
  await expect(d).toBeHidden();
  release();
  await expect.poll(() => launched).toEqual([{ issues: ["acme/widgets#12"], modelOverrides: { ticket: { mode: "pool", pool: "claude" } } }]);
});

test("refuses a dictated launch whose choice went away after the drawer closed, and opens the next time clean", async ({ page }) => {
  await serveBoard(page, boardState());
  const pools = [{ name: "claude", driver: "claudeAgent", model: "opus", strategy: "weighted", members: [{ instanceId: "claude-1" }] }];
  let now: unknown[] = pools;
  await page.route(/\/api\/models$/, (route) => route.fulfill({ status: 200, json: { ...MODELS, pools: now } }));
  await fakeVoice(page, "acme widgets 12", "acme/widgets#12");
  let release = () => {};
  const held = new Promise<void>((r) => (release = r));
  await page.route(/\/api\/voice\/post-process$/, async (route) => {
    await held;
    return route.fulfill({ status: 200, json: { text: "acme/widgets#12" } });
  });
  const launched: unknown[] = [];
  await page.route(/\/api\/launch$/, (route) => {
    launched.push(route.request().postDataJSON());
    return route.fulfill({ status: 200, json: { results: [] } });
  });
  await page.goto("");
  await page.keyboard.press("l");
  const d = drawer(page);
  await d.getByRole("button", { name: "This launch only", exact: true }).click();
  await d.getByRole("group", { name: "This launch only", exact: true }).getByRole("button", { name: "Pool" }).click();
  const box = d.getByRole("textbox", { name: "Issues to launch, one per line" });
  await d.getByRole("button", { name: "Dictate issues to launch", exact: true }).click();
  await expect(d.getByRole("group", { name: "Dictation" })).toContainText("acme widgets 12");
  await box.press("Control+Enter");
  await d.getByRole("button", { name: "Close Launch and Ask" }).click();
  await expect(d).toBeHidden();
  now = [];
  const refreshed = page.waitForResponse(/\/api\/models$/);
  await fromMenu(page, "Settings");
  await refreshed;
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: "Close", exact: true }).click();
  await expect(settings).toBeHidden();
  release();
  await page.getByRole("button", { name: "Launch", exact: true }).click();
  await expect(box).toHaveValue(/acme\/widgets#12/);
  await expect(d.getByText(/for this launch is unavailable/)).toHaveCount(0);
  await expect(d.getByRole("group", { name: "This launch only", exact: true })).toHaveCount(0);
  expect(launched).toEqual([]);
});

test("holds back a dictated launch when the issues are edited before the transcript comes in", async ({ page }) => {
  await serve(page);
  await fakeVoice(page, "acme widgets 12", "acme/widgets#12");
  let release = () => {};
  const held = new Promise<void>((r) => (release = r));
  await page.route(/\/api\/voice\/post-process$/, async (route) => {
    await held;
    return route.fulfill({ status: 200, json: { text: "acme/widgets#12" } });
  });
  const launched: unknown[] = [];
  await page.route(/\/api\/launch$/, (route) => {
    launched.push(route.request().postDataJSON());
    return route.fulfill({ status: 200, json: { results: [] } });
  });
  await page.goto("");
  await page.keyboard.press("l");
  const d = drawer(page);
  const box = d.getByRole("textbox", { name: "Issues to launch, one per line" });
  await d.getByRole("button", { name: "Dictate issues to launch", exact: true }).click();
  await expect(d.getByRole("group", { name: "Dictation" })).toContainText("acme widgets 12");
  await box.press("Control+Enter");
  await box.fill("acme/widgets#13\n");
  release();
  await expect(box).toHaveValue(/acme\/widgets#13[\s\S]*acme\/widgets#12/);
  await expect(d.locator("#launch-held")).toBeVisible();
  await expect(d.locator("#launch-held")).toHaveText("The issues changed while the transcript came in, so nothing launched. Press Launch to send them.");
  expect(launched).toEqual([]);
});

test("holds back a dictated launch when a project choice changes before the transcript comes in", async ({ page }) => {
  await serveBoard(page, boardState());
  const projects = [
    { id: "p-docs", title: "docs" },
    { id: "p-widgets", title: "widgets", remote: { host: "github.com", path: "acme/widgets" } },
  ];
  await page.route(/\/api\/models$/, (route) => route.fulfill({ status: 200, json: { ...MODELS, projects } }));
  await fakeVoice(page, "acme widgets 12", "acme/widgets#12");
  let release = () => {};
  const held = new Promise<void>((r) => (release = r));
  await page.route(/\/api\/voice\/post-process$/, async (route) => {
    await held;
    return route.fulfill({ status: 200, json: { text: "acme/widgets#12" } });
  });
  const launched: unknown[] = [];
  await page.route(/\/api\/launch$/, (route) => {
    launched.push(route.request().postDataJSON());
    return route.fulfill({ status: 200, json: { results: [] } });
  });
  await page.goto("");
  await page.keyboard.press("l");
  const d = drawer(page);
  const box = d.getByRole("textbox", { name: "Issues to launch, one per line" });
  await box.fill("DOCS-2\n");
  const project = d.getByRole("combobox", { name: "Project for DOCS-2" });
  await project.selectOption("p-docs");
  await box.focus();
  await d.getByRole("button", { name: "Dictate issues to launch", exact: true }).click();
  await expect(d.getByRole("group", { name: "Dictation" })).toContainText("acme widgets 12");
  await box.press("Control+Enter");
  await project.selectOption("p-widgets");
  release();
  await expect(box).toHaveValue(/acme\/widgets#12/);
  await expect(d.locator("#launch-held")).toHaveText("The issues changed while the transcript came in, so nothing launched. Press Launch to send them.");
  expect(launched).toEqual([]);
});

test("holds back a dictated launch when the Flow queue adds an issue before the transcript comes in", async ({ page }) => {
  const state = { ...boardState(), flow: true };
  await serveBoard(page, state);
  await holdStream(page, state);
  await page.route(/\/api\/models$/, (route) => route.fulfill({ status: 200, json: MODELS }));
  const issue = { repo: "acme/widgets", number: 3, label: "widgets#3", url: "https://github.com/acme/widgets/issues/3", title: "Ready one", priority: null, milestone: null, createdAt: "", parent: null, unblockedBy: [] };
  await page.route(/\/api\/flow$/, (route) =>
    route.fulfill({ status: 200, json: { enabled: true, launch: "ask", maxTickets: 2, maxTicketsTotal: 4, free: 1, running: [], queue: [issue], blocked: [], skipped: [], graph: { nodes: [], edges: [], warnings: [] }, runs: [] } }),
  );
  await fakeVoice(page, "acme widgets 12", "acme/widgets#12");
  let release = () => {};
  const held = new Promise<void>((r) => (release = r));
  await page.route(/\/api\/voice\/post-process$/, async (route) => {
    await held;
    return route.fulfill({ status: 200, json: { text: "acme/widgets#12" } });
  });
  const launched: unknown[] = [];
  await page.route(/\/api\/launch$/, (route) => {
    launched.push(route.request().postDataJSON());
    return route.fulfill({ status: 200, json: { results: [] } });
  });
  await page.goto("#queue");
  await page.keyboard.press("l");
  const d = drawer(page);
  const box = d.getByRole("textbox", { name: "Issues to launch, one per line" });
  await d.getByRole("button", { name: "Dictate issues to launch", exact: true }).click();
  await expect(d.getByRole("group", { name: "Dictation" })).toContainText("acme widgets 12");
  await box.press("Control+Enter");
  await d.getByRole("button", { name: "Close Launch and Ask" }).click();
  await expect(d).toBeHidden();
  await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
  const row = page.locator('.fq-row[data-key="acme/widgets#3"]');
  await row.scrollIntoViewIfNeeded();
  await row.getByRole("link", { name: "Open issue widgets#3 on GitHub" }).focus();
  await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
  await page.keyboard.press("Shift+F10");
  await page.getByRole("menuitem", { name: "Launch a ticket for widgets#3" }).click();
  await expect(box).toHaveValue(/acme\/widgets#3/);
  release();
  await expect(box).toHaveValue(/acme\/widgets#12/);
  await expect(d.locator("#launch-held")).toHaveText("The issues changed while the transcript came in, so nothing launched. Press Launch to send them.");
  expect(launched).toEqual([]);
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

test("transcribes what was captured and says why when the microphone disconnects", async ({ page }) => {
  await serve(page);
  await fakeVoice(page, "why is ci red", "Why is CI red?");
  await page.addInitScript(() => {
    const md = navigator.mediaDevices;
    const real = md.getUserMedia.bind(md);
    const w = window as unknown as { micTracks: MediaStreamTrack[] };
    w.micTracks = [];
    md.getUserMedia = async (c) => {
      const stream = await real(c);
      w.micTracks.push(...stream.getTracks());
      return stream;
    };
  });
  await page.goto("");
  await page.keyboard.press("a");
  const d = drawer(page);
  await d.getByRole("button", { name: "Dictate your question", exact: true }).click();
  const box = d.getByRole("group", { name: "Dictation" });
  await expect(box).toContainText("why is ci red");
  await page.evaluate(() => {
    for (const t of (window as unknown as { micTracks: MediaStreamTrack[] }).micTracks) t.dispatchEvent(new Event("ended"));
  });
  const q = d.getByRole("textbox", { name: "Question about the board, or work to launch in a project" });
  await expect(q).toHaveValue("Why is CI red?");
  await expect(box).toContainText("The microphone disconnected.");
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
  const slot = pane(page, "needs").locator(".nc-item").first();
  const tall = (await slot.boundingBox())!.height;
  await emit({ ...state, rev: 2, cards: [{ ...card, token: "tok-moved", text: "Merge #81 at e5ec08d?" }] });
  const tiles = pane(page, "needs").locator("article.nc");
  await expect(tiles).toHaveCount(1);
  await expect(pane(page, "needs").locator(".nc-wait")).toHaveText("Order updates when you move away");
  const held = pane(page, "needs").locator("article.nc[data-stale]");
  await expect(held).toHaveCount(1);
  expect((await slot.boundingBox())!.height).toBeCloseTo(tall, 0);
  await expect(held.getByRole("group", { name: "Dictation" })).toContainText("Recording");
  await held.getByRole("textbox", { name: "Reply to c0 widgets#10" }).press("Enter");
  await expect(held.getByRole("textbox", { name: "Reply to c0 widgets#10" })).toHaveValue("Merge it.");
  await expect(held.getByRole("group", { name: "Dictation" })).toContainText("This decision changed while you dictated.");
  await expect(input).toHaveValue("Merge it.");
  await page.waitForTimeout(1500);
  expect(answers).toEqual([]);
  await held.getByRole("group", { name: "Dictation" }).getByRole("button", { name: "Close" }).click();
  await expect(pane(page, "needs").getByRole("group", { name: "c0 changed" })).toContainText("“Merge it.”");
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await page.mouse.move(0, 0);
  await pane(page, "needs").locator(".pane-body").evaluate((el) => el.scrollTo(0, 0));
  await expect(tiles).toHaveCount(1, { timeout: 10000 });
  await expect(pane(page, "needs").locator("article.nc[data-stale]")).toHaveCount(0);
  await expect(tiles.getByRole("button", { name: "Use your earlier draft for c0 widgets#10" })).toBeVisible();
  expect(answers).toEqual([]);
});

test("sends a dictated card reply when a filter hides its card mid-dictation", async ({ page, isMobile }) => {
  await fakeVoice(page, "merge it", "Merge it.");
  const { answers, tile } = await replyBoard(page);
  await tile.getByRole("button", { name: "Dictate a reply to c0 widgets#10", exact: true }).click();
  await expect(tile.getByRole("group", { name: "Dictation" })).toContainText("merge it");
  const box = await searchBox(page);
  await box.fill("zzzqqq");
  if (isMobile) await box.press("Enter");
  const held = pane(page, "needs").locator("article.nc");
  await expect(held).toHaveCount(1);
  await expect(held).not.toHaveAttribute("data-stale");
  await held.getByRole("textbox", { name: "Reply to c0 widgets#10" }).press("Enter");
  await expect.poll(() => answers).toEqual([expect.objectContaining({ text: "Merge it." })]);
});

test("keeps a held card reply across phone tab switches", async ({ page, isMobile }) => {
  test.skip(!isMobile, "phone tabs");
  await fakeVoice(page, "merge it", "Merge it.");
  const { state, emit, answers, tile } = await replyBoard(page);
  await tile.getByRole("button", { name: "Dictate a reply to c0 widgets#10", exact: true }).click();
  await expect(tile.getByRole("group", { name: "Dictation" })).toContainText("merge it");
  await emit({ ...state, rev: 2, cards: [] });
  await phoneSection(page, /^PRs in progress/);
  await phoneSection(page, /^Needs you/);
  const held = pane(page, "needs").locator("article.nc[data-stale]");
  await held.getByRole("button", { name: "Stop dictating" }).click();
  const input = held.getByRole("textbox", { name: "Reply to c0 widgets#10" });
  await expect(input).toHaveValue("Merge it.");
  await phoneSection(page, /^PRs in progress/);
  await phoneSection(page, /^Needs you/);
  await expect(held.getByRole("group", { name: "Dictation" })).toContainText("This decision changed while you dictated.");
  await expect(input).toHaveValue("Merge it.");
  expect(answers).toEqual([]);
});

test("stays on Dispatch while a card reply is being dictated", async ({ page }) => {
  await fakeVoice(page, "merge it", "Merge it.");
  const { answers, tile } = await replyBoard(page);
  await tile.getByRole("button", { name: "Dictate a reply to c0 widgets#10", exact: true }).click();
  await expect(tile.getByRole("group", { name: "Dictation" })).toContainText("merge it");
  await page.locator("#vtab-issues").click();
  await expect(page.getByText("Finish the dictation on the Needs you card, or close its note, first.")).toBeAttached();
  await expect(page.locator("#vtab-dispatch")).toHaveAttribute("aria-selected", "true");
  await expect(page.locator("#vtab-dispatch")).toBeFocused();
  await page.keyboard.press("ArrowRight");
  await expect(page.locator("#vtab-dispatch")).toBeFocused();
  await page.evaluate(() => (window.location.hash = "#queue"));
  await expect.poll(() => page.evaluate(() => window.location.hash)).toBe("#dispatch");
  await tile.getByRole("button", { name: "Stop dictating" }).click();
  await expect(tile.getByRole("textbox", { name: "Reply to c0 widgets#10" })).toHaveValue("Merge it.");
  await page.locator("#vtab-issues").click();
  await expect(page.locator("#vtab-issues")).toHaveAttribute("aria-selected", "true");
  expect(answers).toEqual([]);
});

test("keeps a held card reply on Dispatch until its note is closed", async ({ page }) => {
  await fakeVoice(page, "merge it", "Merge it.");
  const { state, emit, answers, tile } = await replyBoard(page);
  await tile.getByRole("button", { name: "Dictate a reply to c0 widgets#10", exact: true }).click();
  await expect(tile.getByRole("group", { name: "Dictation" })).toContainText("merge it");
  await emit({ ...state, rev: 2, cards: [] });
  const held = pane(page, "needs").locator("article.nc[data-stale]");
  await held.getByRole("button", { name: "Stop dictating" }).click();
  await expect(held.getByRole("textbox", { name: "Reply to c0 widgets#10" })).toHaveValue("Merge it.");
  await page.locator("#vtab-issues").click();
  await expect(page.locator("#vtab-dispatch")).toHaveAttribute("aria-selected", "true");
  await expect(held.getByRole("group", { name: "Dictation" })).toContainText("This decision changed while you dictated.");
  await held.getByRole("group", { name: "Dictation" }).getByRole("button", { name: "Close" }).click();
  await page.locator("#vtab-issues").click();
  await expect(page.locator("#vtab-issues")).toHaveAttribute("aria-selected", "true");
  expect(answers).toEqual([]);
});

test("keeps a ticket chip from leaving Dispatch while a card reply is being dictated", async ({ page }) => {
  await fakeVoice(page, "merge it", "Merge it.");
  const [card] = gateCards(1);
  const settled = { thread: "th-5", label: "widgets#5", issue: "acme/widgets#5", repo: "acme/widgets", title: "Fix the export", status: "done", done: true, workers: [], settledIso: "2026-12-01T09:00:00Z" };
  const state = { ...boardState([{ ...card, text: "After [[ticket:widgets#5]]?" }]), settled: { tickets: [settled], asks: [] } };
  await serveBoard(page, state);
  await page.route(/\/api\/models$/, (route) => route.fulfill({ status: 200, json: MODELS }));
  await page.goto("./");
  const tile = pane(page, "needs").locator("article.nc").first();
  await tile.getByRole("button", { name: "More for c0 widgets#10" }).click();
  await page.getByRole("menuitem", { name: "Reply in your own words to c0 widgets#10" }).click();
  await tile.getByRole("button", { name: "Dictate a reply to c0 widgets#10", exact: true }).click();
  await expect(tile.getByRole("group", { name: "Dictation" })).toContainText("merge it");
  await tile.getByRole("button", { name: "Show widgets#5 in Finished, Settled" }).click();
  await expect(page.locator("#vtab-dispatch")).toHaveAttribute("aria-selected", "true");
  await expect(tile.getByRole("status").filter({ hasText: "Finish the dictation on the Needs you card, or close its note, first." })).toBeAttached();
  await expect(tile.getByRole("status").filter({ hasText: "Finish the dictation" })).toHaveCount(0, { timeout: 10000 });
  await expect(tile.getByRole("group", { name: "Dictation" })).toContainText("Recording");
});

test("lets a card's unavailable-mic note stay open through Escape without holding the view", async ({ page }) => {
  await page.route(/\/api\/voice\/status$/, (route) => route.fulfill({ status: 200, json: { available: true, state: "missing-model" } }));
  const { tile } = await replyBoard(page);
  const input = tile.getByRole("textbox", { name: "Reply to c0 widgets#10" });
  const mic = tile.getByRole("button", { name: /^Dictate a reply to c0 widgets#10, unavailable: no speech model/ });
  await mic.focus();
  await mic.press("Enter");
  await expect(tile.getByRole("group", { name: "Dictation" })).toContainText("no speech model is installed");
  await input.focus();
  await input.press("Escape");
  await expect(input).toBeVisible();
  await expect(tile.getByRole("group", { name: "Dictation" })).toBeVisible();
  await page.locator("#vtab-issues").click();
  await expect(page.locator("#vtab-issues")).toHaveAttribute("aria-selected", "true");
});

test("keeps Full message open when its ticket chip cannot leave a held card reply", async ({ page }) => {
  await fakeVoice(page, "merge it", "Merge it.");
  const [c0, c1] = gateCards(2);
  const settled = { thread: "th-5", label: "widgets#5", issue: "acme/widgets#5", repo: "acme/widgets", title: "Fix the export", status: "done", done: true, workers: [], settledIso: "2026-12-01T09:00:00Z" };
  const state = { ...boardState([c0, { ...c1, text: "After [[ticket:widgets#5]]?" }]), settled: { tickets: [settled], asks: [] } };
  await page.route(/\/api\/models$/, (route) => route.fulfill({ status: 200, json: MODELS }));
  await page.route(/\/api\/state/, (route) => route.fulfill({ status: 200, json: state }));
  await page.route(/\/api\/msg\//, (route) => route.fulfill({ status: 200, json: { body: "After [[ticket:widgets#5]]?", from: "thread-1" } }));
  const emit = await liveStream(page, state);
  await page.goto("");
  const needs = pane(page, "needs");
  const tile = needs.locator('article.nc[data-card="c0"]');
  await tile.getByRole("button", { name: "More for c0 widgets#10" }).click();
  await page.getByRole("menuitem", { name: "Reply in your own words to c0 widgets#10" }).click();
  await tile.getByRole("button", { name: "Dictate a reply to c0 widgets#10", exact: true }).click();
  await expect(tile.getByRole("group", { name: "Dictation" })).toContainText("merge it");
  await emit({ ...state, rev: 2, cards: [state.cards[1]] });
  const held = needs.locator("article.nc[data-stale]");
  await held.getByRole("button", { name: "Stop dictating" }).click();
  await expect(held.getByRole("group", { name: "Dictation" })).toContainText("This decision changed while you dictated.");
  const other = needs.locator('article.nc[data-card="c1"]');
  await other.getByRole("button", { name: "More for c1 widgets#11" }).click();
  await page.getByRole("menuitem", { name: "Full message for c1 widgets#11" }).click();
  const dialog = page.locator("dialog.nc-dlg");
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "Show widgets#5 in Finished, Settled" }).first().click();
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole("status").filter({ hasText: "Finish the dictation on the Needs you card, or close its note, first." })).toBeAttached();
  await expect(page.locator("#vtab-dispatch")).toHaveAttribute("aria-selected", "true");
});

test("keeps a closed card's reply and its mic note on Dispatch until the note is closed", async ({ page }) => {
  await page.route(/\/api\/voice\/status$/, (route) => route.fulfill({ status: 200, json: { available: true, state: "missing-model" } }));
  const { state, emit, tile } = await replyBoard(page);
  const input = tile.getByRole("textbox", { name: "Reply to c0 widgets#10" });
  await input.fill("keep me");
  const mic = tile.getByRole("button", { name: /^Dictate a reply to c0 widgets#10, unavailable: no speech model/ });
  await mic.focus();
  await mic.press("Enter");
  await expect(tile.getByRole("group", { name: "Dictation" })).toContainText("no speech model is installed");
  await emit({ ...state, rev: 2, cards: [] });
  const held = pane(page, "needs").locator("article.nc[data-stale]");
  await expect(held.getByRole("textbox", { name: "Reply to c0 widgets#10" })).toHaveValue("keep me");
  await page.locator("#vtab-issues").click();
  await expect(page.locator("#vtab-dispatch")).toHaveAttribute("aria-selected", "true");
  await expect(held.getByRole("textbox", { name: "Reply to c0 widgets#10" })).toHaveValue("keep me");
  await held.getByRole("group", { name: "Dictation" }).getByRole("button", { name: "Close" }).click();
  await page.locator("#vtab-issues").click();
  await expect(page.locator("#vtab-issues")).toHaveAttribute("aria-selected", "true");
});
