import { act, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { singleKey } from "../shell/keys";
import type { BoardThemes } from "../api/generated/BoardThemes";
import type { ThemePick } from "../api/generated/ThemePick";
import type { ThemeChoice, ThemeClient } from "../api/themes";
import type { ThemePainter } from "./paint";
import type { Prefs, PrefsPatch } from "./prefs";
import { BUILTIN_THEMES } from "./builtins";
import { ThemePicker, TOAST_MS } from "./ThemePicker";

const PREFS: Prefs = { theme: "dark", density: "comfortable", skin: "dispatch", layout: null, labels: false };

const NIGHT = {
  id: "quay-night",
  name: "Quay Night",
  updatedAt: "2026-12-01T00:00:00Z",
  file: { version: 1, name: "Quay Night", appearance: "dark" as const, canvas: "#101820", accent: "#4ea1e8" },
};

const known = (id: string | null | undefined) => (id && (id === NIGHT.id || BUILTIN_THEMES.some((t) => t.id === id)) ? id : null);

function fakeThemes(start: ThemePick | null, server: ThemePick | null = start) {
  let pick = server;
  const picks: ThemeChoice[] = [];
  const list = vi.fn(
    async (): Promise<BoardThemes> => ({
      version: 1,
      defaultTheme: "dispatch",
      maxThemes: 50,
      builtins: [],
      themes: [NIGHT],
      pick,
      active: { light: known(pick?.light), dark: known(pick?.dark) },
      rev: pick ? "r0" : null,
      discarded: [],
    }),
  );
  const client: ThemeClient = {
    list,
    save: vi.fn(),
    remove: vi.fn(),
    pick: vi.fn(async (choice: ThemeChoice) => {
      picks.push(choice);
      const previous = pick;
      const next = "theme" in choice ? { light: choice.theme, dark: choice.theme } : { light: pick?.light ?? null, dark: pick?.dark ?? null, ...choice };
      pick = next.light === null && next.dark === null ? null : next;
      return { pick, previous, active: { light: pick?.light ?? null, dark: pick?.dark ?? null }, rev: pick ? `r${picks.length}` : null };
    }),
  };
  return { client, picks, list };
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

function Harness({ themes, painter, start = PREFS }: { themes: ThemeClient; painter: ThemePainter; start?: Prefs }) {
  const [open, setOpen] = useState(false);
  const [prefs, setPrefs] = useState(start);
  return (
    <>
      <ThemePicker themes={themes} prefs={prefs} setPrefs={(patch: PrefsPatch) => setPrefs((p) => ({ ...p, ...patch }))} open={open} onOpenChange={setOpen} painter={painter} />
      <span data-testid="mode">{prefs.theme}</span>
      <button type="button">Elsewhere</button>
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
    expect(picks.at(-1)).toEqual({ light: "linen", dark: "linen" });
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
