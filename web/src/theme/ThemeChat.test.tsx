import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState, useSyncExternalStore } from "react";
import { describe, expect, it, vi } from "vitest";
import { ApiError } from "../api/errors";
import type { StoredTheme } from "../api/generated/StoredTheme";
import type { ThemePick } from "../api/generated/ThemePick";
import type { ThemeSession } from "../api/generated/ThemeSession";
import type { TurnStatus } from "../api/generated/TurnStatus";
import type { ThemeChoice, ThemeClient, ThemeGuard, ThemeSessionClient } from "../api/themes";
import { BUILTIN_THEMES } from "./builtins";
import { MAX_SESSIONS, MAX_TURNS } from "./chat";
import { READ_GIVE_UP_MS, ThemeLibrary } from "./library";
import type { ThemePainter } from "./paint";
import type { PickTarget } from "./picker";
import { resolveTheme } from "./resolve";
import type { ThemeFile } from "./schema";
import { ThemeChat } from "./ThemeChat";

const BASE: ThemeFile = { version: 1, name: "Quay Night", appearance: "dark", canvas: "#101820", accent: "#4ea1e8" };
const WARM: ThemeFile = { ...BASE, name: "Quay Warm", canvas: "#1c1714" };
const WARMER: ThemeFile = { ...BASE, name: "Quay Warmer", canvas: "#241a12" };

const AT = "2026-12-10T10:00:00Z";

class FakeBoard {
  sessions: ThemeSession[] = [];
  files = new Map<string, ThemeFile[]>();
  themes: StoredTheme[] = [{ id: "quay-night", name: "Quay Night", updatedAt: AT, version: "v1", file: BASE }];
  pick: ThemePick | null = null;
  picks: ThemeChoice[] = [];
  saves: { id: string; file: ThemeFile; guard: ThemeGuard | undefined }[] = [];
  removes: { id: string; guard: ThemeGuard | undefined }[] = [];
  ends: string[] = [];
  sends: { id: string; request: string; revision?: number | null }[] = [];
  endError: ApiError | null = null;
  sendError: ApiError | null = null;
  private subs = new Set<() => void>();
  private clock = 0;

  subscribe = (fn: () => void) => {
    this.subs.add(fn);
    return () => this.subs.delete(fn);
  };

  snapshot = () => this.sessions;

  emit(): void {
    this.sessions = this.sessions.map((s) => ({ ...s }));
    for (const fn of this.subs) fn();
  }

  tick(): string {
    this.clock += 1;
    return `2026-12-10T10:${String(this.clock).padStart(2, "0")}:00Z`;
  }

  session(id: string): ThemeSession {
    const s = this.sessions.find((x) => x.id === id);
    if (!s) throw new ApiError("http", `no theme session "${id}"`, 404, null);
    return s;
  }

  full(id: string): ThemeSession {
    const s = this.session(id);
    const files = this.files.get(id) ?? [];
    return { ...s, revisions: s.revisions.map((r) => ({ ...r, file: files[r.n - 1]! })) };
  }

  set(id: string, patch: (s: ThemeSession) => ThemeSession): void {
    this.sessions = this.sessions.map((s) => (s.id === id ? patch(s) : s));
    this.emit();
  }

  status(id: string, status: TurnStatus, reply: string | null = null): void {
    this.set(id, (s) => ({ ...s, thread: s.thread ?? "th-1", link: s.link ?? "https://t3.example/th-1", status, turns: s.turns.map((t, i) => (i === s.turns.length - 1 ? { ...t, status, reply } : t)) }));
  }

  propose(id: string, file: ThemeFile, fresh?: string): void {
    const s = this.session(id);
    const draft = fresh ?? s.revisions.at(-1)?.theme ?? "quay-warm";
    const n = (s.revisions.at(-1)?.n ?? 0) + 1;
    this.files.set(id, [...(this.files.get(id) ?? []), file]);
    this.themes = [...this.themes.filter((t) => t.id !== draft), { id: draft, name: file.name, updatedAt: AT, version: `p${n}`, file, proposal: { thread: "th-1", basedOn: "quay-night", at: AT } }];
    this.set(id, (x) => ({ ...x, updatedAt: this.tick(), revisions: [...x.revisions, { n, turn: x.turns.length, theme: draft, name: file.name, at: AT }] }));
  }

  sessionClient(): ThemeSessionClient {
    return {
      start: vi.fn(async (body) => {
        const id = `ts${this.sessions.length + 1}`;
        const s: ThemeSession = { id, basedOn: body.basedOn ?? null, thread: null, link: null, at: AT, updatedAt: this.tick(), status: "pending", turns: [{ n: 1, text: body.request, at: AT, status: "pending", reply: null, repliedAt: null }], revisions: [] };
        this.sessions = [s, ...this.sessions];
        return s;
      }),
      get: vi.fn(async (id: string) => this.full(id)),
      send: vi.fn(async (id: string, body) => {
        this.sends.push({ id, ...body });
        if (this.sendError) throw this.sendError;
        const s = this.session(id);
        const next: ThemeSession = { ...s, updatedAt: this.tick(), status: "running", turns: [...s.turns, { n: s.turns.length + 1, text: body.request, at: AT, status: "running", reply: null, repliedAt: null }] };
        this.sessions = this.sessions.map((x) => (x.id === id ? next : x));
        return next;
      }),
      end: vi.fn(async (id: string) => {
        this.ends.push(id);
        if (this.endError) throw this.endError;
        this.sessions = this.sessions.filter((x) => x.id !== id);
        this.emit();
        return { deleted: id };
      }),
    };
  }

  themeClient(): ThemeClient {
    const known = (id: string | null | undefined) => (id && (this.themes.some((t) => t.id === id) || BUILTIN_THEMES.some((t) => t.id === id)) ? id : null);
    const active = () => ({ light: known(this.pick?.light), dark: known(this.pick?.dark) });
    return {
      list: vi.fn(async () => ({ version: 1, defaultTheme: "dispatch", maxThemes: 50, builtins: [], themes: this.themes, pick: this.pick, active: active(), rev: null, discarded: [] })),
      save: vi.fn(async (id: string, file: unknown, guard?: ThemeGuard) => {
        this.saves.push({ id, file: file as ThemeFile, guard });
        const theme = { id, name: (file as ThemeFile).name, file: file as ThemeFile, updatedAt: AT, version: `w${this.tick()}` };
        this.themes = [...this.themes.filter((t) => t.id !== id), theme];
        return { theme, active: active(), rev: null };
      }),
      remove: vi.fn(async (id: string, guard?: ThemeGuard) => {
        this.removes.push({ id, guard });
        this.themes = this.themes.filter((t) => t.id !== id);
        return { deleted: id, active: active(), rev: null };
      }),
      pick: vi.fn(async (choice: ThemeChoice) => {
        this.picks.push(choice);
        const previous = this.pick;
        if ("theme" in choice) this.pick = { light: choice.theme, dark: choice.theme };
        this.themes = this.themes.map(({ proposal: _, ...t }) => t);
        return { pick: this.pick, previous, active: active(), rev: null };
      }),
      describe: vi.fn(async () => ({})),
    };
  }
}

function painter() {
  return { preview: vi.fn(), restore: vi.fn(), hold: vi.fn(), release: vi.fn(), commit: vi.fn(async () => undefined) } satisfies ThemePainter;
}

interface HostProps {
  board: FakeBoard;
  client: ThemeSessionClient;
  library: ThemeLibrary;
  paint: ReturnType<typeof painter>;
  shown?: boolean;
  canPaint?: boolean;
  target?: PickTarget;
}

function Host({ board, client, library, paint, shown = true, canPaint = true, target = "both" }: HostProps) {
  const sessions = useSyncExternalStore(board.subscribe, board.snapshot);
  const [id, setId] = useState<string | null>(null);
  return (
    <ThemeChat
      client={client}
      library={library}
      sessions={sessions}
      sessionId={id}
      onSession={setId}
      base={() => ({ basedOn: "quay-night", file: BASE })}
      baseName="Quay Night"
      painter={paint}
      dark
      target={target}
      shown={shown}
      paint={canPaint}
    />
  );
}

async function setup(props: Partial<HostProps> = {}, board = new FakeBoard()) {
  const user = userEvent.setup();
  const client = board.sessionClient();
  const library = new ThemeLibrary(board.themeClient());
  await library.load();
  const paint = painter();
  const view = render(<Host board={board} client={client} library={library} paint={paint} {...props} />);
  return { user, board, client, library, paint, view };
}

async function start(user: ReturnType<typeof userEvent.setup>, text: string) {
  await user.type(screen.getByRole("textbox", { name: "Describe a theme change" }), text);
  await user.click(screen.getByRole("button", { name: "Send" }));
  await screen.findByRole("list", { name: "Changes in this session" });
}

async function follow(user: ReturnType<typeof userEvent.setup>, text: string) {
  await user.type(screen.getByRole("textbox", { name: "Next change" }), text);
  await user.click(screen.getByRole("button", { name: "Send" }));
}

const turns = () => within(screen.getByRole("list", { name: "Changes in this session" })).getAllByRole("listitem");
const lastPreview = (p: ReturnType<typeof painter>) => p.preview.mock.calls.at(-1)?.[0];

describe("ThemeChat", () => {
  it("starts a session from the base theme and shows it pending until T3 confirms", async () => {
    const { user, client } = await setup();
    await start(user, "warmer");
    expect(client.start).toHaveBeenCalledWith({ request: "warmer", basedOn: "quay-night", theme: BASE });
    expect(turns()[0]).toHaveTextContent("warmer");
    expect(turns()[0]).toHaveTextContent("Waiting for T3 to start the agent…");
    expect(screen.getByRole("textbox", { name: "Next change" })).toBeDisabled();
    expect(screen.getByText("You can send the next change once T3 starts the agent.")).toBeVisible();
  });

  it("shows each reply and draft as the board pushes it, and previews the latest draft live", async () => {
    const { user, board, paint } = await setup();
    await start(user, "warmer");
    act(() => board.status("ts1", "running"));
    expect(turns()[0]).toHaveTextContent("The agent is working on it…");
    expect(screen.getByRole("link", { name: "open its thread" })).toHaveAttribute("href", "https://t3.example/th-1");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed the canvas."));
    expect(turns()[0]).toHaveTextContent("Warmed the canvas.");
    expect(await screen.findByRole("button", { name: "Draft 1: Quay Warm, latest" })).toHaveAttribute("aria-pressed", "true");
    await waitFor(() => expect(lastPreview(paint)).toEqual(resolveTheme(WARM)));
    expect(screen.getByRole("group", { name: "Shown draft" })).toHaveTextContent("Shown on the board.");
  });

  it("sends a follow-up on the same session, one change at a time, and shows a 409 refusal", async () => {
    const { user, board, client } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await follow(user, "more contrast");
    expect(client.send).toHaveBeenCalledWith("ts1", { request: "more contrast" });
    expect(client.start).toHaveBeenCalledTimes(1);
    expect(turns()).toHaveLength(2);
    expect(screen.getByText("One change at a time: you can send the next once the agent replies.")).toBeVisible();
    expect(screen.getByRole("textbox", { name: "Next change" })).toBeDisabled();
    act(() => board.status("ts1", "answered", "Done."));
    board.sendError = new ApiError("http", "the agent is still working on the last change; wait for its reply", 409, null);
    await follow(user, "again");
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not send the change: the agent is still working on the last change; wait for its reply");
  });

  it("steps back to an earlier draft, previews it, and starts the next change from it", async () => {
    const { user, board, client, paint } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await follow(user, "warmer still");
    act(() => board.propose("ts1", WARMER));
    act(() => board.status("ts1", "answered", "Warmer."));
    await waitFor(() => expect(client.get).toHaveBeenCalledWith("ts1", expect.anything()));
    await waitFor(() => expect(lastPreview(paint)).toEqual(resolveTheme(WARMER)));
    await user.click(screen.getByRole("button", { name: "Draft 1: Quay Warm" }));
    await waitFor(() => expect(lastPreview(paint)).toEqual(resolveTheme(WARM)));
    expect(screen.getByRole("group", { name: "Shown draft" })).toHaveTextContent("Your next change starts from this draft.");
    await follow(user, "but bluer");
    expect(client.send).toHaveBeenLastCalledWith("ts1", { request: "but bluer", revision: 1 });
  });

  it("applies the latest draft and stops previewing it", async () => {
    const { user, board, paint } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await waitFor(() => expect(paint.preview).toHaveBeenCalled());
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await screen.findByText("Theme: Quay Warm.");
    expect(board.picks).toEqual([{ theme: "quay-warm" }]);
    expect(screen.getByRole("group", { name: "Shown draft" })).not.toHaveTextContent("Shown on the board.");
  });

  it("applies an earlier draft by saving its colors as a new theme, leaving the session's draft alone", async () => {
    const { user, board } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await follow(user, "warmer still");
    act(() => board.propose("ts1", WARMER));
    act(() => board.status("ts1", "answered", "Warmer."));
    await user.click(await screen.findByRole("button", { name: "Draft 1: Quay Warm" }));
    await waitFor(() => expect(screen.getByRole("group", { name: "Shown draft" })).toHaveTextContent("Quay Warm"));
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await screen.findByText("Theme: Quay Warm, saved to your themes.");
    expect(board.saves).toEqual([{ id: "quay-warm-2", file: WARM, guard: { create: true } }]);
    expect(board.picks).toEqual([{ theme: "quay-warm-2" }]);
    expect(board.themes.find((t) => t.id === "quay-warm")?.file).toEqual(WARMER);
  });

  it("never overwrites a theme it applied when an earlier draft is applied after it", async () => {
    const { user, board } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await follow(user, "warmer still");
    act(() => board.propose("ts1", WARMER));
    act(() => board.status("ts1", "answered", "Warmer."));
    await waitFor(() => expect(screen.getByRole("group", { name: "Shown draft" })).toHaveTextContent("Quay Warmer"));
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await screen.findByText("Theme: Quay Warmer.");
    await user.click(screen.getByRole("button", { name: "Draft 1: Quay Warm" }));
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await screen.findByText("Theme: Quay Warm, saved to your themes.");
    expect(board.saves).toEqual([{ id: "quay-warm-2", file: WARM, guard: { create: true } }]);
    expect(board.themes.find((t) => t.id === "quay-warm")?.file).toEqual(WARMER);
  });

  it("picks the copy an earlier Apply saved instead of saving the same colors again", async () => {
    const { user, board, library } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await follow(user, "warmer still");
    act(() => board.propose("ts1", WARMER));
    act(() => board.status("ts1", "answered", "Warmer."));
    await user.click(await screen.findByRole("button", { name: "Draft 1: Quay Warm" }));
    await waitFor(() => expect(screen.getByRole("group", { name: "Shown draft" })).toHaveTextContent("Quay Warm"));
    vi.mocked(library.client.pick).mockRejectedValueOnce(new ApiError("http", "the board is busy", 503, null));
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await screen.findByText(/could not switch to it: the board is busy/);
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await screen.findByText("Theme: Quay Warm.");
    expect(board.saves.map((s) => s.id)).toEqual(["quay-warm-2"]);
    expect(board.picks).toEqual([{ theme: "quay-warm-2" }]);
  });

  it("does not apply a draft over a theme picked elsewhere while its read was pending", async () => {
    const { user, board, library } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await follow(user, "warmer still");
    act(() => board.propose("ts1", WARMER));
    act(() => board.status("ts1", "answered", "Warmer."));
    await user.click(await screen.findByRole("button", { name: "Draft 1: Quay Warm" }));
    await waitFor(() => expect(screen.getByRole("group", { name: "Shown draft" })).toHaveTextContent("Quay Warm"));
    let release = () => {};
    const list = vi.mocked(library.client.list);
    const real = list.getMockImplementation()!;
    list.mockImplementationOnce(() => new Promise((resolve) => (release = () => void real().then(resolve))));
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await act(async () => {
      await library.pick({ theme: "quay-night" }, painter());
    });
    await act(async () => release());
    await screen.findByText("Did not apply Quay Warm: a newer theme choice on this page came first.");
    expect(board.saves).toEqual([]);
    expect(board.picks).toEqual([{ theme: "quay-night" }]);
  });

  it("never applies another session's pending draft that holds the same colors", async () => {
    const { user, board } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await follow(user, "warmer still");
    act(() => board.propose("ts1", WARMER));
    act(() => board.status("ts1", "answered", "Warmer."));
    board.themes = [...board.themes, { id: "other-warm", name: "Quay Warm", updatedAt: AT, version: "o1", file: WARM, proposal: { thread: "th-other", basedOn: null, at: AT } }];
    await user.click(await screen.findByRole("button", { name: "Draft 1: Quay Warm" }));
    await waitFor(() => expect(screen.getByRole("group", { name: "Shown draft" })).toHaveTextContent("Quay Warm"));
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await screen.findByText("Theme: Quay Warm, saved to your themes.");
    expect(board.picks).toEqual([{ theme: "quay-warm-2" }]);
  });

  it("reads Your themes again after an Apply the board refused", async () => {
    const { user, board, library } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await waitFor(() => expect(screen.getByRole("group", { name: "Shown draft" })).toHaveTextContent("Quay Warm"));
    await act(() => library.load());
    vi.mocked(library.client.pick).mockRejectedValueOnce(new ApiError("http", 'the theme "quay-warm" changed since it was previewed', 412, null));
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await screen.findByText(/Could not switch the theme/);
    const reads = vi.mocked(library.client.list).mock.calls.length;
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await screen.findByText("Theme: Quay Warm.");
    expect(vi.mocked(library.client.list).mock.calls.length).toBeGreaterThan(reads);
  });

  it("keeps a newer draft the agent proposed while Discard read Your themes", async () => {
    const { user, board, library } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await waitFor(() => expect(screen.getByRole("group", { name: "Shown draft" })).toHaveTextContent("Quay Warm"));
    const list = vi.mocked(library.client.list);
    const read = list.getMockImplementation()!;
    list.mockImplementationOnce(async () => {
      board.propose("ts1", WARMER);
      return read();
    });
    await user.click(screen.getByRole("button", { name: "Discard" }));
    await screen.findByText("Ended the theme session without deleting a draft, because Quay Warmer is not the draft shown here.");
    expect(board.removes).toEqual([]);
  });

  it("applies a renamed theme that holds the shown draft's colors instead of saving a copy", async () => {
    const { user, board } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await follow(user, "warmer still");
    act(() => board.propose("ts1", WARMER));
    act(() => board.status("ts1", "answered", "Warmer."));
    board.themes = [...board.themes, { id: "my-warm", name: "My Warm", updatedAt: AT, version: "m1", file: { ...WARM, name: "My Warm" } }];
    await user.click(await screen.findByRole("button", { name: "Draft 1: Quay Warm" }));
    await waitFor(() => expect(screen.getByRole("group", { name: "Shown draft" })).toHaveTextContent("Quay Warm"));
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await screen.findByText("Theme: My Warm.");
    expect(board.saves).toEqual([]);
    expect(board.picks).toEqual([{ theme: "my-warm" }]);
  });

  it("shows the draft on the board again after an Apply the board refused", async () => {
    const { user, board, library, paint } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await waitFor(() => expect(paint.preview).toHaveBeenCalled());
    vi.mocked(library.client.pick).mockRejectedValueOnce(new ApiError("http", "the board is busy", 503, null));
    const before = paint.preview.mock.calls.length;
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await screen.findByText(/Could not switch the theme/);
    await waitFor(() => expect(paint.preview.mock.calls.length).toBeGreaterThan(before));
    expect(paint.preview.mock.invocationCallOrder.at(-1)!).toBeGreaterThan(paint.release.mock.invocationCallOrder.at(-1)!);
    expect(lastPreview(paint)).toEqual(resolveTheme(WARM));
  });

  it("keeps Continue off while a new session starts", async () => {
    const board = new FakeBoard();
    board.sessions = [{ id: "tsx0", basedOn: null, thread: "th", link: null, at: AT, updatedAt: AT, status: "answered", turns: [{ n: 1, text: "ask 0", at: AT, status: "answered", reply: null, repliedAt: null }], revisions: [] }];
    const { user, client } = await setup({}, board);
    let launch: (s: ThemeSession) => void = () => {};
    vi.mocked(client.start).mockImplementationOnce(() => new Promise((resolve) => (launch = resolve)));
    await user.type(screen.getByRole("textbox", { name: "Describe a theme change" }), "warmer");
    await user.click(screen.getByRole("button", { name: "Send" }));
    expect(screen.getByRole("button", { name: "Continue ask 0" })).toBeDisabled();
    const s: ThemeSession = { ...board.sessions[0]!, id: "ts9", turns: [{ n: 1, text: "warmer", at: AT, status: "pending", reply: null, repliedAt: null }] };
    board.sessions = [s, ...board.sessions];
    await act(async () => launch(s));
    expect(turns()[0]).toHaveTextContent("warmer");
  });

  it("sends a change up to the board's character limit, counted as the board counts it", async () => {
    const { user, client } = await setup();
    const box = screen.getByRole("textbox", { name: "Describe a theme change" });
    await user.click(box);
    await user.paste("a".repeat(2001));
    await user.click(screen.getByRole("button", { name: "Send" }));
    expect(screen.getByRole("alert")).toHaveTextContent("A change can be at most 2000 characters.");
    expect(client.start).not.toHaveBeenCalled();
    await user.clear(box);
    await user.paste(`\uFEFF${"a".repeat(2000)}`);
    await user.click(screen.getByRole("button", { name: "Send" }));
    expect(client.start).not.toHaveBeenCalled();
    await user.clear(box);
    await user.paste("\u{1F525}".repeat(1500));
    await user.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(client.start).toHaveBeenCalledWith(expect.objectContaining({ request: "\u{1F525}".repeat(1500) })));
  });

  it("keeps a draft the agent proposed again with the same colors while Discard read Your themes", async () => {
    const { user, board, library } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await waitFor(() => expect(screen.getByRole("group", { name: "Shown draft" })).toHaveTextContent("Quay Warm"));
    const list = vi.mocked(library.client.list);
    const read = list.getMockImplementation()!;
    list.mockImplementationOnce(async () => {
      board.propose("ts1", WARM);
      return read();
    });
    await user.click(screen.getByRole("button", { name: "Discard" }));
    await screen.findByText("Ended the theme session without deleting a draft, because Quay Warm is not the draft shown here.");
    expect(board.removes).toEqual([]);
  });

  it("names the new draft it kept when the agent proposed one under a fresh id during Discard", async () => {
    const { user, board, library } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await waitFor(() => expect(screen.getByRole("group", { name: "Shown draft" })).toHaveTextContent("Quay Warm"));
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await screen.findByText("Theme: Quay Warm.");
    const list = vi.mocked(library.client.list);
    const read = list.getMockImplementation()!;
    list.mockImplementationOnce(async () => {
      board.propose("ts1", WARMER, "quay-warmer");
      return read();
    });
    await user.click(screen.getByRole("button", { name: "Discard" }));
    await screen.findByText("Ended the theme session without deleting a draft, because Quay Warmer is not the draft shown here.");
    expect(board.removes).toEqual([]);
  });

  it("stops previewing a draft the board picked even when its stylesheet failed to load", async () => {
    const { user, board, paint } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await waitFor(() => expect(paint.preview).toHaveBeenCalled());
    paint.commit.mockRejectedValueOnce(new Error("the stylesheet did not load"));
    const before = paint.preview.mock.calls.length;
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await screen.findByText(/Theme Quay Warm is saved, but the stylesheet did not load/);
    expect(board.picks).toEqual([{ theme: "quay-warm" }]);
    expect(paint.preview.mock.calls.length).toBe(before);
  });

  it("treats the same colors spelled another way as the same theme", async () => {
    const { user, board } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await follow(user, "warmer still");
    act(() => board.propose("ts1", WARMER));
    act(() => board.status("ts1", "answered", "Warmer."));
    board.themes = [...board.themes, { id: "my-warm", name: "My Warm", updatedAt: AT, version: "m1", file: { ...WARM, name: "My Warm", canvas: "rgb(28, 23, 20)" } }];
    await user.click(await screen.findByRole("button", { name: "Draft 1: Quay Warm" }));
    await waitFor(() => expect(screen.getByRole("group", { name: "Shown draft" })).toHaveTextContent("Quay Warm"));
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await screen.findByText("Theme: My Warm.");
    expect(board.saves).toEqual([]);
  });

  it("never picks a newer draft whose colors differ from the shown one only by a fraction", async () => {
    const { user, board } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", { ...WARM, colors: { flash: "rgb(20.51, 23, 20)" } }));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await follow(user, "a touch warmer");
    act(() => board.propose("ts1", { ...WARM, colors: { flash: "rgb(21.49, 23, 20)" } }));
    act(() => board.status("ts1", "answered", "Warmer."));
    await user.click(await screen.findByRole("button", { name: "Draft 1: Quay Warm" }));
    await waitFor(() => expect(screen.getByRole("group", { name: "Shown draft" })).toHaveTextContent("Quay Warm"));
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await screen.findByText("Theme: Quay Warm, saved to your themes.");
    expect(board.picks).toEqual([{ theme: "quay-warm-2" }]);
  });

  it("names a draft the agent proposed under a fresh id while the session was ending", async () => {
    const { user, board, client } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await waitFor(() => expect(screen.getByRole("group", { name: "Shown draft" })).toHaveTextContent("Quay Warm"));
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await screen.findByText("Theme: Quay Warm.");
    const end = vi.mocked(client.end);
    const ending = end.getMockImplementation()!;
    end.mockImplementationOnce(async (id) => {
      board.propose("ts1", WARMER, "quay-warmer");
      return ending(id);
    });
    await user.click(screen.getByRole("button", { name: "Discard" }));
    await screen.findByText("Ended the theme session without deleting a draft, because its newest draft, Quay Warm, was no longer an unapplied draft of this session. The agent proposed Quay Warmer while the session was ending, so it stays in Your themes.");
    expect(board.removes).toEqual([]);
  });

  it("gives up on a session read that never answers and leaves the controls usable", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const { user, board, client } = await setup();
      await start(user, "warmer");
      act(() => board.propose("ts1", WARM));
      act(() => board.status("ts1", "answered", "Warmed it."));
      await waitFor(() => expect(screen.getByRole("group", { name: "Shown draft" })).toHaveTextContent("Quay Warm"));
      vi.mocked(client.get).mockImplementationOnce((_id, opts) => new Promise((_ok, fail) => opts?.signal?.addEventListener("abort", () => fail(opts.signal!.reason))));
      await user.click(screen.getByRole("button", { name: "Discard" }));
      await act(async () => {
        await vi.advanceTimersByTimeAsync(READ_GIVE_UP_MS);
      });
      await screen.findByText(/Could not read the session, so nothing was discarded/);
      expect(screen.getByRole("button", { name: "Discard" })).toBeEnabled();
      expect(board.ends).toEqual([]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("applies an older draft as a copy when the session's row holds a newer draft that looks the same", async () => {
    const { user, board } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", { ...WARM, colors: { flash: "rgb(28 23 20 / 0.5)" } }));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await follow(user, "a hair more");
    act(() => board.propose("ts1", { ...WARM, colors: { flash: "rgb(28 23 20 / 0.5000004)" } }));
    act(() => board.status("ts1", "answered", "Done."));
    await user.click(await screen.findByRole("button", { name: "Draft 1: Quay Warm" }));
    await waitFor(() => expect(screen.getByRole("group", { name: "Shown draft" })).toHaveTextContent("Quay Warm"));
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await screen.findByText("Theme: Quay Warm, saved to your themes.");
    expect(board.picks).toEqual([{ theme: "quay-warm-2" }]);
  });

  it("names a draft proposed while the session was ending even when the delete was refused", async () => {
    const { user, board, client, library } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await waitFor(() => expect(screen.getByRole("group", { name: "Shown draft" })).toHaveTextContent("Quay Warm"));
    const end = vi.mocked(client.end);
    const ending = end.getMockImplementation()!;
    end.mockImplementationOnce(async (id) => {
      board.propose("ts1", WARMER, "quay-warmer");
      return ending(id);
    });
    vi.mocked(library.client.remove).mockRejectedValueOnce(new ApiError("http", 'the theme "quay-warm" changed since it was read', 412, null));
    await user.click(screen.getByRole("button", { name: "Discard" }));
    await screen.findByText("Ended the theme session without deleting a draft, because Quay Warm changed after Discard read it. The agent proposed Quay Warmer while the session was ending, so it stays in Your themes.");
  });

  it("never reports an older draft of the session as one proposed while it was ending", async () => {
    const { user, board } = await setup();
    board.themes = [...board.themes, { id: "quay-early", name: "Quay Early", updatedAt: AT, version: "e1", file: WARMER, proposal: { thread: "th-1", basedOn: null, at: AT } }];
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await waitFor(() => expect(screen.getByRole("group", { name: "Shown draft" })).toHaveTextContent("Quay Warm"));
    await user.click(screen.getByRole("button", { name: "Discard" }));
    await screen.findByText("Discarded the draft Quay Warm and ended the theme session.");
  });

  it("says only what it knows when it could not check Your themes after ending", async () => {
    const { user, board, library } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    board.themes = board.themes.map((t) => (t.id === "quay-warm" ? { ...t, version: "other", proposal: { thread: "th-other", basedOn: null, at: AT } } : t));
    const list = vi.mocked(library.client.list);
    const read = list.getMockImplementation()!;
    list.mockImplementationOnce(read).mockRejectedValueOnce(new ApiError("http", "the board is busy", 503, null));
    await user.click(screen.getByRole("button", { name: "Discard" }));
    await screen.findByText("Ended the theme session without deleting a draft, because its newest draft, Quay Warm, was no longer an unapplied draft of this session.");
  });

  it("names the session's own draft when the agent replaced it in place while the session was ending", async () => {
    const { user, board, client, library } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await waitFor(() => expect(screen.getByRole("group", { name: "Shown draft" })).toHaveTextContent("Quay Warm"));
    const end = vi.mocked(client.end);
    const ending = end.getMockImplementation()!;
    end.mockImplementationOnce(async (id) => {
      board.propose("ts1", WARMER);
      return ending(id);
    });
    vi.mocked(library.client.remove).mockRejectedValueOnce(new ApiError("http", 'the theme "quay-warm" changed since it was read', 412, null));
    await user.click(screen.getByRole("button", { name: "Discard" }));
    await screen.findByText("Ended the theme session without deleting a draft, because Quay Warm changed after Discard read it. The agent proposed Quay Warmer while the session was ending, so it stays in Your themes.");
  });

  it("names a draft the agent proposed under the deleted draft's id after Discard deleted it", async () => {
    const { user, board, library } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await waitFor(() => expect(screen.getByRole("group", { name: "Shown draft" })).toHaveTextContent("Quay Warm"));
    const remove = vi.mocked(library.client.remove);
    const removing = remove.getMockImplementation()!;
    remove.mockImplementationOnce(async (id, guard, opts) => {
      const out = await removing(id, guard, opts);
      board.themes = [...board.themes, { id: "quay-warm", name: "Quay Warmer", updatedAt: AT, version: "p9", file: WARMER, proposal: { thread: "th-1", basedOn: null, at: AT } }];
      return out;
    });
    await user.click(screen.getByRole("button", { name: "Discard" }));
    await screen.findByText("Discarded the draft Quay Warm and ended the theme session. The agent proposed Quay Warmer while the session was ending, so it stays in Your themes.");
  });

  it("reports a delete whose answer was lost by what Your themes show afterwards", async () => {
    const { user, board, library } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await waitFor(() => expect(screen.getByRole("group", { name: "Shown draft" })).toHaveTextContent("Quay Warm"));
    vi.mocked(library.client.remove).mockImplementationOnce(async () => {
      board.themes = board.themes.filter((t) => t.id !== "quay-warm");
      throw new ApiError("network", "the connection dropped", 0, null);
    });
    await user.click(screen.getByRole("button", { name: "Discard" }));
    await screen.findByText("Ended the theme session. Quay Warm is no longer in Your themes, though Discard got no answer to its delete: the connection dropped.");
  });

  it("never claims a delete either way with no answer when another version holds the id", async () => {
    const { user, board, library } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await waitFor(() => expect(screen.getByRole("group", { name: "Shown draft" })).toHaveTextContent("Quay Warm"));
    vi.mocked(library.client.remove).mockImplementationOnce(async () => {
      board.themes = board.themes.map(({ proposal: _, ...t }) => (t.id === "quay-warm" ? { ...t, version: "w9" } : t));
      throw new ApiError("network", "the connection dropped", 0, null);
    });
    await user.click(screen.getByRole("button", { name: "Discard" }));
    await screen.findByText("Ended the theme session. Discard got no answer to its delete, and Your themes now hold another version of Quay Warm: the connection dropped.");
  });

  it("names a late draft when the delete got no answer and the shown draft is gone", async () => {
    const { user, board, library, client } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await waitFor(() => expect(screen.getByRole("group", { name: "Shown draft" })).toHaveTextContent("Quay Warm"));
    const end = vi.mocked(client.end);
    const ending = end.getMockImplementation()!;
    end.mockImplementationOnce(async (id) => {
      board.themes = [...board.themes, { id: "quay-warmer", name: "Quay Warmer", updatedAt: AT, version: "q1", file: WARMER, proposal: { thread: "th-1", basedOn: null, at: AT } }];
      return ending(id);
    });
    vi.mocked(library.client.remove).mockImplementationOnce(async () => {
      board.themes = board.themes.filter((t) => t.id !== "quay-warm");
      throw new ApiError("network", "the connection dropped", 0, null);
    });
    await user.click(screen.getByRole("button", { name: "Discard" }));
    await screen.findByText("Ended the theme session. Quay Warm is no longer in Your themes, though Discard got no answer to its delete: the connection dropped. The agent proposed Quay Warmer while the session was ending, so it stays in Your themes.");
  });

  it("says it could not confirm a delete when neither the answer nor a later read came back", async () => {
    const { user, board, library } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await waitFor(() => expect(screen.getByRole("group", { name: "Shown draft" })).toHaveTextContent("Quay Warm"));
    vi.mocked(library.client.remove).mockRejectedValueOnce(new ApiError("network", "the connection dropped", 0, null));
    const list = vi.mocked(library.client.list);
    const read = list.getMockImplementation()!;
    list.mockImplementationOnce(read).mockRejectedValueOnce(new ApiError("http", "the board is busy", 503, null));
    await user.click(screen.getByRole("button", { name: "Discard" }));
    await screen.findByText(/^Ended the theme session, but Discard could not confirm whether Quay Warm was deleted/);
  });

  it("keeps a draft that changed while the session was ending, and says so", async () => {
    const { user, board, library } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await waitFor(() => expect(screen.getByRole("group", { name: "Shown draft" })).toHaveTextContent("Quay Warm"));
    vi.mocked(library.client.remove).mockRejectedValueOnce(new ApiError("http", 'the theme "quay-warm" changed since it was read', 412, null));
    await user.click(screen.getByRole("button", { name: "Discard" }));
    await screen.findByText("Ended the theme session without deleting a draft, because Quay Warm changed after Discard read it.");
  });

  it("drops the load error once the drafts' colors arrive another way", async () => {
    const { user, board, client } = await setup();
    vi.mocked(client.get).mockRejectedValueOnce(new ApiError("network", "The board could not reach inspan.", 0, null));
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    await screen.findByRole("alert");
    vi.mocked(client.send).mockImplementationOnce(async (id) => {
      const s = board.session(id);
      const next = { ...board.full(id), updatedAt: board.tick(), status: "running" as const, turns: [...s.turns, { n: s.turns.length + 1, text: "more", at: AT, status: "running" as const, reply: null, repliedAt: null }] };
      board.sessions = board.sessions.map((x) => (x.id === id ? { ...next, revisions: s.revisions } : x));
      return next;
    });
    act(() => board.status("ts1", "answered", "Warmed it."));
    await follow(user, "more");
    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  });

  it("discards the draft and ends the session", async () => {
    const { user, board, client } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await user.click(screen.getByRole("button", { name: "Discard" }));
    await screen.findByText("Discarded the draft Quay Warm and ended the theme session.");
    expect(client.end).toHaveBeenCalledWith("ts1");
    expect(board.removes).toEqual([{ id: "quay-warm", guard: { version: "p1" } }]);
    expect(screen.getByRole("textbox", { name: "Describe a theme change" })).toBeVisible();
  });

  it("keeps the session when T3 refuses to archive its thread", async () => {
    const { user, board } = await setup();
    await start(user, "warmer");
    act(() => board.status("ts1", "answered", "Done."));
    board.endError = new ApiError("http", "archiving the session's thread failed, so the session stays: T3 said no", 400, null);
    await user.click(screen.getByRole("button", { name: "End session" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("T3 did not archive the session's thread, so the session stays");
    expect(screen.getByRole("list", { name: "Changes in this session" })).toBeVisible();
    expect(board.removes).toEqual([]);
  });

  it("stops taking changes at the turn cap and says older drafts were dropped", async () => {
    const board = new FakeBoard();
    const { user } = await setup({}, board);
    await start(user, "warmer");
    act(() =>
      board.set("ts1", (s) => ({
        ...s,
        thread: "th-1",
        status: "answered",
        turns: Array.from({ length: MAX_TURNS }, (_, i) => ({ n: i + 1, text: `change ${i + 1}`, at: AT, status: "answered" as const, reply: "ok", repliedAt: AT })),
        revisions: Array.from({ length: 12 }, (_, i) => ({ n: i + 9, turn: i + 9, theme: "quay-warm", name: `Warm ${i + 9}`, at: AT })),
      })),
    );
    expect(screen.getByText(`This session has had ${MAX_TURNS} changes, the most it takes. Start a new session to go on.`)).toBeVisible();
    expect(screen.getByRole("textbox", { name: "Next change" })).toBeDisabled();
    expect(screen.getByText("Drafts before draft 9 are gone: a session keeps its last 12.")).toBeVisible();
  });

  it("says when the board dropped the session, and warns before a ninth", async () => {
    const board = new FakeBoard();
    const { user } = await setup({}, board);
    await start(user, "warmer");
    act(() => board.status("ts1", "answered", "Done."));
    act(() => {
      board.sessions = [];
      board.emit();
    });
    expect(screen.getByRole("alert")).toHaveTextContent(`dropped because the board keeps ${MAX_SESSIONS} sessions`);
    act(() => {
      board.sessions = Array.from({ length: MAX_SESSIONS }, (_, i) => ({ id: `tsx${i}`, basedOn: null, thread: "th", link: null, at: AT, updatedAt: AT, status: "answered" as const, turns: [{ n: 1, text: `ask ${i}`, at: AT, status: "answered" as const, reply: null, repliedAt: null }], revisions: [] }));
      board.emit();
    });
    await user.click(screen.getByRole("button", { name: "Start a new session" }));
    expect(screen.getByText(`The board keeps ${MAX_SESSIONS} theme sessions. Starting another ends the oldest one with no change running.`)).toBeVisible();
    await user.click(screen.getByRole("button", { name: "Continue ask 3" }));
    expect(turns()[0]).toHaveTextContent("ask 3");
  });

  it("never discards a draft another thread now holds under the session's draft id", async () => {
    const { user, board, client } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    board.themes = board.themes.map((t) => (t.id === "quay-warm" ? { ...t, version: "other", proposal: { thread: "th-other", basedOn: null, at: AT } } : t));
    await user.click(screen.getByRole("button", { name: "Discard" }));
    await screen.findByText("Ended the theme session without deleting a draft, because its newest draft, Quay Warm, was no longer an unapplied draft of this session.");
    expect(client.end).toHaveBeenCalledWith("ts1");
    expect(board.removes).toEqual([]);
  });

  it("reads Your themes before discarding, so a draft the library has not loaded yet is still deleted", async () => {
    const { user, board } = await setup();
    await start(user, "warmer");
    act(() => board.status("ts1", "running"));
    const file = WARM;
    board.files.set("ts1", [file]);
    board.themes = [...board.themes, { id: "quay-warm", name: "Quay Warm", updatedAt: AT, version: "p1", file, proposal: { thread: "th-1", basedOn: "quay-night", at: AT } }];
    act(() => board.set("ts1", (s) => ({ ...s, status: "answered", revisions: [{ n: 1, turn: 1, theme: "quay-warm", name: "Quay Warm", at: AT }] })));
    await user.click(await screen.findByRole("button", { name: "Discard" }));
    await screen.findByText("Discarded the draft Quay Warm and ended the theme session.");
    expect(board.removes).toEqual([{ id: "quay-warm", guard: { version: "p1" } }]);
  });

  it("saves the shown draft as a new theme when the session's draft id now holds other colors that are no longer its draft", async () => {
    const { user, board, library } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.status("ts1", "answered", "Warmed it."));
    await waitFor(() => expect(screen.getByRole("group", { name: "Shown draft" })).toHaveTextContent("Quay Warm"));
    board.themes = board.themes.map((t) => (t.id === "quay-warm" ? { id: t.id, name: "Hand edit", updatedAt: AT, version: "e1", file: { ...BASE, name: "Hand edit", canvas: "#202020" } } : t));
    await act(() => library.load());
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await screen.findByText("Theme: Quay Warm, saved to your themes.");
    expect(board.saves).toEqual([{ id: "quay-warm-2", file: WARM, guard: { create: true } }]);
    expect(board.themes.find((t) => t.id === "quay-warm")?.name).toBe("Hand edit");
  });

  it("retries loading the drafts after a failed read", async () => {
    const { user, board, client } = await setup();
    vi.mocked(client.get).mockRejectedValueOnce(new ApiError("network", "The board could not reach inspan.", 0, null));
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not load the session's drafts: The board could not reach inspan.");
    await user.click(screen.getByRole("button", { name: "Retry" }));
    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
    expect(client.get).toHaveBeenCalledTimes(2);
  });

  it("takes no changes when T3 never started the agent, and New session starts afresh", async () => {
    const { user, board, client } = await setup();
    await start(user, "warmer");
    act(() => board.set("ts1", (s) => ({ ...s, status: "failed", turns: s.turns.map((t) => ({ ...t, status: "failed" as const })) })));
    expect(screen.getByText("T3 never started this session's agent, so it takes no changes. Start a new session.")).toBeVisible();
    expect(screen.getByRole("textbox", { name: "Next change" })).toBeDisabled();
    await user.click(screen.getByRole("button", { name: "New session" }));
    await start(user, "cooler");
    expect(client.start).toHaveBeenCalledTimes(2);
    expect(client.end).not.toHaveBeenCalled();
  });

  it("holds the next change when the draft it starts from is dropped", async () => {
    const { user, board, client } = await setup();
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    act(() => board.propose("ts1", WARMER));
    act(() => board.status("ts1", "answered", "Two drafts."));
    await user.click(screen.getByRole("button", { name: "Draft 1: Quay Warm" }));
    act(() => board.set("ts1", (s) => ({ ...s, revisions: s.revisions.slice(1) })));
    expect(screen.getByText("Draft 1 is gone: a session keeps its last 12. Pick a draft to start the next change from.")).toBeVisible();
    expect(screen.getByRole("textbox", { name: "Next change" })).toBeDisabled();
    expect(client.send).not.toHaveBeenCalled();
  });

  it("paints nothing while Settings is closed or the editor owns the preview", async () => {
    const board = new FakeBoard();
    const { user, paint, view, client, library } = await setup({}, board);
    await start(user, "warmer");
    act(() => board.propose("ts1", WARM));
    await waitFor(() => expect(paint.preview).toHaveBeenCalled());
    paint.preview.mockClear();
    view.rerender(<Host board={board} client={client} library={library} paint={paint} shown={false} />);
    expect(paint.restore).toHaveBeenCalled();
    act(() => board.propose("ts1", WARMER));
    view.rerender(<Host board={board} client={client} library={library} paint={paint} canPaint={false} />);
    expect(paint.preview).not.toHaveBeenCalled();
  });
});
