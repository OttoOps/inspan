import { fireEvent, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { act, useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ThemeClient } from "../api/themes";
import type { Prefs, PrefsPatch } from "../theme/prefs";
import { renderWithStore } from "./harness";
import { setShortcutsOn } from "./shortcuts";
import { TopBar } from "./TopBar";

const DARK: Prefs = { theme: "dark", density: "comfortable", skin: "dispatch", layout: null, labels: false };

class FakeNotification {
  static permission: NotificationPermission = "default";
  static requestPermission = vi.fn(async () => {
    FakeNotification.permission = "granted";
    return FakeNotification.permission;
  });
}

beforeEach(() => {
  FakeNotification.permission = "default";
  FakeNotification.requestPermission.mockClear();
  vi.stubGlobal("Notification", FakeNotification);
});

afterEach(() => {
  vi.unstubAllGlobals();
  setShortcutsOn(true);
});

interface Spies {
  onShortcuts: () => void;
  onSettings: (from: HTMLElement) => void;
  onEditingChange: (editing: boolean) => void;
  onThemesOpen: (open: boolean) => void;
  patches: PrefsPatch[];
  setCanEdit?: (can: boolean) => void;
}

const pending = () => new Promise<never>(() => {});
const THEMES: ThemeClient = { list: pending, save: pending, remove: pending, pick: pending, describe: pending };

function Bar({ spies, canEdit: startEdit = true, settings = true, themes = false, sidebar }: { spies: Spies; canEdit?: boolean; settings?: boolean; themes?: boolean; sidebar?: boolean }) {
  const [prefs, set] = useState(DARK);
  const [canEdit, setCanEdit] = useState(startEdit);
  spies.setCanEdit = setCanEdit;
  const [editing, setEditing] = useState(false);
  return (
    <TopBar
      prefs={prefs}
      setPrefs={(patch) => {
        spies.patches.push(patch);
        set((p) => ({ ...p, ...patch }));
      }}
      canEdit={canEdit}
      editing={editing}
      onEditingChange={(next) => {
        spies.onEditingChange(next);
        setEditing(next);
      }}
      sidebar={sidebar}
      storage={null}
      onShortcuts={spies.onShortcuts}
      onSettings={settings ? spies.onSettings : undefined}
      themes={themes ? THEMES : undefined}
      onThemesOpen={themes ? spies.onThemesOpen : undefined}
    />
  );
}

const items = (menu: HTMLElement) => [...menu.querySelectorAll<HTMLElement>('[role^="menuitem"]')];

function setup(opts: { canEdit?: boolean; settings?: boolean; themes?: boolean; sidebar?: boolean } = {}) {
  const user = userEvent.setup();
  const spies: Spies = { onShortcuts: vi.fn(), onSettings: vi.fn(), onEditingChange: vi.fn(), onThemesOpen: vi.fn(), patches: [] };
  renderWithStore(<Bar spies={spies} {...opts} />);
  const button = screen.getByRole("button", { name: "Menu" });
  const menu = () => screen.getByRole("menu", { name: "Menu" });
  return { user, spies, button, menu };
}

describe("TopBar logo", () => {
  it("carries the version button beside the page heading", () => {
    setup();
    expect(screen.getByRole("button", { name: "Inspan version" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { level: 1, name: "Inspan" })).toBeInTheDocument();
  });

  it("keeps only the heading while the sidebar shows the logo", () => {
    setup({ sidebar: true });
    expect(screen.queryByRole("button", { name: "Inspan version" })).toBeNull();
    expect(screen.getByRole("heading", { level: 1, name: "Inspan" })).toBeInTheDocument();
  });
});

describe("TopBar menu", () => {
  it("keeps every secondary control in one menu, each with its name, role and shortcut", async () => {
    const { user, button, menu } = setup();
    expect(button).toHaveAttribute("aria-haspopup", "menu");
    expect(button).toHaveAttribute("aria-expanded", "false");
    for (const name of ["Edit layout", "Show text labels", "Themes", "Settings", "Keyboard shortcuts", "Notify me"]) {
      expect(screen.queryByRole("button", { name })).toBeNull();
    }
    await user.click(button);
    expect(button).toHaveAttribute("aria-expanded", "true");
    expect(button).toHaveAttribute("aria-controls", menu().id);
    const all = items(menu());
    expect(all.map((el) => el.getAttribute("aria-label"))).toEqual(["Edit layout", "Show text labels", "Theme: Dark. Switch to System", "Notify me", "Settings", "Keyboard shortcuts"]);
    expect(within(menu()).getByRole("menuitemcheckbox", { name: "Edit layout" })).toHaveAttribute("aria-checked", "false");
    expect(within(menu()).getByRole("menuitemcheckbox", { name: "Show text labels" })).toHaveAttribute("aria-checked", "false");
    expect(within(menu()).getByRole("menuitem", { name: "Theme: Dark. Switch to System" })).toHaveAttribute("aria-keyshortcuts", "t");
    expect(within(menu()).getByRole("menuitem", { name: "Keyboard shortcuts" })).toHaveAttribute("aria-keyshortcuts", "?");
    expect(within(menu()).getByRole("menuitem", { name: "Settings" })).toHaveAttribute("aria-haspopup", "dialog");
    expect(within(menu()).getByRole("menuitem", { name: "Notify me" })).toHaveAttribute("title", "Show a browser notification for each new decision while this tab is hidden");
    expect(all[0]).toHaveFocus();
  });

  it("opens from the keyboard on its first or last item, moves with the arrows and returns focus on Escape", async () => {
    const { user, button, menu } = setup();
    button.focus();
    await user.keyboard("{ArrowUp}");
    expect(within(menu()).getByRole("menuitem", { name: "Keyboard shortcuts" })).toHaveFocus();
    await user.keyboard("{ArrowDown}");
    expect(within(menu()).getByRole("menuitemcheckbox", { name: "Edit layout" })).toHaveFocus();
    await user.keyboard("{End}");
    expect(within(menu()).getByRole("menuitem", { name: "Keyboard shortcuts" })).toHaveFocus();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("menu")).toBeNull();
    expect(button).toHaveFocus();
    await user.keyboard("{Enter}");
    expect(within(menu()).getByRole("menuitemcheckbox", { name: "Edit layout" })).toHaveFocus();
    await user.keyboard("s");
    expect(within(menu()).getByRole("menuitemcheckbox", { name: "Show text labels" })).toHaveFocus();
    await user.keyboard("{Escape}");
    await user.keyboard(" ");
    expect(menu()).toBeInTheDocument();
  });

  it("toggles text labels and Edit layout, and closes on a click outside", async () => {
    const { user, button, menu, spies } = setup();
    await user.click(button);
    await user.click(within(menu()).getByRole("menuitemcheckbox", { name: "Show text labels" }));
    expect(spies.patches).toEqual([{ labels: true }]);
    expect(screen.queryByRole("menu")).toBeNull();
    expect(button).toHaveFocus();
    await user.click(button);
    expect(within(menu()).getByRole("menuitemcheckbox", { name: "Show text labels" })).toHaveAttribute("aria-checked", "true");
    await user.click(within(menu()).getByRole("menuitemcheckbox", { name: "Edit layout" }));
    expect(spies.onEditingChange).toHaveBeenCalledWith(true);
    await user.click(button);
    expect(within(menu()).getByRole("menuitemcheckbox", { name: "Edit layout" })).toHaveAttribute("aria-checked", "true");
    await user.click(document.body);
    expect(screen.queryByRole("menu")).toBeNull();
  });

  it("runs t and ? from inside the open menu as it does outside it", async () => {
    const { user, button, menu, spies } = setup();
    await user.click(button);
    await user.keyboard("t");
    expect(spies.patches).toEqual([{ theme: "system" }]);
    expect(button).toHaveFocus();
    await user.click(button);
    expect(within(menu()).getByRole("menuitem", { name: "Theme: System. Switch to Light" })).toBeInTheDocument();
    await user.keyboard("?");
    expect(spies.onShortcuts).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("menu")).toBeNull();
  });

  it("opens Settings with the menu button as the place to return to", async () => {
    const { user, button, menu, spies } = setup();
    await user.click(button);
    await user.click(within(menu()).getByRole("menuitem", { name: "Settings" }));
    expect(spies.onSettings).toHaveBeenCalledWith(button);
  });

  it("asks for notifications once, then reads their state as a disabled item", async () => {
    const { user, button, menu } = setup();
    await user.click(button);
    await user.click(within(menu()).getByRole("menuitem", { name: "Notify me" }));
    expect(FakeNotification.requestPermission).toHaveBeenCalledTimes(1);
    await user.click(button);
    const on = within(menu()).getByRole("menuitem", { name: "Notifications on" });
    expect(on).toHaveAttribute("aria-disabled", "true");
    await user.click(on);
    expect(FakeNotification.requestPermission).toHaveBeenCalledTimes(1);
    expect(menu()).toBeInTheDocument();
  });

  it("leaves out Edit layout, Settings and notifications where they are not offered", async () => {
    vi.unstubAllGlobals();
    Reflect.deleteProperty(window, "Notification");
    const { user, button, menu } = setup({ canEdit: false, settings: false });
    await user.click(button);
    expect(items(menu()).map((el) => el.getAttribute("aria-label"))).toEqual(["Show text labels", "Theme: Dark. Switch to System", "Keyboard shortcuts"]);
  });

  it("leaves t, Shift+T and ? alone inside the menu while single-key shortcuts are off", async () => {
    setShortcutsOn(false);
    const { user, button, menu, spies } = setup({ themes: true });
    await user.click(button);
    expect(within(menu()).getByRole("menuitem", { name: "Themes" })).toHaveAttribute("aria-keyshortcuts", "Shift+T");
    await user.keyboard("t{Shift>}T{/Shift}?");
    expect(spies.patches).toEqual([]);
    expect(spies.onShortcuts).not.toHaveBeenCalled();
    expect(spies.onThemesOpen).not.toHaveBeenCalled();
    expect(menu()).toBeInTheDocument();
  });

  it("closes on Tab and lets focus leave from Menu", async () => {
    const { user, button } = setup();
    await user.click(button);
    await user.tab();
    expect(screen.queryByRole("menu")).toBeNull();
    expect(button).toHaveAttribute("aria-expanded", "false");
    expect(document.activeElement?.closest('[role="menu"]') ?? null).toBeNull();
  });

  it("takes Escape before a page-level Escape handler, such as the theme editor's", async () => {
    const pageEscape = vi.fn();
    document.addEventListener("keydown", pageEscape, true);
    document.documentElement.setAttribute("data-labels", "on");
    try {
      const { user, button, menu } = setup();
      await user.click(button);
      fireEvent.keyDown(items(menu())[0]!, { key: "Escape" });
      expect(screen.queryByRole("menu")).toBeNull();
      expect(button).toHaveFocus();
      expect(pageEscape).not.toHaveBeenCalled();
      fireEvent.keyDown(button, { key: "Escape", repeat: true });
      fireEvent.keyDown(button, { key: "Escape", repeat: true });
      expect(pageEscape).not.toHaveBeenCalled();
      fireEvent.keyUp(button, { key: "Escape" });
      await user.click(button);
      button.focus();
      fireEvent.keyDown(button, { key: "Escape" });
      expect(screen.queryByRole("menu")).toBeNull();
      expect(pageEscape).not.toHaveBeenCalled();
      fireEvent.keyDown(button, { key: "Escape" });
      expect(pageEscape).toHaveBeenCalledTimes(1);
    } finally {
      document.removeEventListener("keydown", pageEscape, true);
      document.documentElement.removeAttribute("data-labels");
    }
  });

  it("closes and returns focus to Menu when the focused item goes away", async () => {
    const { user, button, menu, spies } = setup();
    await user.click(button);
    expect(within(menu()).getByRole("menuitemcheckbox", { name: "Edit layout" })).toHaveFocus();
    act(() => spies.setCanEdit?.(false));
    expect(screen.queryByRole("menu")).toBeNull();
    expect(button).toHaveFocus();
  });

  it("stays open through a re-render while its own button holds focus, so the button's click can close it", async () => {
    const { user, button, menu, spies } = setup();
    await user.click(button);
    button.focus();
    act(() => spies.setCanEdit?.(false));
    expect(menu()).toBeInTheDocument();
    await user.click(button);
    expect(screen.queryByRole("menu")).toBeNull();
  });

  it("moves into the open menu when the same arrow that opened it is pressed again on Menu", async () => {
    const { user, button, menu } = setup();
    button.focus();
    await user.keyboard("{ArrowDown}");
    const first = items(menu())[0]!;
    expect(first).toHaveFocus();
    button.focus();
    await user.keyboard("{ArrowDown}");
    expect(first).toHaveFocus();
    button.focus();
    await user.keyboard("{ArrowUp}");
    expect(items(menu()).at(-1)).toHaveFocus();
  });
});
