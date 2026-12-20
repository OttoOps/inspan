import { expect, test, type Locator, type Page, type Route } from "@playwright/test";
import type { ThemeSession } from "../src/api/generated/ThemeSession";
import type { TurnStatus } from "../src/api/generated/TurnStatus";
import { builtinTheme } from "../src/theme/builtins";
import type { ThemeFile } from "../src/theme/schema";
import { boardState, fromMenu, liveStream, serveBoard, watchCsp } from "./board";
import { setPrefs } from "./parity";
import { FakeThemes, rgb } from "./themes";

const WARM_CANVAS = "#1c1714";
const WARMER_CANVAS = "#241a12";
const BLUER_CANVAS = "#121a24";
const AT = "2026-12-10T10:00:00Z";

type Emit = (next: unknown) => Promise<void>;

class FakeSessions {
  sessions: ThemeSession[] = [];
  files = new Map<string, ThemeFile[]>();
  turns: { id: string; body: { request: string; revision?: number | null } }[] = [];
  starts: unknown[] = [];
  ends: string[] = [];
  refuseEnd = false;
  private rev = 1;
  private clock = 0;

  constructor(
    private readonly themes: FakeThemes,
    private readonly emit: Emit,
  ) {}

  private tick(): string {
    this.clock += 1;
    return `2026-12-10T10:${String(this.clock).padStart(2, "0")}:00Z`;
  }

  async push(): Promise<void> {
    this.rev += 1;
    await this.emit({ ...boardState(), rev: this.rev, themeSessions: this.sessions });
  }

  private find(id: string): ThemeSession | undefined {
    return this.sessions.find((s) => s.id === id);
  }

  private full(s: ThemeSession): ThemeSession {
    const files = this.files.get(s.id) ?? [];
    return { ...s, revisions: s.revisions.map((r) => ({ ...r, file: files[r.n - 1]! })) };
  }

  private update(id: string, patch: (s: ThemeSession) => ThemeSession): void {
    this.sessions = this.sessions.map((s) => (s.id === id ? { ...patch(s), updatedAt: this.tick() } : s));
  }

  async status(id: string, status: TurnStatus, reply: string | null = null): Promise<void> {
    this.update(id, (s) => ({
      ...s,
      thread: "th-theme-1",
      link: "https://app.t3.codes/threads/p/th-theme-1",
      status,
      turns: s.turns.map((t, i) => (i === s.turns.length - 1 ? { ...t, status, reply } : t)),
    }));
    await this.push();
  }

  async propose(id: string, file: ThemeFile): Promise<string> {
    const s = this.find(id)!;
    const last = s.revisions.at(-1);
    const proposal = { thread: "th-theme-1", basedOn: s.basedOn, at: this.tick() };
    let theme: string;
    if (last && this.themes.proposals.has(last.theme)) {
      theme = last.theme;
      this.themes.library.set(theme, file);
      this.themes.versions.set(theme, `r${(last.n ?? 0) + 1}`);
      this.themes.proposals.set(theme, proposal);
    } else theme = this.themes.propose(file, proposal);
    const n = (last?.n ?? 0) + 1;
    this.files.set(id, [...(this.files.get(id) ?? []), file]);
    this.update(id, (x) => ({ ...x, revisions: [...x.revisions, { n, turn: x.turns.length, theme, name: file.name, at: AT }] }));
    await this.push();
    return theme;
  }

  async serve(page: Page): Promise<void> {
    await page.route(/\/api\/board\/theme\/sessions$/, (route) => this.start(route));
    await page.route(/\/api\/board\/theme\/sessions\/[^/]+(\/turns)?$/, (route) => this.one(route));
  }

  private async start(route: Route): Promise<void> {
    const body = route.request().postDataJSON() as { request: string; basedOn: string | null; theme: unknown };
    this.starts.push(body);
    const id = `ts${this.sessions.length + 1}`;
    const s: ThemeSession = {
      id,
      basedOn: body.basedOn,
      thread: null,
      link: null,
      at: AT,
      updatedAt: this.tick(),
      status: "pending",
      turns: [{ n: 1, text: body.request, at: AT, status: "pending", reply: null, repliedAt: null }],
      revisions: [],
    };
    this.sessions = [s, ...this.sessions];
    await route.fulfill({ status: 201, json: s });
    await this.push();
  }

  private async one(route: Route): Promise<void> {
    const request = route.request();
    const parts = new URL(request.url()).pathname.split("/");
    const turns = parts.at(-1) === "turns";
    const id = decodeURIComponent(turns ? parts.at(-2)! : parts.at(-1)!);
    const s = this.find(id);
    if (!s) return route.fulfill({ status: 404, json: { error: `no theme session "${id}"` } });
    if (request.method() === "GET") return route.fulfill({ status: 200, json: this.full(s) });
    if (request.method() === "DELETE") {
      this.ends.push(id);
      if (this.refuseEnd) return route.fulfill({ status: 400, json: { error: "archiving the session's thread failed, so the session stays: T3 refused" } });
      this.sessions = this.sessions.filter((x) => x.id !== id);
      await route.fulfill({ status: 200, json: { deleted: id } });
      return this.push();
    }
    const body = request.postDataJSON() as { request: string; revision?: number | null };
    this.turns.push({ id, body });
    if (s.status === "pending" || s.status === "running" || s.status === "waiting") {
      return route.fulfill({ status: 409, json: { error: "the agent is still working on the last change; wait for its reply" } });
    }
    this.update(id, (x) => ({ ...x, status: "running", turns: [...x.turns, { n: x.turns.length + 1, text: body.request, at: AT, status: "running", reply: null, repliedAt: null }] }));
    await route.fulfill({ status: 200, json: this.full(this.find(id)!) });
    await this.push();
  }
}

function variant(name: string, canvas: string): ThemeFile {
  return { version: 1, name, appearance: "dark", canvas, accent: "#e29524", source: { kind: "ai" } };
}

async function openBoard(page: Page) {
  const csp = await watchCsp(page);
  await setPrefs(page, "dark", "dispatch");
  const state = { ...boardState(), themeSessions: [] };
  const emit = await liveStream(page, state);
  await serveBoard(page, state);
  const themes = new FakeThemes(null);
  await themes.serve(page);
  const sessions = new FakeSessions(themes, emit);
  await sessions.serve(page);
  await page.goto("./");
  await expect(page.locator(".top")).toBeVisible();
  return { themes, sessions, csp };
}

async function openThemesTab(page: Page, isMobile: boolean): Promise<Locator> {
  await fromMenu(page, "Settings");
  const dlg = page.getByRole("dialog", { name: "Settings" });
  if (isMobile) await dlg.getByRole("button", { name: /^Themes/ }).click();
  else await dlg.getByRole("tab", { name: "Themes", exact: true }).click();
  await dlg.locator(".tl-chat > summary").click();
  return dlg.getByRole("region", { name: "Theme chat" });
}

async function send(chat: Locator, label: string, text: string) {
  await chat.getByRole("textbox", { name: label }).fill(text);
  await chat.getByRole("button", { name: "Send" }).click();
}

const body = (page: Page) => page.locator("body");
const dispatchCanvas = () => rgb(builtinTheme("dispatch")!.theme.dark.canvas);
const changes = (chat: Locator) => chat.getByRole("list", { name: "Changes in this session" }).getByRole("listitem");

test("iterates on a theme in Settings over several turns, previews each draft, steps back and applies", async ({ page, isMobile }) => {
  const { themes, sessions, csp } = await openBoard(page);
  const chat = await openThemesTab(page, isMobile);

  await send(chat, "Describe a theme change", "warmer");
  await expect(changes(chat).first()).toContainText("Waiting for T3 to start the agent…");
  expect(sessions.starts).toEqual([{ request: "warmer", basedOn: null, theme: expect.objectContaining({ version: 1 }) }]);
  await sessions.status("ts1", "running");
  await expect(changes(chat).first()).toContainText("The agent is working on it…");
  await expect(chat.getByRole("link", { name: "open its thread" })).toHaveAttribute("href", "https://app.t3.codes/threads/p/th-theme-1");

  const draft = await sessions.propose("ts1", variant("Dispatch Warm", WARM_CANVAS));
  await sessions.status("ts1", "answered", "Warmed the canvas.");
  await expect(changes(chat).first()).toContainText("Warmed the canvas.");
  await expect(body(page)).toHaveCSS("background-color", rgb(WARM_CANVAS));
  const summary = page.locator(".tl-chat > summary");
  await chat.getByRole("textbox", { name: "Next change" }).fill("try warmer");
  await summary.click();
  await expect(body(page)).toHaveCSS("background-color", dispatchCanvas());
  await expect(summary).toContainText("Continue");
  await summary.click();
  await expect(body(page)).toHaveCSS("background-color", rgb(WARM_CANVAS));
  await expect(chat.getByRole("textbox", { name: "Next change" })).toHaveValue("try warmer");
  await page.locator(".tl-saved > summary").click();
  await expect(page.getByRole("dialog", { name: "Settings" }).getByRole("list", { name: "Your themes" })).toContainText("Dispatch Warm");

  await send(chat, "Next change", "warmer still");
  await expect(chat.getByRole("textbox", { name: "Next change" })).toBeDisabled();
  expect(sessions.turns).toEqual([{ id: "ts1", body: { request: "warmer still" } }]);
  await sessions.propose("ts1", variant("Dispatch Warmer", WARMER_CANVAS));
  await sessions.status("ts1", "answered", "Warmer again.");
  await expect(changes(chat)).toHaveCount(2);
  await expect(body(page)).toHaveCSS("background-color", rgb(WARMER_CANVAS));

  await chat.getByRole("button", { name: "Draft 1: Dispatch Warm" }).click();
  await expect(body(page)).toHaveCSS("background-color", rgb(WARM_CANVAS));
  await expect(chat.getByRole("group", { name: "Shown draft" })).toContainText("Your next change starts from this draft.");
  await send(chat, "Next change", "but bluer");
  expect(sessions.turns.at(-1)).toEqual({ id: "ts1", body: { request: "but bluer", revision: 1 } });
  await sessions.propose("ts1", variant("Dispatch Blue", BLUER_CANVAS));
  await sessions.status("ts1", "answered", "Cooled it from draft 1.");
  await expect(body(page)).toHaveCSS("background-color", rgb(BLUER_CANVAS));

  await chat.getByRole("button", { name: "Draft 1: Dispatch Warm" }).click();
  await expect(body(page)).toHaveCSS("background-color", rgb(WARM_CANVAS));
  await chat.getByRole("button", { name: "Apply" }).click();
  await expect(chat.getByText("Theme: Dispatch Warm, saved to your themes.")).toBeVisible();
  const copy = `${draft}-2`;
  expect(themes.saves.map((s) => s.id)).toEqual([copy]);
  expect((themes.saves[0]!.file as ThemeFile).canvas).toBe(WARM_CANVAS);
  expect(themes.guards.filter((g) => g.method === "PUT")).toEqual([{ method: "PUT", id: copy, ifMatch: null, ifNoneMatch: "*" }]);
  expect(themes.picks).toEqual([{ version: 1, theme: copy, versions: { [copy]: themes.versions.get(copy) } }]);
  expect(themes.library.get(draft)?.canvas).toBe(BLUER_CANVAS);
  await expect(page.locator("link#inspan-theme")).toHaveAttribute("data-dark", copy);
  await page.getByRole("dialog", { name: "Settings" }).getByRole("button", { name: "Close", exact: true }).click();
  await expect(body(page)).toHaveCSS("background-color", rgb(WARM_CANVAS));
  expect(await csp()).toEqual([]);
});

test("discards the session's draft and ends the session, putting the board's colors back", async ({ page, isMobile }) => {
  const { themes, sessions } = await openBoard(page);
  const chat = await openThemesTab(page, isMobile);
  await send(chat, "Describe a theme change", "warmer");
  await sessions.status("ts1", "running");
  const draft = await sessions.propose("ts1", variant("Dispatch Warm", WARM_CANVAS));
  await sessions.status("ts1", "answered", "Warmed the canvas.");
  await expect(body(page)).toHaveCSS("background-color", rgb(WARM_CANVAS));

  await chat.getByRole("button", { name: "Discard" }).click();
  await expect(chat.getByText("Discarded the draft Dispatch Warm and ended the theme session.")).toBeVisible();
  expect(sessions.ends).toEqual(["ts1"]);
  expect(themes.removes).toEqual([draft]);
  expect(themes.library.has(draft)).toBe(false);
  await expect(body(page)).toHaveCSS("background-color", dispatchCanvas());
  await expect(chat.getByRole("textbox", { name: "Describe a theme change" })).toBeVisible();
  expect(themes.picks).toEqual([]);
});

test("keeps the session when T3 refuses to archive its thread, and refuses a second change while one runs", async ({ page, isMobile }) => {
  const { sessions } = await openBoard(page);
  const chat = await openThemesTab(page, isMobile);
  await send(chat, "Describe a theme change", "warmer");
  await sessions.status("ts1", "answered", "Nothing to change.");
  sessions.refuseEnd = true;
  await chat.getByRole("button", { name: "End session" }).click();
  await expect(chat.getByRole("alert")).toContainText("T3 did not archive the session's thread, so the session stays");
  await expect(changes(chat)).toHaveCount(1);

  await send(chat, "Next change", "more contrast");
  await expect(chat.getByText("One change at a time: you can send the next once the agent replies.")).toBeVisible();
  await expect(chat.getByRole("textbox", { name: "Next change" })).toBeDisabled();
});
