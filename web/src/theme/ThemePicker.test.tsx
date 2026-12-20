import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { singleKey } from "../shell/keys";
import { ApiError } from "../api/errors";
import type { BoardThemes } from "../api/generated/BoardThemes";
import type { StoredTheme } from "../api/generated/StoredTheme";
import type { ThemePick } from "../api/generated/ThemePick";
import type { ThemeDescribeBody } from "../api/generated/ThemeDescribeBody";
import type { ThemeChoice, ThemeClient, ThemeGuard, ThemeVersions } from "../api/themes";
import type { Ask } from "../panes/activity";
import type { ThemePainter } from "./paint";
import type { Prefs, PrefsPatch } from "./prefs";
import { BUILTIN_THEMES, builtinTheme } from "./builtins";
import { checkDraft, setSeed } from "./editor";
import { WRITE_STALL_MS } from "./ThemeEditor";
import { ThemePicker, TOAST_MS } from "./ThemePicker";

const PREFS: Prefs = { theme: "dark", density: "comfortable", skin: "dispatch", layout: null, labels: false };

const NIGHT = {
  id: "quay-night",
  name: "Quay Night",
  updatedAt: "2026-12-01T00:00:00Z",
  version: "v1",
  file: { version: 1, name: "Quay Night", appearance: "dark" as const, canvas: "#101820", accent: "#4ea1e8" },
};

function fakeThemes(start: ThemePick | null, server: ThemePick | null = start) {
  let pick = server;
  let library: StoredTheme[] = [NIGHT];
  let hidden: StoredTheme[] = [];
  const known = (id: string | null | undefined) => (id && (library.some((t) => t.id === id) || BUILTIN_THEMES.some((t) => t.id === id)) ? id : null);
  const active = () => ({ light: known(pick?.light), dark: known(pick?.dark) });
  const picks: ThemeChoice[] = [];
  const versions: (ThemeVersions | undefined)[] = [];
  const asks: ThemeDescribeBody[] = [];
  const saves: { id: string; file: unknown }[] = [];
  const removes: string[] = [];
  const guards: { op: "save" | "remove"; id: string; guard: ThemeGuard | undefined; only?: { draft: true } }[] = [];
  const list = vi.fn(
    async (): Promise<BoardThemes> => ({
      version: 1,
      defaultTheme: "dispatch",
      maxThemes: 50,
      builtins: [],
      themes: library,
      pick,
      active: active(),
      rev: pick ? "r0" : null,
      discarded: hidden.map((t) => t.id),
    }),
  );
  const client: ThemeClient = {
    list,
    save: vi.fn(async (id: string, file: unknown, guard?: ThemeGuard) => {
      guards.push({ op: "save", id, guard });
      if (guard && "create" in guard && [...library, ...hidden].some((t) => t.id === id)) throw new ApiError("http", `a theme "${id}" already exists; reload the themes and try again`, 412, null);
      saves.push({ id, file });
      const f = file as StoredTheme["file"];
      const theme = { id, name: f.name, file: f, updatedAt: "2026-12-09T00:00:00Z", version: `v${saves.length + 1}` };
      library = [...library.filter((t) => t.id !== id), theme];
      return { theme, active: active(), rev: pick ? `s${saves.length}` : null };
    }),
    remove: vi.fn(async (id: string, guard?: ThemeGuard, only?: { draft: true }) => {
      guards.push({ op: "remove", id, guard, ...(only ? { only } : {}) });
      removes.push(id);
      if (pick?.light === id || pick?.dark === id) throw new ApiError("http", `"${id}" is the board's picked theme; pick another theme before deleting it`, 400, null);
      library = library.filter((t) => t.id !== id);
      return { deleted: id, active: active(), rev: pick ? "r0" : null };
    }),
    pick: vi.fn(async (choice: ThemeChoice, seen?: ThemeVersions) => {
      for (const [id, v] of Object.entries(seen ?? {})) {
        if (library.find((t) => t.id === id)?.version !== v) throw new ApiError("http", `the theme "${id}" changed since it was previewed; reload the themes and try again`, 412, null);
      }
      const named = Object.values(choice).filter((id): id is string => typeof id === "string");
      for (const id of Object.keys(seen ?? {})) {
        if (!named.includes(id)) throw new ApiError("http", `versions names "${id}", which the pick does not`, 400, null);
      }
      picks.push(choice);
      versions.push(seen);
      const previous = pick;
      const next = "theme" in choice ? { light: choice.theme, dark: choice.theme } : { light: pick?.light ?? null, dark: pick?.dark ?? null, ...choice };
      pick = next.light === null && next.dark === null ? null : next;
      const previousVersions = Object.fromEntries(
        [previous?.light, previous?.dark].flatMap((id) => {
          const v = library.find((t) => t.id === id)?.version;
          return id && v ? [[id, v]] : [];
        }),
      );
      return { pick, previous, ...(Object.keys(previousVersions).length ? { previousVersions } : {}), active: { light: pick?.light ?? null, dark: pick?.dark ?? null }, rev: pick ? `r${picks.length}` : null };
    }),
    describe: vi.fn(async (body: ThemeDescribeBody) => {
      asks.push(body);
      return { id: `q${asks.length}`, thread: "th-ask", link: "https://app.t3.codes/threads/p/th-ask", at: "2026-12-10T10:00:00Z" };
    }),
  };
  const add = (theme: StoredTheme) => {
    library = [...library, theme];
  };
  const discard = (theme: StoredTheme) => {
    hidden = [...hidden, theme];
  };
  return { client, picks, versions, asks, list, saves, removes, guards, add, discard };
}

function fakePainter() {
  const log: string[] = [];
  const painter: ThemePainter = {
    preview: (theme, dark) => log.push(`preview ${theme[dark ? "dark" : "light"].canvas}`),
    restore: () => log.push("restore"),
    hold: (theme, dark) => log.push(theme ? `hold ${theme[dark ? "dark" : "light"].canvas}` : "hold"),
    release: () => log.push("release"),
    commit: async (rev, active) => {
      log.push(`commit ${rev} ${active.light}/${active.dark}`);
    },
  };
  return { painter, log };
}

function Harness({ themes, painter, start = PREFS, onImport, asks, focusDescribe }: { themes: ThemeClient; painter: ThemePainter; start?: Prefs; onImport?: (from: HTMLElement | null) => void; asks?: readonly Ask[]; focusDescribe?: boolean }) {
  const [open, setOpen] = useState(false);
  const [prefs, setPrefs] = useState(start);
  const [shown, setShown] = useState(true);
  return (
    <>
      {shown ? (
        <ThemePicker
          themes={themes}
          asks={asks}
          prefs={prefs}
          setPrefs={(patch: PrefsPatch) => setPrefs((p) => ({ ...p, ...patch }))}
          open={open}
          onOpenChange={setOpen}
          focusDescribe={focusDescribe}
          onImport={onImport}
          painter={painter}
        />
      ) : null}
      <span data-testid="mode">{prefs.theme}</span>
      <button type="button">Elsewhere</button>
      <button type="button" onClick={() => setOpen(false)}>
        Force close
      </button>
      <button type="button" onClick={() => setShown(false)}>
        Sign out
      </button>
    </>
  );
}

function painted(active: { light?: string | null; dark?: string | null }, rev = "r0") {
  const link = document.createElement("link");
  link.rel = "stylesheet";
  link.id = "inspan-theme";
  link.href = `/api/board/theme.css?rev=${rev}`;
  if (active.light) link.dataset.light = active.light;
  if (active.dark) link.dataset.dark = active.dark;
  document.head.append(link);
}

afterEach(() => {
  for (const el of document.head.querySelectorAll("link#inspan-theme")) el.remove();
});

function setup(start: ThemePick | null = null, server: ThemePick | null = start) {
  const user = userEvent.setup();
  if (start) painted(start);
  const themes = fakeThemes(start, server);
  const paint = fakePainter();
  render(<Harness themes={themes.client} painter={paint.painter} />);
  return { user, ...themes, ...paint, button: screen.getByRole("button", { name: "Themes" }) };
}

const lastPreview = (log: string[]) => log.filter((l) => l.startsWith("preview") || l === "restore").at(-1);
const canvas = (id: string, mode: "dark" | "light" = "dark") => BUILTIN_THEMES.find((t) => t.id === id)!.theme[mode].canvas;

describe("ThemePicker", () => {
  it("hands the opener and selected mode to the import flow", async () => {
    const user = userEvent.setup();
    const onImport = vi.fn();
    const themes = fakeThemes(null);
    render(<Harness themes={themes.client} painter={fakePainter().painter} onImport={onImport} />);
    const button = screen.getByRole("button", { name: "Themes" });
    await user.click(button);
    await user.click(within(screen.getByRole("group", { name: "Theme for" })).getByRole("radio", { name: "Dark" }));
    await user.click(within(screen.getByRole("dialog", { name: "Themes" })).getByRole("button", { name: "Import a theme…" }));
    expect(screen.queryByRole("dialog", { name: "Themes" })).toBeNull();
    expect(onImport).toHaveBeenCalledWith(button, "dark");
  });

  it("keeps one footer row as the pointer crosses short, long and pack themes", async () => {
    const user = userEvent.setup();
    const themes = fakeThemes(null);
    const stored = (id: string, name: string, canvas: string, source?: StoredTheme["file"]["source"]): StoredTheme => ({
      id,
      name,
      updatedAt: "2026-12-01T00:00:00Z",
      version: "v1",
      file: { version: 1, name, appearance: "dark", canvas, accent: "#89b4fa", ...(source ? { source } : {}) },
    });
    const palette = (palette: string) => ({ kind: "openvsx" as const, label: "Catppuccin for VSCode", pack: { extension: "catppuccin.catppuccin-vsc", version: "3.17.0", palette } });
    themes.add(stored("catppuccin-mocha", "Catppuccin Mocha", "#1e1e2e"));
    themes.add(stored("catppuccin-mocha-livelier", "Catppuccin Mocha, livelier accents", "#1e1e2f"));
    themes.add(stored("catppuccin-latte", "Catppuccin Latte", "#eff1f5", palette("Catppuccin Latte")));
    themes.add(stored("catppuccin-frappe", "Catppuccin Frappé", "#303446", palette("Catppuccin Frappé")));
    render(<Harness themes={themes.client} painter={fakePainter().painter} onImport={vi.fn()} />);
    await user.click(screen.getByRole("button", { name: "Themes" }));
    const dialog = screen.getByRole("dialog", { name: "Themes" });
    const foot = dialog.querySelector(".tp-foot")!;
    const pack = await within(dialog).findByRole("option", { name: /Catppuccin Latte/ });
    const visits = [
      [await within(dialog).findByRole("option", { name: "Catppuccin Mocha" }), "Edit Catppuccin Mocha…"],
      [await within(dialog).findByRole("option", { name: "Catppuccin Mocha, livelier accents" }), "Edit Catppuccin Mocha, livelier accents…"],
      [pack, "Edit Catppuccin Latte…"],
      [within(dialog).getByRole("option", { name: /^Fjord/ }), "Customize Fjord…"],
    ] as const;
    for (const [option, label] of visits) {
      await user.hover(option);
      const edit = within(foot as HTMLElement).getByRole("button", { name: label });
      expect(edit).toHaveClass("tp-edit");
      expect(edit).toHaveAttribute("title", label);
      expect(edit.children).toHaveLength(1);
      expect(edit.firstElementChild).toHaveClass("tp-foot-label");
      expect(edit.firstElementChild).toHaveTextContent(label);
      expect(within(foot as HTMLElement).getByRole("button", { name: "Import a theme…" })).toHaveClass("tp-import");
      expect(within(foot as HTMLElement).queryByRole("button", { name: /^Show the next palette/ }) !== null).toBe(option === pack);
      expect(dialog.querySelector(".tp-foot")).toBe(foot);
    }
  });

  it("offers no import without an import flow", async () => {
    const { user, button } = setup();
    await user.click(button);
    expect(within(screen.getByRole("dialog", { name: "Themes" })).queryByRole("button", { name: "Import a theme…" })).toBeNull();
  });

  it("opens with focus in the search box and lists Default, the built-ins and the library with previews", async () => {
    const { user, button } = setup();
    await user.click(button);
    expect(button).toHaveAttribute("aria-expanded", "true");
    const dialog = screen.getByRole("dialog", { name: "Themes" });
    expect(within(dialog).getByRole("combobox", { name: "Search themes" })).toHaveFocus();
    const list = within(dialog).getByRole("listbox", { name: "Themes" });
    await within(list).findByRole("option", { name: "Quay Night" });
    const names = within(list).getAllByRole("option").map((o) => o.textContent);
    expect(names[0]).toContain("Default");
    expect(names).toHaveLength(1 + BUILTIN_THEMES.length + 1);
    expect(within(list).getByRole("group", { name: "Built-in" })).toBeInTheDocument();
    expect(within(list).getByRole("group", { name: "Your themes" })).toBeInTheDocument();
    expect(list.querySelectorAll(".tp-wire")).toHaveLength(names.length);
    expect(within(list).getByRole("option", { name: /Default.*current/ })).toHaveAttribute("aria-selected", "true");
  });

  it("filters by name and previews the first match", async () => {
    const { user, button, log } = setup();
    await user.click(button);
    await screen.findByRole("option", { name: "Quay Night" });
    await user.keyboard("linen");
    const options = screen.getAllByRole("option");
    expect(options.map((o) => o.textContent)).toEqual(["Linen"]);
    expect(options[0]).toHaveAttribute("aria-selected", "true");
    expect(lastPreview(log)).toBe(`preview ${canvas("linen")}`);
    await user.clear(screen.getByRole("combobox"));
    await user.keyboard("zzz");
    expect(screen.queryAllByRole("option")).toEqual([]);
    expect(screen.getByText("No theme matches “zzz”.")).toBeInTheDocument();
  });

  it("previews the highlighted theme as the arrows move, and restores the page on Escape", async () => {
    const { user, button, log, picks } = setup();
    await user.click(button);
    await screen.findByRole("option", { name: "Quay Night" });
    await user.keyboard("{ArrowDown}");
    const second = BUILTIN_THEMES[0]!;
    expect(screen.getByRole("combobox")).toHaveAttribute("aria-activedescendant", screen.getByRole("option", { name: second.name }).id);
    expect(lastPreview(log)).toBe(`preview ${second.theme.dark.canvas}`);
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(button).toHaveFocus();
    expect(lastPreview(log)).toBe("restore");
    expect(picks).toEqual([]);
  });

  it("previews on hover and restores when the picker closes from a click elsewhere", async () => {
    const { user, button, log, picks } = setup();
    await user.click(button);
    await user.hover(await screen.findByRole("option", { name: "Quay Night" }));
    expect(lastPreview(log)).toBe("preview #101820");
    await user.click(screen.getByRole("button", { name: "Elsewhere" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(lastPreview(log)).toBe("restore");
    expect(picks).toEqual([]);
  });

  it("applies with Enter, paints from the new pick, and Undo restores the previous one", async () => {
    const { user, button, log, picks } = setup();
    await user.click(button);
    await screen.findByRole("option", { name: "Quay Night" });
    await user.keyboard("quay{Enter}");
    expect(picks).toEqual([{ theme: "quay-night" }]);
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(button).toHaveFocus();
    expect(log).toContain("hold #101820");
    expect(log).toContain("commit r1 quay-night/quay-night");
    const toast = await screen.findByRole("status");
    expect(toast).toHaveTextContent("Theme: Quay Night.");
    await user.click(within(toast).getByRole("button", { name: "Undo" }));
    expect(picks.at(-1)).toEqual({ theme: null });
    expect(log).toContain("commit null null/null");
    expect(await screen.findByText("Restored the previous theme.")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Undo" })).toBeNull();
  });

  it("keeps a per-mode pick whole for Undo", async () => {
    const { user, button, picks } = setup({ light: "linen", dark: "quay-night" });
    await user.click(button);
    expect(await screen.findByRole("option", { name: /Quay Night.*current/ })).toBeInTheDocument();
    await user.click(screen.getByRole("radio", { name: "Both modes" }));
    await user.click(screen.getByRole("option", { name: /^Linen/ }));
    expect(picks).toEqual([{ theme: "linen" }]);
    await user.click(await screen.findByRole("button", { name: "Undo" }));
    expect(picks.at(-1)).toEqual({ light: "linen", dark: "quay-night" });
  });

  it("reverts to the default with the Default entry", async () => {
    const { user, button, picks } = setup({ light: "linen", dark: "linen" });
    await user.click(button);
    await screen.findByRole("option", { name: "Quay Night" });
    await user.click(screen.getByRole("option", { name: /^Default/ }));
    expect(picks).toEqual([{ theme: null }]);
    expect(await screen.findByRole("status")).toHaveTextContent("Theme: Default.");
  });

  it("says so and keeps the page when the pick fails", async () => {
    const { user, button, client, log } = setup();
    vi.mocked(client.pick).mockRejectedValueOnce(new Error("store is busy"));
    await user.click(button);
    await user.click(await screen.findByRole("option", { name: "Quay Night" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not switch the theme: store is busy");
    expect(log.at(-1)).toBe("release");
  });

  it("lets the toast go after a while", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const { user, button } = setup();
      await user.click(button);
      await user.click(await screen.findByRole("option", { name: "Quay Night" }));
      await screen.findByRole("status");
      await act(async () => vi.advanceTimersByTime(TOAST_MS + 10));
      expect(screen.queryByRole("status")).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it("retries the list from its Retry button, and Enter there saves nothing", async () => {
    const { user, button, client, picks } = setup();
    vi.mocked(client.list).mockRejectedValueOnce(new Error("store is busy"));
    await user.click(button);
    const retry = await screen.findByRole("button", { name: "Retry" });
    expect(screen.getByText(/Could not load your themes: store is busy/)).toBeInTheDocument();
    retry.focus();
    await user.keyboard("{Enter}");
    expect(await screen.findByRole("option", { name: "Quay Night" })).toBeInTheDocument();
    expect(screen.getByRole("combobox")).toHaveFocus();
    expect(picks).toEqual([]);
    expect(screen.getByRole("dialog", { name: "Themes" })).toBeInTheDocument();
  });

  it("leaves Enter to the input method while it composes", async () => {
    const { user, button, picks } = setup();
    await user.click(button);
    await screen.findByRole("option", { name: "Quay Night" });
    const field = screen.getByRole("combobox");
    act(() => {
      field.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, isComposing: true }));
    });
    expect(picks).toEqual([]);
    expect(screen.getByRole("dialog", { name: "Themes" })).toBeInTheDocument();
  });

  it("takes the pick to undo from the server, not from a list answer that arrives late", async () => {
    const pair = { light: "linen", dark: "quay-night" };
    const { user, button, client, picks } = setup(null, pair);
    let late: (v: BoardThemes) => void = () => undefined;
    const fresh = vi.mocked(client.list).getMockImplementation()!;
    vi.mocked(client.list).mockImplementationOnce(() => new Promise((r) => (late = r)));
    await user.click(button);
    await user.click(screen.getByRole("option", { name: "Linen" }));
    await screen.findByRole("status");
    late({ ...(await fresh()), pick: null });
    await user.click(screen.getByRole("button", { name: "Undo" }));
    expect(picks).toEqual([{ theme: "linen" }, pair]);
  });

  it("ignores a list that answers while a pick is being saved", async () => {
    const { user, button, client } = setup();
    let saved: () => void = () => undefined;
    const put = vi.mocked(client.pick).getMockImplementation()!;
    vi.mocked(client.pick).mockImplementationOnce((choice) => new Promise((r) => (saved = () => r(put(choice)))));
    const fresh = vi.mocked(client.list).getMockImplementation()!;
    await user.click(button);
    await user.click(await screen.findByRole("option", { name: "Quay Night" }));
    let stale: (v: BoardThemes) => void = () => undefined;
    vi.mocked(client.list).mockImplementationOnce(() => new Promise((r) => (stale = r)));
    const before = await fresh();
    await user.click(button);
    await act(async () => saved());
    await screen.findByRole("status");
    await act(async () => stale(before));
    expect(await screen.findByRole("option", { name: /Quay Night.*current/ })).toBeInTheDocument();
  });

  it("keeps Undo when the new stylesheet fails to load, and after a failed Undo", async () => {
    const { user, button, client, painter } = setup({ light: "linen", dark: "linen" });
    painter.commit = async () => {
      throw new Error("the theme stylesheet did not load");
    };
    await user.click(button);
    await user.click(await screen.findByRole("option", { name: "Quay Night" }));
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Theme Quay Night is saved, but the theme stylesheet did not load. Reload the page to see it.");
    vi.mocked(client.pick).mockRejectedValueOnce(new Error("store is busy"));
    await user.click(within(alert).getByRole("button", { name: "Undo" }));
    expect(await screen.findByText("Could not restore the previous theme: store is busy")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Undo" })).toBeInTheDocument();
  });

  it("closes and restores the page when focus leaves the window", async () => {
    const { user, button, log } = setup();
    await user.click(button);
    await user.hover(await screen.findByRole("option", { name: "Quay Night" }));
    expect(lastPreview(log)).toBe("preview #101820");
    act(() => {
      window.dispatchEvent(new FocusEvent("blur"));
    });
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(lastPreview(log)).toBe("restore");
  });

  it("times out the next toast after a hovered one is dismissed without focus", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const { user, button } = setup();
      await user.click(button);
      await user.click(await screen.findByRole("option", { name: "Quay Night" }));
      const toast = await screen.findByRole("status");
      fireEvent.pointerEnter(toast);
      fireEvent.click(within(toast).getByRole("button", { name: "Dismiss this notice" }));
      expect(screen.queryByRole("status")).toBeNull();
      await user.click(button);
      await user.click(await screen.findByRole("option", { name: "Linen" }));
      await screen.findByRole("status");
      await act(async () => vi.advanceTimersByTime(TOAST_MS + 10));
      expect(screen.queryByRole("status")).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it("closes and restores the page when Tab leaves the picker", async () => {
    const { user, log } = setup();
    await user.click(screen.getByRole("button", { name: "Themes" }));
    await user.hover(await screen.findByRole("option", { name: "Quay Night" }));
    expect(lastPreview(log)).toBe("preview #101820");
    await user.tab({ shift: true });
    expect(screen.getByRole("radio", { name: "Both modes" })).toHaveFocus();
    expect(screen.getByRole("dialog", { name: "Themes" })).toBeInTheDocument();
    await user.tab();
    await user.tab();
    expect(screen.getByRole("textbox", { name: "Describe a change" })).toHaveFocus();
    await user.tab();
    expect(screen.getByRole("button", { name: "Edit Quay Night…" })).toHaveFocus();
    await user.tab();
    expect(screen.getByRole("button", { name: "Elsewhere" })).toHaveFocus();
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(lastPreview(log)).toBe("restore");
  });

  it("marks Default current for a mode whose picked theme no longer paints", async () => {
    const { user, button } = setup({ light: "linen", dark: "ghost" });
    document.querySelector<HTMLLinkElement>("link#inspan-theme")!.removeAttribute("data-dark");
    await user.click(button);
    await screen.findByRole("option", { name: "Quay Night" });
    expect(screen.getByRole("option", { name: /^Default.*current/ })).toBeInTheDocument();
  });

  it("holds the board's single-key shortcuts while it is open", async () => {
    const { user, button } = setup();
    const key = () => singleKey(new KeyboardEvent("keydown", { key: "l" }));
    expect(key()).toBe(true);
    await user.click(button);
    expect(key()).toBe(false);
    await user.keyboard("{Escape}");
    expect(key()).toBe(true);
  });

  it("switches the mode from the picker and stays open", async () => {
    const { user, button } = setup();
    await user.click(button);
    await screen.findByRole("option", { name: "Quay Night" });
    const mode = screen.getByRole("group", { name: "Mode" });
    expect(within(mode).getByRole("radio", { name: "Dark" })).toBeChecked();
    await user.click(within(mode).getByRole("radio", { name: "System" }));
    expect(screen.getByTestId("mode")).toHaveTextContent("system");
    expect(within(mode).getByRole("radio", { name: "System" })).toBeChecked();
    expect(screen.getByRole("dialog", { name: "Themes" })).toBeInTheDocument();
    await user.keyboard("{ArrowRight}");
    expect(screen.getByTestId("mode")).toHaveTextContent("light");
  });

  it("marks the current theme of each mode and starts on both modes when they differ", async () => {
    const { user, button } = setup({ light: "linen", dark: "quay-night" });
    await user.click(button);
    expect(await screen.findByRole("option", { name: "Linen, current for light mode" })).toBeInTheDocument();
    expect(screen.getByRole("option", { name: "Quay Night, current for dark mode" })).toHaveAttribute("aria-selected", "true");
    expect(within(screen.getByRole("group", { name: "Theme for" })).getByRole("radio", { name: "Both modes" })).toBeChecked();
  });

  it("shows the new mode's own theme at once when the Mode changes", async () => {
    const { user, button, log } = setup({ light: "linen", dark: "quay-night" });
    await user.click(button);
    await screen.findByRole("option", { name: /^Quay Night/ });
    await user.click(within(screen.getByRole("group", { name: "Mode" })).getByRole("radio", { name: "Light" }));
    expect(screen.getByTestId("mode")).toHaveTextContent("light");
    expect(lastPreview(log)).toBe("restore");
    expect(screen.getByRole("option", { name: "Linen, current for light mode" })).toHaveAttribute("aria-selected", "true");
  });

  it("reverts a split pick to the default in two steps", async () => {
    const { user, button, picks } = setup({ light: "linen", dark: "quay-night" });
    await user.click(button);
    await user.click(await screen.findByRole("option", { name: /^Default/ }));
    expect(picks).toEqual([{ theme: null }]);
  });

  it("starts on both modes again after a split pick, even when reopened before it paints", async () => {
    const { user, button, painter, picks } = setup({ light: "linen", dark: "linen" });
    let painted: () => void = () => undefined;
    painter.commit = () => new Promise((r) => (painted = r));
    await user.click(button);
    await user.click(within(await screen.findByRole("group", { name: "Theme for" })).getByRole("radio", { name: "Light" }));
    await user.click(screen.getByRole("option", { name: "Fjord" }));
    await user.click(button);
    expect(within(screen.getByRole("group", { name: "Theme for" })).getByRole("radio", { name: "Both modes" })).toBeChecked();
    expect(await screen.findByRole("option", { name: "Fjord, current for light mode" })).toBeInTheDocument();
    await act(async () => painted());
    await user.click(within(screen.getByRole("group", { name: "Theme for" })).getByRole("radio", { name: "Dark" }));
    await user.click(screen.getByRole("option", { name: "Quay Night" }));
    expect(picks).toEqual([{ light: "fjord" }, { dark: "quay-night" }]);
  });

  it("picks a light theme alone from a dark page, previewing it in light", async () => {
    const { user, button, log, picks } = setup({ light: "linen", dark: "linen" });
    await user.click(button);
    await screen.findByRole("option", { name: "Quay Night" });
    const target = screen.getByRole("group", { name: "Theme for" });
    expect(within(target).getByRole("radio", { name: "Both modes" })).toBeChecked();
    await user.click(within(target).getByRole("radio", { name: "Light" }));
    expect(lastPreview(log)).toBe(`preview ${canvas("linen", "light")}`);
    const wire = screen.getByRole("option", { name: /^Linen/ }).querySelector<HTMLElement>(".tp-wire")!;
    expect(wire.style.getPropertyValue("--tw-canvas")).toBe(canvas("linen", "light"));
    await user.hover(screen.getByRole("option", { name: "Fjord" }));
    expect(lastPreview(log)).toBe(`preview ${canvas("fjord", "light")}`);
    await user.click(screen.getByRole("option", { name: "Fjord" }));
    expect(picks).toEqual([{ light: "fjord" }]);
    expect(log).toContain("hold");
    expect(log).toContain("commit r1 fjord/linen");
    const toast = await screen.findByRole("status");
    expect(toast).toHaveTextContent("Light theme: Fjord.");
    await user.click(within(toast).getByRole("button", { name: "Undo" }));
    expect(picks.at(-1)).toEqual({ light: "linen" });
  });

  it("paints the page's own mode at once when that mode is picked alone, and Default sets that mode back to the layout", async () => {
    const { user, button, log, picks } = setup({ light: "linen", dark: "quay-night" });
    await user.click(button);
    await user.click(within(await screen.findByRole("group", { name: "Theme for" })).getByRole("radio", { name: "Dark" }));
    await user.click(screen.getByRole("option", { name: "Fjord" }));
    expect(picks).toEqual([{ dark: "fjord" }]);
    expect(log).toContain(`hold ${canvas("fjord")}`);
    expect(await screen.findByRole("status")).toHaveTextContent("Dark theme: Fjord.");
    await user.click(button);
    await user.click(within(screen.getByRole("group", { name: "Theme for" })).getByRole("radio", { name: "Dark" }));
    await user.click(screen.getByRole("option", { name: /^Default/ }));
    expect(picks.at(-1)).toEqual({ dark: null });
    expect(await screen.findByText("Dark theme: Default.")).toBeInTheDocument();
  });
});

describe("ThemeEditor", () => {
  async function customize(user: ReturnType<typeof userEvent.setup>, button: HTMLElement, query: string, label: string) {
    await user.click(button);
    await screen.findByRole("option", { name: /^Quay Night/ });
    await user.keyboard(query);
    await user.click(screen.getByRole("button", { name: label }));
    return screen.getByRole("dialog", { name: label.replace(/…$/, "") });
  }

  it("customizes a built-in as a copy with live preview, saves it under a new id and applies it with Undo", async () => {
    const { user, button, log, picks, saves } = setup();
    const dialog = await customize(user, button, "linen", "Customize Linen…");
    expect(screen.queryByRole("listbox")).toBeNull();
    const name = within(dialog).getByRole("textbox", { name: "Name" });
    expect(name).toHaveFocus();
    expect(name).toHaveValue("Linen copy");
    expect(within(dialog).getByRole("radio", { name: "Dark" })).toBeChecked();
    const accent = within(dialog).getByRole("textbox", { name: "Accent" });
    await user.clear(accent);
    await user.type(accent, "#3f8f5a");
    const file = setSeed({ ...builtinTheme("linen")!.file!, name: "Linen copy", source: { kind: "custom" } }, "dark", "accent", "#3f8f5a");
    expect(file.variants?.dark?.accent).toBe("#3f8f5a");
    const edited = checkDraft(file).theme!;
    expect(lastPreview(log)).toBe(`preview ${edited.dark.canvas}`);
    expect(log.filter((l) => l.startsWith("preview")).length).toBeGreaterThan(1);
    expect(within(dialog).getByRole("status")).toHaveTextContent("Passes the contrast and signal checks.");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(saves).toEqual([{ id: "linen-copy", file }]);
    expect(picks).toEqual([{ theme: "linen-copy" }]);
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(button).toHaveFocus();
    expect(log).toContain(`hold ${edited.dark.canvas}`);
    const toast = await screen.findByRole("status");
    expect(toast).toHaveTextContent("Theme: Linen copy, saved to your themes.");
    await user.click(within(toast).getByRole("button", { name: "Undo" }));
    expect(picks.at(-1)).toEqual({ theme: null });
    expect(saves).toHaveLength(1);
  });

  it("sets an override for the mode being edited, refuses a failing one by role, pair and ratio, and blocks Save", async () => {
    const { user, button, saves } = setup();
    const dialog = await customize(user, button, "quay", "Edit Quay Night…");
    await user.click(within(dialog).getByRole("radio", { name: "Light" }));
    await user.selectOptions(within(dialog).getByRole("combobox", { name: "Role to override" }), "text-3");
    await user.click(within(dialog).getByRole("button", { name: "Add override" }));
    const field = within(dialog).getByRole("textbox", { name: "text-3" });
    expect(field).toHaveFocus();
    await user.clear(field);
    await user.type(field, "#eeeeee");
    expect(field).toHaveAttribute("aria-invalid", "true");
    expect(within(dialog).getByRole("status")).toHaveTextContent(/^Save is blocked: \d+ problems?\.$/);
    expect(within(dialog).getByRole("list", { name: "Problems" })).toHaveTextContent(/light: text-3 reaches \d+(\.\d+)?:1 as text-3 on canvas, needs 4\.5:1/);
    expect(within(dialog).getByRole("button", { name: "Save" })).toBeDisabled();
    expect(within(dialog).getByRole("button", { name: "Export" })).toBeDisabled();
    await user.click(within(dialog).getByRole("button", { name: "Remove the text-3 override" }));
    expect(within(dialog).getByRole("status")).toHaveTextContent("Passes the contrast and signal checks.");
    expect(saves).toEqual([]);
  });

  it("shows a server refusal the same way and keeps the editor open", async () => {
    const { user, button, client, picks } = setup();
    vi.mocked(client.save).mockRejectedValueOnce(
      new ApiError("http", "dark: text reaches 3.1:1 as text on surface, needs 4.5:1", 400, {
        error: "dark: text reaches 3.1:1 as text on surface, needs 4.5:1",
        problems: [],
        refusals: [{ mode: "dark", role: "text", pair: "text on surface", ratio: 3.1, min: 4.5, message: "dark: text reaches 3.1:1 as text on surface, needs 4.5:1" }],
      }),
    );
    const dialog = await customize(user, button, "quay", "Edit Quay Night…");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(await within(dialog).findByText("dark: text reaches 3.1:1 as text on surface, needs 4.5:1")).toBeInTheDocument();
    expect(within(dialog).getByRole("status")).toHaveTextContent("Save is blocked: 1 problem.");
    expect(within(dialog).getByRole("button", { name: "Save" })).toBeDisabled();
    expect(within(dialog).getByRole("button", { name: "Export" })).toBeDisabled();
    expect(within(dialog).getByRole("list", { name: "Problems" }).parentElement).toHaveFocus();
    expect(picks).toEqual([]);
  });

  it("restores the page on Escape without saving", async () => {
    const { user, button, log, saves, picks } = setup();
    const dialog = await customize(user, button, "linen", "Customize Linen…");
    const canvasField = within(dialog).getByRole("textbox", { name: "Canvas" });
    await user.clear(canvasField);
    await user.type(canvasField, "#202020");
    expect(lastPreview(log)).toBe("preview #202020");
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(button).toHaveFocus();
    expect(lastPreview(log)).toBe("restore");
    expect(saves).toEqual([]);
    expect(picks).toEqual([]);
  });

  it("stays open on a click elsewhere, and Cancel restores the page", async () => {
    const { user, button, log } = setup();
    const dialog = await customize(user, button, "linen", "Customize Linen…");
    await user.click(screen.getByRole("button", { name: "Elsewhere" }));
    expect(dialog).toBeInTheDocument();
    act(() => void window.dispatchEvent(new Event("blur")));
    expect(dialog).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(lastPreview(log)).toBe("restore");
  });

  it("edits a library theme in place, and Undo saves its earlier file back", async () => {
    const { user, button, saves, picks } = setup({ light: "quay-night", dark: "quay-night" });
    const dialog = await customize(user, button, "quay", "Edit Quay Night…");
    expect(within(dialog).queryByText("Saves over this theme in your themes.")).toBeInTheDocument();
    const accent = within(dialog).getByRole("textbox", { name: "Accent" });
    await user.clear(accent);
    await user.type(accent, "#3f8f5a");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(saves).toEqual([{ id: "quay-night", file: { ...NIGHT.file, accent: "#3f8f5a" } }]);
    expect(picks).toEqual([{ theme: "quay-night" }]);
    await user.click(within(await screen.findByRole("status")).getByRole("button", { name: "Undo" }));
    expect(saves.at(-1)).toEqual({ id: "quay-night", file: NIGHT.file });
    expect(await screen.findByText("Restored the previous theme.")).toBeInTheDocument();
  });

  it("shows the server's refusal to delete the picked theme plainly", async () => {
    const { user, button, removes } = setup({ light: "quay-night", dark: "quay-night" });
    const dialog = await customize(user, button, "quay", "Edit Quay Night…");
    await user.click(within(dialog).getByRole("button", { name: "Delete" }));
    expect(removes).toEqual(["quay-night"]);
    const problems = await within(dialog).findByRole("list", { name: "Problems" });
    expect(problems).toHaveTextContent(`"quay-night" is the board's picked theme; pick another theme before deleting it`);
    expect(within(dialog).getByRole("status")).toHaveTextContent("Could not delete Quay Night.");
    expect(problems.parentElement).toHaveFocus();
    expect(within(dialog).getByRole("button", { name: "Save" })).toBeEnabled();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(button).toHaveFocus();
  });

  it("deletes a library theme, and Undo saves it back", async () => {
    const { user, button, removes, saves } = setup();
    const dialog = await customize(user, button, "quay", "Edit Quay Night…");
    await user.click(within(dialog).getByRole("button", { name: "Delete" }));
    expect(removes).toEqual(["quay-night"]);
    expect(screen.queryByRole("dialog")).toBeNull();
    const toast = await screen.findByRole("status");
    expect(toast).toHaveTextContent("Deleted Quay Night.");
    await user.click(within(toast).getByRole("button", { name: "Undo" }));
    expect(saves).toEqual([{ id: "quay-night", file: NIGHT.file }]);
    await user.click(button);
    expect(await screen.findByRole("option", { name: "Quay Night" })).toBeInTheDocument();
  });

  it("offers no Delete for a copy, and exports the draft as its JSON file", async () => {
    const created: Blob[] = [];
    const names: string[] = [];
    const url = vi.spyOn(URL, "createObjectURL").mockImplementation((b) => {
      created.push(b as Blob);
      return "blob:theme";
    });
    const revoke = vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => undefined);
    const click = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(function (this: HTMLAnchorElement) {
      names.push(this.download);
    });
    try {
      const { user, button } = setup();
      const dialog = await customize(user, button, "linen", "Customize Linen…");
      expect(within(dialog).queryByRole("button", { name: "Delete" })).toBeNull();
      await user.click(within(dialog).getByRole("button", { name: "Export" }));
      expect(names).toEqual(["linen-copy.json"]);
      expect(JSON.parse(await created[0]!.text())).toEqual({ ...builtinTheme("linen")!.file, name: "Linen copy", source: { kind: "custom" } });
    } finally {
      url.mockRestore();
      revoke.mockRestore();
      click.mockRestore();
    }
  });

  it("writes a copy only as a new theme, and takes a fresh id when the one it chose is taken", async () => {
    const { user, button, saves, guards, add, list } = setup();
    const dialog = await customize(user, button, "linen", "Customize Linen…");
    add({ ...NIGHT, id: "linen-copy", name: "Linen copy" });
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(guards.map((g) => [g.id, g.guard])).toEqual([
      ["linen-copy", { create: true }],
      ["linen-copy-2", { create: true }],
    ]);
    expect(list).toHaveBeenCalledTimes(2);
    expect(saves.map((x) => x.id)).toEqual(["linen-copy-2"]);
    expect(await screen.findByRole("status")).toHaveTextContent("Theme: Linen copy, saved to your themes.");
  });

  it("guards an in-place save and its Undo by version, and a delete and its Undo", async () => {
    const { user, button, guards } = setup();
    let dialog = await customize(user, button, "quay", "Edit Quay Night…");
    await user.clear(within(dialog).getByRole("textbox", { name: "Accent" }));
    await user.type(within(dialog).getByRole("textbox", { name: "Accent" }), "#3f8f5a");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    await user.click(within(await screen.findByRole("status")).getByRole("button", { name: "Undo" }));
    await screen.findByText("Restored the previous theme.");
    expect(guards).toEqual([
      { op: "save", id: "quay-night", guard: { version: "v1" } },
      { op: "save", id: "quay-night", guard: { version: "v2" } },
    ]);
    dialog = await customize(user, button, "quay", "Edit Quay Night…");
    await user.click(within(dialog).getByRole("button", { name: "Delete" }));
    await user.click(within(await screen.findByRole("status")).getByRole("button", { name: "Undo" }));
    await screen.findByText("Restored the previous theme.");
    expect(guards.slice(2)).toEqual([
      { op: "remove", id: "quay-night", guard: { version: "v3" } },
      { op: "save", id: "quay-night", guard: { create: true } },
    ]);
  });

  it("keeps a saved version when an older themes list lands after the save", async () => {
    const { user, button, guards, client } = setup();
    let dialog = await customize(user, button, "quay", "Edit Quay Night…");
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    const real = vi.mocked(client.list).getMockImplementation()!;
    let land = () => undefined as void;
    vi.mocked(client.list).mockImplementationOnce(async () => {
      const stale = await real();
      await new Promise<void>((resolve) => (land = resolve));
      return stale;
    });
    dialog = await customize(user, button, "quay", "Edit Quay Night…");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    await screen.findByText(/saved to your themes/);
    const lists = vi.mocked(client.list).mock.calls.length;
    await act(async () => land());
    await waitFor(() => expect(vi.mocked(client.list).mock.calls.length).toBe(lists + 1));
    dialog = await customize(user, button, "quay", "Edit Quay Night…");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    await screen.findByText(/saved to your themes/);
    expect(guards.map((g) => g.guard)).toEqual([{ version: "v1" }, { version: "v2" }]);
  });

  it("undoes a one-mode save for that mode only", async () => {
    const { user, button, picks } = setup({ light: "linen", dark: "quay-night" });
    await user.click(button);
    await user.click(within(await screen.findByRole("group", { name: "Theme for" })).getByRole("radio", { name: "Light" }));
    await user.type(screen.getByRole("combobox", { name: "Search themes" }), "fjord");
    await user.click(screen.getByRole("button", { name: "Customize Fjord…" }));
    await user.click(within(screen.getByRole("dialog", { name: "Customize Fjord" })).getByRole("button", { name: "Save" }));
    expect(picks).toEqual([{ light: "fjord-copy" }]);
    await user.click(within(await screen.findByRole("status")).getByRole("button", { name: "Undo" }));
    expect(picks.at(-1)).toEqual({ light: "linen" });
  });

  it("holds the editor open while a save is in flight, and a save that ends after it closed picks nothing", async () => {
    const { user, button, client, picks, log } = setup();
    let finish = () => undefined as void;
    const real = vi.mocked(client.save).getMockImplementation()!;
    vi.mocked(client.save).mockImplementationOnce((id, file, guard) => real(id, file, guard).then((v) => new Promise((resolve) => (finish = () => resolve(v)))));
    const dialog = await customize(user, button, "linen", "Customize Linen…");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(within(dialog).getByRole("status")).toHaveTextContent("Saving…");
    expect(within(dialog).getByRole("button", { name: "Cancel" })).toBeDisabled();
    await user.keyboard("{Escape}");
    expect(dialog).toBeInTheDocument();
    await user.click(button);
    expect(dialog).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Force close" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    await user.click(button);
    await user.click(await screen.findByRole("option", { name: "Fjord" }));
    expect(picks).toEqual([{ theme: "fjord" }]);
    const lists = vi.mocked(client.list).mock.calls.length;
    await act(async () => finish());
    expect(picks).toEqual([{ theme: "fjord" }]);
    await waitFor(() => expect(vi.mocked(client.list).mock.calls.length).toBe(lists + 1));
    expect(log.filter((l) => l.startsWith("commit")).at(-1)).toBe("commit r1 fjord/fjord");
  });

  it("leaves Escape to another dialog on top of the editor", async () => {
    const { user, button } = setup();
    const dialog = await customize(user, button, "linen", "Customize Linen…");
    const other = document.createElement("dialog");
    other.setAttribute("open", "");
    other.innerHTML = '<button type="button">Inside</button>';
    document.body.append(other);
    try {
      other.querySelector("button")!.focus();
      await user.keyboard("{Escape}");
      expect(dialog).toBeInTheDocument();
    } finally {
      other.remove();
    }
  });

  it("skips an unreadable stored theme's id when a copy retries", async () => {
    const { user, button, guards, discard } = setup();
    const dialog = await customize(user, button, "linen", "Customize Linen…");
    discard({ ...NIGHT, id: "linen-copy", name: "Linen copy" });
    discard({ ...NIGHT, id: "linen-copy-2", name: "Linen copy" });
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(guards.map((g) => g.id)).toEqual(["linen-copy", "linen-copy-3"]);
  });

  it("keeps a half-typed seed in the mode it was typed in", async () => {
    const { user, button } = setup();
    const dialog = await customize(user, button, "quay", "Edit Quay Night…");
    const accent = within(dialog).getByRole("textbox", { name: "Accent" });
    await user.clear(accent);
    await user.type(accent, "#12");
    expect(within(dialog).getByRole("status")).toHaveTextContent("Save is blocked: 1 problem.");
    await user.click(within(dialog).getByRole("radio", { name: "Light" }));
    expect(within(dialog).getByRole("textbox", { name: "Accent" })).toHaveValue(NIGHT.file.accent);
    expect(within(dialog).getByRole("status")).toHaveTextContent("Passes the contrast and signal checks.");
  });

  it("clears a role picked for one mode when the editing mode changes", async () => {
    const { user, button } = setup();
    const dialog = await customize(user, button, "quay", "Edit Quay Night…");
    await user.selectOptions(within(dialog).getByRole("combobox", { name: "Role to override" }), "border");
    await user.click(within(dialog).getByRole("radio", { name: "Light" }));
    expect(within(dialog).getByRole("combobox", { name: "Role to override" })).toHaveValue("");
    expect(within(dialog).getByRole("button", { name: "Add override" })).toBeDisabled();
  });

  it("blocks Save and Export while a hex field holds no color", async () => {
    const { user, button, saves } = setup();
    const dialog = await customize(user, button, "quay", "Edit Quay Night…");
    const accent = within(dialog).getByRole("textbox", { name: "Accent" });
    await user.clear(accent);
    await user.type(accent, "#12");
    expect(within(dialog).getByRole("status")).toHaveTextContent("Save is blocked: 1 problem.");
    expect(within(dialog).getByRole("list", { name: "Problems" })).toHaveTextContent("Accent: “#12” is not a color.");
    expect(within(dialog).getByRole("button", { name: "Save" })).toBeDisabled();
    expect(within(dialog).getByRole("button", { name: "Export" })).toBeDisabled();
    await user.type(accent, "3456");
    expect(within(dialog).getByRole("status")).toHaveTextContent("Passes the contrast and signal checks.");
    expect(saves).toEqual([]);
  });

  it("selects a hex field whole when a click focuses it, and places the caret on a click inside it once focused", async () => {
    const { user, button } = setup();
    const dialog = await customize(user, button, "quay", "Edit Quay Night…");
    const accent = within(dialog).getByRole("textbox", { name: "Accent" }) as HTMLInputElement;
    await user.pointer({ keys: "[MouseLeft]", target: accent, offset: 3 });
    expect(accent).toHaveFocus();
    expect([accent.selectionStart, accent.selectionEnd]).toEqual([0, NIGHT.file.accent.length]);
    await user.pointer({ keys: "[MouseLeft]", target: accent, offset: 3 });
    expect([accent.selectionStart, accent.selectionEnd]).toEqual([3, 3]);
    await user.pointer({ keys: "[MouseLeft]", target: within(dialog).getByRole("textbox", { name: "Canvas" }), offset: 2 });
    await user.pointer({ keys: "[MouseLeft]", target: accent, offset: 3 });
    await user.keyboard("#3f8f5a");
    expect(accent).toHaveValue("#3f8f5a");
  });

  it("cancels on Escape after focus has left the editor", async () => {
    const { user, button, log } = setup();
    const dialog = await customize(user, button, "linen", "Customize Linen…");
    await user.click(screen.getByRole("button", { name: "Elsewhere" }));
    expect(dialog).toBeInTheDocument();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(lastPreview(log)).toBe("restore");
  });

  it("reloads the board's theme when the pick after a save fails", async () => {
    const { user, button, client, log } = setup({ light: "quay-night", dark: "quay-night" });
    vi.mocked(client.pick).mockRejectedValueOnce(new ApiError("http", "the board is busy", 503, null));
    const dialog = await customize(user, button, "quay", "Edit Quay Night…");
    const reads = vi.mocked(client.list).mock.calls.length;
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(await screen.findByText("Quay Night is saved, but could not switch to it: the board is busy.")).toBeInTheDocument();
    expect(log).toContain("release");
    expect(log.some((l) => l.startsWith("commit s1"))).toBe(false);
    await waitFor(() => expect(vi.mocked(client.list).mock.calls.length).toBeGreaterThan(reads));
  });

  it("previews only a draft that passes, and keeps previewing while only the name is refused", async () => {
    const { user, button, log } = setup();
    const dialog = await customize(user, button, "quay", "Edit Quay Night…");
    const canvas = within(dialog).getByRole("textbox", { name: "Canvas" });
    await user.clear(canvas);
    await user.type(canvas, "#eeeeee");
    expect(within(dialog).getByRole("status")).toHaveTextContent(/^Save is blocked/);
    expect(lastPreview(log)).toBe(`preview ${NIGHT.file.canvas}`);
    await user.clear(canvas);
    await user.type(canvas, "#14202c");
    expect(lastPreview(log)).toBe("preview #14202c");
    await user.clear(within(dialog).getByRole("textbox", { name: "Name" }));
    await user.clear(canvas);
    await user.type(canvas, "#0c1a28");
    expect(lastPreview(log)).toBe("preview #0c1a28");
    expect(within(dialog).getByRole("button", { name: "Save" })).toBeDisabled();
  });

  it("says a copy of a skin's own colors starts from its canvas and accent", async () => {
    const { user, button } = setup();
    await user.click(button);
    await user.click(await screen.findByRole("button", { name: "Customize Dispatch…" }));
    expect(screen.getByRole("dialog", { name: "Customize Dispatch" })).toHaveTextContent("Dispatch keeps its own colors outside the checks, so the copy starts from its canvas and accent and some colors differ.");
  });

  it("reports a delete that lands after the editor was closed, with its Undo", async () => {
    const { user, button, client, guards } = setup();
    let finish = () => undefined as void;
    const real = vi.mocked(client.remove).getMockImplementation()!;
    vi.mocked(client.remove).mockImplementationOnce((id, guard) => real(id, guard).then((v) => new Promise((resolve) => (finish = () => resolve(v)))));
    const dialog = await customize(user, button, "quay", "Edit Quay Night…");
    await user.click(within(dialog).getByRole("button", { name: "Delete" }));
    await user.click(screen.getByRole("button", { name: "Force close" }));
    await act(async () => finish());
    const toast = await screen.findByRole("status");
    expect(toast).toHaveTextContent("Deleted Quay Night.");
    await user.click(within(toast).getByRole("button", { name: "Undo" }));
    await screen.findByText("Restored the previous theme.");
    expect(guards.at(-1)).toEqual({ op: "save", id: "quay-night", guard: { create: true } });
  });

  function holdSave(client: ThemeClient) {
    const gate = { finish: () => undefined as void };
    const real = vi.mocked(client.save).getMockImplementation()!;
    vi.mocked(client.save).mockImplementationOnce((id, file, guard) => real(id, file, guard).then((v) => new Promise((resolve) => (gate.finish = () => resolve(v)))));
    return gate;
  }

  it("applies nothing from a save that lands after the picker went away", async () => {
    const { user, button, client, picks } = setup();
    const gate = holdSave(client);
    const dialog = await customize(user, button, "linen", "Customize Linen…");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    await user.click(screen.getByRole("button", { name: "Sign out" }));
    await act(async () => gate.finish());
    expect(picks).toEqual([]);
  });

  it("lets the editor close when a write stalls, and the late save still lands", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const { user, button, client, picks, saves } = setup();
      const gate = holdSave(client);
      const dialog = await customize(user, button, "linen", "Customize Linen…");
      await user.click(within(dialog).getByRole("button", { name: "Save" }));
      expect(within(dialog).getByRole("button", { name: "Cancel" })).toBeDisabled();
      act(() => void vi.advanceTimersByTime(WRITE_STALL_MS));
      expect(within(dialog).getByRole("status")).toHaveTextContent("Still waiting for the board. Cancel closes the editor, and the save may still go through.");
      await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
      expect(screen.queryByRole("dialog")).toBeNull();
      await act(async () => gate.finish());
      expect(saves.map((x) => x.id)).toEqual(["linen-copy"]);
      expect(picks).toEqual([]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("repaints from the board once a pick in flight settles, even when that pick fails", async () => {
    const { user, button, client, log } = setup({ light: "quay-night", dark: "quay-night" });
    const gate = holdSave(client);
    let fail = () => undefined as void;
    vi.mocked(client.pick).mockImplementationOnce(() => new Promise((_, reject) => (fail = () => reject(new ApiError("http", "the board is busy", 503, null)))));
    const dialog = await customize(user, button, "quay", "Edit Quay Night…");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    await user.click(screen.getByRole("button", { name: "Force close" }));
    await user.click(button);
    await user.click(await screen.findByRole("option", { name: "Fjord" }));
    await act(async () => gate.finish());
    const before = vi.mocked(client.list).mock.calls.length;
    const logged = log.length;
    await act(async () => fail());
    await screen.findByText(/Could not switch the theme/);
    await waitFor(() => expect(vi.mocked(client.list).mock.calls.length).toBe(before + 1));
    expect(log.slice(logged)).toEqual(["release"]);
  });
});

describe("Describe a change", () => {
  const draft = (id: string, name: string, at: string, thread: string | null = "th-ask"): StoredTheme => ({
    id,
    name,
    updatedAt: at,
    version: `d-${id}`,
    file: { version: 1, name, appearance: "dark", canvas: "#1a1410", accent: "#e29524", source: { kind: "ai" } },
    proposal: { thread, basedOn: "quay-night", at },
  });

  async function describeChange(user: ReturnType<typeof userEvent.setup>, button: HTMLElement, text: string) {
    await user.click(button);
    await screen.findByRole("option", { name: /^Quay Night/ });
    await user.keyboard("quay");
    await user.type(screen.getByRole("textbox", { name: "Describe a change" }), `${text}{Enter}`);
  }

  it("asks with the highlighted theme, previews the draft the request brings, and applies it with Undo", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const { user, button, log, picks, versions, asks, list, add } = setup();
      await describeChange(user, button, "warmer");
      expect(asks).toEqual([{ request: "warmer", basedOn: "quay-night", theme: NIGHT.file }]);
      const box = screen.getByRole("region", { name: "Describe a change" });
      expect(within(box).getByRole("status")).toHaveTextContent("Asked an agent for “warmer”. Its draft shows here.");
      expect(within(box).getByRole("link", { name: "an agent" })).toHaveAttribute("href", "https://app.t3.codes/threads/p/th-ask");
      add(draft("old-draft", "Old Draft", "2026-12-10T09:00:00Z", "th-other"));
      add(draft("quay-warm", "Quay Warm", "2026-12-10T10:00:05Z"));
      const calls = list.mock.calls.length;
      await act(async () => vi.advanceTimersByTime(3000));
      expect(list.mock.calls.length).toBeGreaterThan(calls);
      expect(await within(box).findByText("Quay Warm")).toBeInTheDocument();
      expect(within(box).getByText(/Proposed by/)).toHaveTextContent("Proposed by the agent working on this request.");
      expect(screen.getByRole("option", { name: /Quay Warm/ })).toHaveAttribute("aria-selected", "true");
      expect(lastPreview(log)).toBe("preview #1a1410");
      await user.click(within(box).getByRole("button", { name: "Apply" }));
      expect(picks).toEqual([{ theme: "quay-warm" }]);
      expect(versions).toEqual([{ "quay-warm": "d-quay-warm" }]);
      const toast = await screen.findByRole("status");
      expect(toast).toHaveTextContent("Theme: Quay Warm.");
      expect(within(toast).getByRole("button", { name: "Undo" })).toBeInTheDocument();
      await user.click(button);
      await screen.findByRole("option", { name: "Quay Night" });
      expect(screen.getByRole("textbox", { name: "Describe a change" })).toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it("opens on the Describe box when asked to, on a phone too, and on the open request once one is waiting", async () => {
    vi.stubGlobal("matchMedia", (query: string) => ({ matches: query === "(pointer: coarse)", addEventListener: () => {}, removeEventListener: () => {} }));
    try {
      const user = userEvent.setup();
      const themes = fakeThemes(null);
      render(<Harness themes={themes.client} painter={fakePainter().painter} focusDescribe />);
      const button = screen.getByRole("button", { name: "Themes" });
      await user.click(button);
      expect(screen.getByRole("textbox", { name: "Describe a change" })).toHaveFocus();
      await user.keyboard("warmer{Enter}");
      expect(await screen.findByRole("button", { name: "Stop waiting" })).toBeInTheDocument();
      await user.keyboard("{Escape}");
      await user.click(button);
      expect(screen.getByRole("region", { name: "Describe a change" })).toHaveFocus();
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("says so and keeps the words when Enter comes before the current theme loads, and asks on the next Enter", async () => {
    const { user, button, client, asks } = setup({ light: "quay-night", dark: "quay-night" });
    let land: (v: BoardThemes) => void = () => undefined;
    const fresh = vi.mocked(client.list).getMockImplementation()!;
    vi.mocked(client.list).mockImplementationOnce(() => new Promise((r) => (land = r)));
    await user.click(button);
    const input = screen.getByRole("textbox", { name: "Describe a change" });
    await user.type(input, "warmer{Enter}");
    expect(asks).toEqual([]);
    expect(screen.getByRole("alert")).toHaveTextContent("Your themes have not loaded yet. Press Enter again once they show.");
    expect(input).toHaveValue("warmer");
    await act(async () => land(await fresh()));
    await screen.findByRole("option", { name: /^Quay Night/ });
    expect(screen.queryByRole("alert")).toBeNull();
    await user.type(input, "{Enter}");
    expect(await screen.findByRole("button", { name: "Stop waiting" })).toBeInTheDocument();
    expect(asks).toEqual([{ request: "warmer", basedOn: "quay-night", theme: NIGHT.file }]);
  });

  it("says the themes have not loaded and keeps the words when they fail to load", async () => {
    const { user, button, client, asks } = setup({ light: "quay-night", dark: "quay-night" });
    vi.mocked(client.list).mockRejectedValueOnce(new ApiError("http", "the board is busy", 503, null));
    await user.click(button);
    await screen.findByText(/Could not load your themes/);
    const input = screen.getByRole("textbox", { name: "Describe a change" });
    await user.type(input, "warmer{Enter}");
    expect(screen.getByRole("alert")).toHaveTextContent("Your themes have not loaded yet. Press Enter again once they show.");
    expect(input).toHaveValue("warmer");
    expect(asks).toEqual([]);
  });

  it("drops the not-loaded notice when the picker closes before the theme loads", async () => {
    const { user, button, client } = setup({ light: "quay-night", dark: "quay-night" });
    vi.mocked(client.list).mockImplementation(() => new Promise(() => undefined));
    await user.click(button);
    await user.type(screen.getByRole("textbox", { name: "Describe a change" }), "warmer{Enter}");
    expect(screen.getByRole("alert")).toHaveTextContent("Your themes have not loaded yet.");
    await user.keyboard("{Escape}");
    await user.click(button);
    expect(screen.getByRole("textbox", { name: "Describe a change" })).toHaveValue("");
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("keeps the load failure and Retry in view while the list is filtered", async () => {
    const { user, button, client } = setup({ light: "quay-night", dark: "quay-night" });
    vi.mocked(client.list).mockRejectedValueOnce(new ApiError("http", "the board is busy", 503, null));
    await user.click(button);
    await user.keyboard("quay");
    expect(await screen.findByText(/Could not load your themes: the board is busy/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Retry" })).toBeInTheDocument();
  });

  it("names another thread that proposed the newest draft", async () => {
    const { user, button, add } = setup();
    add(draft("other", "Other Draft", "2026-12-10T10:01:00Z", "mcp:someone"));
    await describeChange(user, button, "warmer");
    const box = screen.getByRole("region", { name: "Describe a change" });
    expect(await within(box).findByText("Other Draft")).toBeInTheDocument();
    expect(within(box).getByText(/Proposed by/)).toHaveTextContent("Proposed by thread mcp:someone.");
  });

  it("shows a draft with no request open only as a quiet notice", async () => {
    const { user, button, add } = setup();
    add(draft("quay-warm", "Quay Warm", "2026-12-10T10:00:05Z"));
    await user.click(button);
    await screen.findByRole("option", { name: /Quay Warm/ });
    const box = screen.getByRole("region", { name: "Describe a change" });
    expect(within(box).getByText("An agent proposed a draft theme, Quay Warm. Pick a draft in Your themes to apply it.")).toBeInTheDocument();
    expect(within(box).queryByRole("button", { name: "Apply" })).toBeNull();
    expect(within(box).queryByRole("alert")).toBeNull();
    expect(screen.getByRole("option", { name: /Quay Warm/ })).toHaveTextContent("Draft");
    expect(screen.getByRole("option", { name: /Quay Warm/ })).not.toHaveAttribute("aria-selected", "true");
  });

  it("discards the draft by its version and ends the request", async () => {
    const { user, button, add, guards, picks } = setup();
    add(draft("quay-warm", "Quay Warm", "2026-12-10T10:00:05Z"));
    await describeChange(user, button, "warmer");
    const box = screen.getByRole("region", { name: "Describe a change" });
    await user.click(await within(box).findByRole("button", { name: "Discard" }));
    expect(guards).toEqual([{ op: "remove", id: "quay-warm", guard: { version: "d-quay-warm" }, only: { draft: true } }]);
    expect(picks).toEqual([]);
    expect(await screen.findByText("Discarded the draft Quay Warm.")).toBeInTheDocument();
    expect(screen.getByRole("textbox", { name: "Describe a change" })).toBeInTheDocument();
    expect(screen.queryByRole("option", { name: /Quay Warm/ })).toBeNull();
  });

  it("stops waiting without touching the library", async () => {
    const { user, button, removes } = setup();
    await describeChange(user, button, "warmer");
    await user.click(screen.getByRole("button", { name: "Stop waiting" }));
    expect(screen.getByRole("textbox", { name: "Describe a change" })).toBeInTheDocument();
    expect(removes).toEqual([]);
  });

  it("says so when the ask fails, and keeps the words", async () => {
    const { user, button, client } = setup();
    vi.mocked(client.describe).mockRejectedValueOnce(new ApiError("http", "no ask model is set", 400, null));
    await describeChange(user, button, "warmer");
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not ask for the change: no ask model is set");
    expect(screen.getByRole("textbox", { name: "Describe a change" })).toHaveValue("warmer");
    expect(screen.getByRole("textbox", { name: "Describe a change" })).toHaveFocus();
  });

  it("asks from the current theme when the search matches nothing", async () => {
    const { user, button, asks } = setup({ light: "quay-night", dark: "quay-night" });
    await user.click(button);
    await screen.findByRole("option", { name: /^Quay Night/ });
    await user.keyboard("zzz");
    await user.type(screen.getByRole("textbox", { name: "Describe a change" }), "warmer{Enter}");
    expect(asks).toEqual([{ request: "warmer", basedOn: "quay-night", theme: NIGHT.file }]);
  });

  it("Undo puts the previous theme back only at the version it had", async () => {
    const { user, button, add, picks, versions } = setup({ light: "quay-night", dark: "quay-night" });
    add(draft("quay-warm", "Quay Warm", "2026-12-10T10:00:05Z"));
    await describeChange(user, button, "warmer");
    const box = screen.getByRole("region", { name: "Describe a change" });
    await user.click(await within(box).findByRole("button", { name: "Apply" }));
    const toast = await screen.findByRole("status");
    await user.click(within(toast).getByRole("button", { name: "Undo" }));
    expect(picks.at(-1)).toEqual({ light: "quay-night", dark: "quay-night" });
    expect(versions.at(-1)).toEqual({ "quay-night": "v1" });
  });

  it("closes the request when its draft is picked from the list", async () => {
    const { user, button, add } = setup();
    add(draft("quay-warm", "Quay Warm", "2026-12-10T10:00:05Z"));
    await describeChange(user, button, "warmer");
    await user.click(await screen.findByRole("option", { name: /Quay Warm/ }));
    await screen.findByRole("status");
    await user.click(button);
    await screen.findByRole("option", { name: /^Quay Warm/ });
    expect(screen.getByRole("textbox", { name: "Describe a change" })).toBeInTheDocument();
  });

  it("previews the request's draft again when the picker reopens", async () => {
    const { user, button, add, log } = setup();
    add(draft("quay-warm", "Quay Warm", "2026-12-10T10:00:05Z"));
    await describeChange(user, button, "warmer");
    await screen.findByRole("button", { name: "Apply" });
    expect(lastPreview(log)).toBe("preview #1a1410");
    await user.keyboard("{Escape}");
    expect(lastPreview(log)).toBe("restore");
    await user.click(button);
    await screen.findByRole("button", { name: "Apply" });
    expect(screen.getByRole("option", { name: /Quay Warm/ })).toHaveAttribute("aria-selected", "true");
    expect(lastPreview(log)).toBe("preview #1a1410");
  });

  it("shows a draft that arrives while the picker sits open with no request as the quiet notice", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const { user, button, add } = setup();
      await user.click(button);
      await screen.findByRole("option", { name: "Quay Night" });
      add(draft("quay-warm", "Quay Warm", "2026-12-10T10:00:05Z"));
      await act(async () => vi.advanceTimersByTime(3000));
      expect(await screen.findByText(/An agent proposed a draft theme, Quay Warm/)).toBeInTheDocument();
      expect(screen.getByRole("option", { name: /Quay Warm/ })).not.toHaveAttribute("aria-selected", "true");
    } finally {
      vi.useRealTimers();
    }
  });

  it("says when the agent finished without a draft, and names a thread with no link by its id", async () => {
    const user = userEvent.setup();
    const themes = fakeThemes(null);
    vi.mocked(themes.client.describe).mockResolvedValueOnce({ id: "q7", thread: "th-plain", link: null, at: "2026-12-10T10:00:00Z" });
    const paint = fakePainter();
    const view = render(<Harness themes={themes.client} painter={paint.painter} />);
    const button = screen.getByRole("button", { name: "Themes" });
    await describeChange(user, button, "x".repeat(300));
    const box = screen.getByRole("region", { name: "Describe a change" });
    expect(within(box).getByRole("status")).toHaveTextContent(`Asked an agent in thread th-plain for “${"x".repeat(120)}…”.`);
    expect(box).toHaveFocus();
    view.rerender(<Harness themes={themes.client} painter={paint.painter} asks={[{ id: "q7", question: "Theme: x", status: "answered", answer: "The library is full." }]} />);
    await waitFor(() => expect(within(box).getByRole("status")).toHaveTextContent("The agent in thread th-plain finished without a draft"));
    expect(within(box).getByRole("status")).toHaveTextContent(": The library is full.");
    await user.click(within(box).getByRole("button", { name: "Dismiss" }));
    expect(screen.getByRole("textbox", { name: "Describe a change" })).toBeInTheDocument();
  });

  it("keeps the editor and its edits when Apply fails there", async () => {
    const { user, button, add, client } = setup();
    await user.click(button);
    await screen.findByRole("option", { name: "Quay Night" });
    await user.keyboard("linen");
    await user.click(screen.getByRole("button", { name: "Customize Linen…" }));
    const dialog = screen.getByRole("dialog", { name: "Customize Linen" });
    const name = within(dialog).getByRole("textbox", { name: "Name" });
    await user.clear(name);
    await user.type(name, "Mine");
    add(draft("linen-warm", "Linen Warm", "2026-12-10T10:00:05Z"));
    await user.type(within(dialog).getByRole("textbox", { name: "Describe a change" }), "warmer{Enter}");
    vi.mocked(client.pick).mockRejectedValueOnce(new ApiError("http", "offline", 0, null));
    await user.click(await within(dialog).findByRole("button", { name: "Apply" }, { timeout: 5000 }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not switch the theme: offline");
    expect(screen.getByRole("dialog", { name: "Customize Linen" })).toBeInTheDocument();
    expect(within(screen.getByRole("dialog", { name: "Customize Linen" })).getByRole("textbox", { name: "Name" })).toHaveValue("Mine");
  });

  it("sends the version it previewed with a pick, and a stale one switches nothing", async () => {
    const { user, button, picks, versions, client } = setup();
    await user.click(button);
    await screen.findByRole("option", { name: "Quay Night" });
    await user.keyboard("quay{Enter}");
    expect(versions).toEqual([{ "quay-night": "v1" }]);
    vi.mocked(client.pick).mockRejectedValueOnce(new ApiError("http", 'the theme "quay-night" changed since it was previewed; reload the themes and try again', 412, null));
    await user.click(screen.getByRole("button", { name: "Dismiss this notice" }));
    await user.click(button);
    await screen.findByRole("option", { name: /^Quay Night/ });
    await user.keyboard("{ArrowDown}{ArrowUp}");
    await user.keyboard("quay{Enter}");
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not switch the theme: the theme \"quay-night\" changed since it was previewed");
    expect(picks).toHaveLength(1);
  });

  it("asks from the editor with the file being edited", async () => {
    const { user, button, asks } = setup();
    await user.click(button);
    await screen.findByRole("option", { name: "Quay Night" });
    await user.keyboard("linen");
    await user.click(screen.getByRole("button", { name: "Customize Linen…" }));
    const dialog = screen.getByRole("dialog", { name: "Customize Linen" });
    await user.type(within(dialog).getByRole("textbox", { name: "Describe a change" }), "more contrast{Enter}");
    expect(asks).toEqual([{ request: "more contrast", basedOn: "linen", theme: { ...builtinTheme("linen")!.file!, name: "Linen copy", source: { kind: "custom" } } }]);
    await waitFor(() => expect(within(dialog).getByRole("region", { name: "Describe a change" })).toHaveTextContent("Asked an agent for “more contrast”."));
  });
  it("waits on a draft from the second the request was sent, which arrived before it", async () => {
    const { user, button, add } = setup();
    add(draft("quay-warm", "Quay Warm", "2026-12-10T10:00:00Z"));
    await describeChange(user, button, "warmer");
    const box = screen.getByRole("region", { name: "Describe a change" });
    await waitFor(() => expect(within(box).getByRole("status")).toHaveTextContent("Asked an agent for “warmer”."));
    expect(within(box).queryByRole("button", { name: "Discard" })).toBeNull();
  });

  it("shows the draft, not a finished-without-draft message, when the answer and the draft land together", async () => {
    const user = userEvent.setup();
    const themes = fakeThemes(null);
    const paint = fakePainter();
    const view = render(<Harness themes={themes.client} painter={paint.painter} />);
    await describeChange(user, screen.getByRole("button", { name: "Themes" }), "warmer");
    const box = screen.getByRole("region", { name: "Describe a change" });
    themes.add(draft("quay-warm", "Quay Warm", "2026-12-10T10:00:05Z"));
    view.rerender(<Harness themes={themes.client} painter={paint.painter} asks={[{ id: "q1", question: "Theme: warmer", status: "answered", answer: "Proposed Quay Warm." }]} />);
    expect(box).not.toHaveTextContent("finished without a draft");
    expect(await within(box).findByRole("button", { name: "Apply" })).toBeInTheDocument();
    expect(box).not.toHaveTextContent("finished without a draft");
  });

  it("keeps a request open when its launch is waiting on T3, and shows the draft it brings", async () => {
    const { user, button, add, client } = setup();
    vi.mocked(client.describe).mockResolvedValueOnce({ pending: true, since: "2026-12-10T10:00:00Z" });
    await describeChange(user, button, "warmer");
    const box = screen.getByRole("region", { name: "Describe a change" });
    await waitFor(() => expect(within(box).getByRole("status")).toHaveTextContent("Asked an agent for “warmer”."));
    add(draft("quay-warm", "Quay Warm", "2026-12-10T10:00:05Z", null));
    await user.keyboard("{Escape}");
    await user.click(button);
    expect(await within(screen.getByRole("region", { name: "Describe a change" })).findByRole("button", { name: "Apply" })).toBeInTheDocument();
  });

  it("stops waiting with a draft shown and keeps the draft in the library", async () => {
    const { user, button, add, removes } = setup();
    add(draft("quay-warm", "Quay Warm", "2026-12-10T10:00:05Z"));
    await describeChange(user, button, "warmer");
    const box = screen.getByRole("region", { name: "Describe a change" });
    await user.click(await within(box).findByRole("button", { name: "Stop waiting" }));
    expect(removes).toEqual([]);
    expect(screen.getByRole("textbox", { name: "Describe a change" })).toBeInTheDocument();
    expect(screen.getByText(/An agent proposed a draft theme, Quay Warm/)).toBeInTheDocument();
  });

  it("undoes a one-mode pick with only that mode's version", async () => {
    const { user, button, add, picks, versions } = setup({ light: "linen", dark: "quay-night" });
    add({ ...NIGHT, id: "quay-day", name: "Quay Day", version: "v9", file: { ...NIGHT.file, name: "Quay Day", appearance: "light", canvas: "#f4f1ea" } });
    await user.click(button);
    await user.click(within(await screen.findByRole("group", { name: "Theme for" })).getByRole("radio", { name: "Light" }));
    await user.click(screen.getByRole("option", { name: "Quay Day" }));
    await user.click(within(await screen.findByRole("status")).getByRole("button", { name: "Undo" }));
    expect(await screen.findByText("Restored the previous theme.")).toBeInTheDocument();
    expect(picks.at(-1)).toEqual({ light: "linen" });
    expect(versions.at(-1)).toBeUndefined();
  });

  it("undoes a pick that named a missing theme back to the layout's colors, never by its bare id", async () => {
    const { user, button, picks, versions } = setup({ light: "gone", dark: "gone" });
    await user.click(button);
    await user.click(await screen.findByRole("option", { name: "Fjord" }));
    await user.click(within(await screen.findByRole("status")).getByRole("button", { name: "Undo" }));
    expect(await screen.findByText("Restored the previous theme.")).toBeInTheDocument();
    expect(picks.at(-1)).toEqual({ light: null, dark: null });
    expect(versions.at(-1)).toBeUndefined();
  });

  it("retries an Undo whose file restore went through with the restored version", async () => {
    const { user, button, client, picks, versions } = setup({ light: "quay-night", dark: "quay-night" });
    await user.click(button);
    await screen.findByRole("option", { name: /^Quay Night/ });
    await user.keyboard("quay");
    await user.click(screen.getByRole("button", { name: "Edit Quay Night…" }));
    const dialog = screen.getByRole("dialog", { name: "Edit Quay Night" });
    const accent = within(dialog).getByRole("textbox", { name: "Accent" });
    await user.clear(accent);
    await user.type(accent, "#3f8f5a");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    vi.mocked(client.pick).mockRejectedValueOnce(new ApiError("http", "offline", 0, null));
    await user.click(within(await screen.findByRole("status")).getByRole("button", { name: "Undo" }));
    const failed = await screen.findByText(/Could not restore the previous theme: offline/);
    await user.click(within(failed.closest(".tp-toast") as HTMLElement).getByRole("button", { name: "Undo" }));
    expect(await screen.findByText("Restored the previous theme.")).toBeInTheDocument();
    expect(picks.at(-1)).toEqual({ light: "quay-night", dark: "quay-night" });
    expect(versions.at(-1)).toEqual({ "quay-night": "v3" });
  });

  it.each([
    ["a whole field", "Name", "Mine"],
    ["a color typed halfway", "Accent", "#3f"],
  ])("keeps the editor open when %s changes while Apply is on its way", async (_, field, typed) => {
    const { user, button, add, client } = setup();
    await user.click(button);
    await screen.findByRole("option", { name: "Quay Night" });
    await user.keyboard("linen");
    await user.click(screen.getByRole("button", { name: "Customize Linen…" }));
    const dialog = screen.getByRole("dialog", { name: "Customize Linen" });
    add(draft("linen-warm", "Linen Warm", "2026-12-10T10:00:05Z"));
    await user.type(within(dialog).getByRole("textbox", { name: "Describe a change" }), "warmer{Enter}");
    let release: () => void = () => undefined;
    const real = vi.mocked(client.pick).getMockImplementation()!;
    vi.mocked(client.pick).mockImplementationOnce((choice, seen) => new Promise((done) => (release = () => done(real(choice, seen)))));
    await user.click(await within(dialog).findByRole("button", { name: "Apply" }, { timeout: 5000 }));
    const input = within(dialog).getByRole("textbox", { name: field });
    await user.clear(input);
    await user.type(input, typed);
    await act(async () => release());
    expect(await screen.findByText("Theme: Linen Warm.")).toBeInTheDocument();
    expect(screen.getByRole("dialog", { name: "Customize Linen" })).toBeInTheDocument();
    expect(within(screen.getByRole("dialog", { name: "Customize Linen" })).getByRole("textbox", { name: field })).toHaveValue(typed);
  });

  it("closes the editor after Apply when nothing in it changed meanwhile", async () => {
    const { user, button, add, picks } = setup();
    await user.click(button);
    await screen.findByRole("option", { name: "Quay Night" });
    await user.keyboard("linen");
    await user.click(screen.getByRole("button", { name: "Customize Linen…" }));
    const dialog = screen.getByRole("dialog", { name: "Customize Linen" });
    add(draft("linen-warm", "Linen Warm", "2026-12-10T10:00:05Z"));
    await user.type(within(dialog).getByRole("textbox", { name: "Describe a change" }), "warmer{Enter}");
    await user.click(await within(dialog).findByRole("button", { name: "Apply" }, { timeout: 5000 }));
    expect(await screen.findByText("Theme: Linen Warm.")).toBeInTheDocument();
    expect(screen.queryByRole("dialog", { name: "Customize Linen" })).toBeNull();
    expect(picks).toEqual([{ theme: "linen-warm" }]);
  });

  it("finishes a request whose launch T3 confirmed late, found by its launch request", async () => {
    const user = userEvent.setup();
    const themes = fakeThemes(null);
    vi.mocked(themes.client.describe).mockResolvedValueOnce({ pending: true, request: "inspan-ask-7", since: "2026-12-10T10:00:00Z" });
    const paint = fakePainter();
    const view = render(<Harness themes={themes.client} painter={paint.painter} />);
    await describeChange(user, screen.getByRole("button", { name: "Themes" }), "warmer");
    const box = screen.getByRole("region", { name: "Describe a change" });
    view.rerender(<Harness themes={themes.client} painter={paint.painter} asks={[{ id: "q9", request: "inspan-ask-7", question: "Theme: warmer", status: "answered", answer: "No change fits." }]} />);
    await waitFor(() => expect(within(box).getByRole("status")).toHaveTextContent("finished without a draft for “warmer”: No change fits."));
  });

  it("keeps one library read in flight while the board answers slowly", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const { user, button, list } = setup();
      await user.click(button);
      await screen.findByRole("option", { name: "Quay Night" });
      const real = list.getMockImplementation()!;
      let release: () => void = () => undefined;
      list.mockImplementationOnce(() => new Promise((done) => (release = () => done(real()))));
      const before = list.mock.calls.length;
      await act(async () => vi.advanceTimersByTime(3000));
      expect(list.mock.calls.length).toBe(before + 1);
      await act(async () => vi.advanceTimersByTime(6000));
      expect(list.mock.calls.length).toBe(before + 1);
      await act(async () => release());
      await waitFor(() => expect(list.mock.calls.length).toBe(before + 2));
    } finally {
      vi.useRealTimers();
    }
  });
  it("holds Apply and Discard while the editor's Save is on its way", async () => {
    const { user, button, add, client, picks } = setup();
    await user.click(button);
    await screen.findByRole("option", { name: "Quay Night" });
    await user.keyboard("linen");
    await user.click(screen.getByRole("button", { name: "Customize Linen…" }));
    const dialog = screen.getByRole("dialog", { name: "Customize Linen" });
    add(draft("linen-warm", "Linen Warm", "2026-12-10T10:00:05Z"));
    await user.type(within(dialog).getByRole("textbox", { name: "Describe a change" }), "warmer{Enter}");
    const apply = await within(dialog).findByRole("button", { name: "Apply" }, { timeout: 5000 });
    let release: () => void = () => undefined;
    const real = vi.mocked(client.save).getMockImplementation()!;
    vi.mocked(client.save).mockImplementationOnce((id, file, guard) => new Promise((done) => (release = () => done(real(id, file, guard)))));
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(apply).toBeDisabled();
    expect(within(dialog).getByRole("button", { name: "Discard" })).toBeDisabled();
    await act(async () => release());
    await waitFor(() => expect(picks).toEqual([{ theme: "linen-copy" }]));
  });

  it("gives up on a library read that never answers and reads again", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const { user, button, list } = setup();
      await user.click(button);
      await screen.findByRole("option", { name: "Quay Night" });
      list.mockImplementationOnce(() => new Promise(() => undefined));
      const before = list.mock.calls.length;
      await act(async () => vi.advanceTimersByTime(3000));
      expect(list.mock.calls.length).toBe(before + 1);
      await act(async () => vi.advanceTimersByTime(9000));
      expect(list.mock.calls.length).toBe(before + 1);
      await act(async () => vi.advanceTimersByTime(4000));
      expect(list.mock.calls.length).toBeGreaterThan(before + 1);
    } finally {
      vi.useRealTimers();
    }
  });
  it("holds the editor's Save while Apply is on its way", async () => {
    const { user, button, add, client, picks, saves } = setup();
    await user.click(button);
    await screen.findByRole("option", { name: "Quay Night" });
    await user.keyboard("linen");
    await user.click(screen.getByRole("button", { name: "Customize Linen…" }));
    const dialog = screen.getByRole("dialog", { name: "Customize Linen" });
    add(draft("linen-warm", "Linen Warm", "2026-12-10T10:00:05Z"));
    await user.type(within(dialog).getByRole("textbox", { name: "Describe a change" }), "warmer{Enter}");
    let release: () => void = () => undefined;
    const real = vi.mocked(client.pick).getMockImplementation()!;
    vi.mocked(client.pick).mockImplementationOnce((choice, seen) => new Promise((done) => (release = () => done(real(choice, seen)))));
    await user.click(await within(dialog).findByRole("button", { name: "Apply" }, { timeout: 5000 }));
    expect(within(dialog).getByRole("button", { name: "Save" })).toBeDisabled();
    expect(within(dialog).getByRole("button", { name: "Cancel" })).toBeEnabled();
    await act(async () => release());
    expect(await screen.findByText("Theme: Linen Warm.")).toBeInTheDocument();
    expect(saves).toEqual([]);
    expect(picks).toEqual([{ theme: "linen-warm" }]);
  });

  it("drops a read it gave up on, even when no later read replaces it", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const { user, button, list } = setup();
      await user.click(button);
      await screen.findByRole("option", { name: "Quay Night" });
      const real = list.getMockImplementation()!;
      let release: () => void = () => undefined;
      list.mockImplementationOnce(() => new Promise((done) => (release = () => void real().then((got) => done({ ...got, themes: [] })))));
      await act(async () => vi.advanceTimersByTime(3000));
      await user.keyboard("{Escape}");
      await act(async () => vi.advanceTimersByTime(10_000));
      await act(async () => release());
      list.mockImplementation(() => new Promise(() => undefined));
      await user.click(button);
      expect(await screen.findByRole("option", { name: /^Quay Night/ })).toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });
});
