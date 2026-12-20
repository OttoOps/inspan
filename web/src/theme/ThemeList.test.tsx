import { readFileSync } from "node:fs";
import { join } from "node:path";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "../api/errors";
import type { StoredTheme } from "../api/generated/StoredTheme";
import type { ThemePick } from "../api/generated/ThemePick";
import type { OpenVsxInstall } from "../api/generated/OpenVsxInstall";
import type { OpenVsxClient, ThemeChoice, ThemeClient, ThemeGuard } from "../api/themes";
import { BUILTIN_THEMES } from "./builtins";
import type { EditTarget } from "./editor";
import { parseJsonc } from "./import/jsonc";
import { READ_GIVE_UP_MS, RETRY_FIRST_MS, RETRY_MAX_MS, retryDelay, ThemeLibrary } from "./library";
import { entryModes, themeEntries } from "./picker";
import { checkTheme } from "./resolve";
import type { ThemePainter } from "./paint";
import type { Prefs } from "./prefs";
import { PrefsContext } from "./PrefsContext";
import type { ThemeFile } from "./schema";
import { ThemeList } from "./ThemeList";
import { ThemePicker } from "./ThemePicker";

const PREFS: Prefs = { theme: "dark", density: "comfortable", skin: "dispatch", layout: null, labels: false };

const NIGHT: StoredTheme = {
  id: "quay-night",
  name: "Quay Night",
  updatedAt: "2026-12-01T00:00:00Z",
  version: "v1",
  file: { version: 1, name: "Quay Night", appearance: "dark", canvas: "#101820", accent: "#4ea1e8" },
};

const MUDDY: StoredTheme = {
  id: "muddy",
  name: "Muddy",
  updatedAt: "2026-12-01T00:00:00Z",
  version: "v1",
  file: { version: 1, name: "Muddy", appearance: "dark", canvas: "#101820", accent: "#4ea1e8", colors: { text: "#121a22" } },
};

function fakeThemes(start: ThemePick | null = null, stored: StoredTheme[] = [NIGHT]) {
  let pick = start;
  let library: StoredTheme[] = stored;
  let clock = 0;
  const known = (id: string | null | undefined) => (id && (library.some((t) => t.id === id) || BUILTIN_THEMES.some((t) => t.id === id)) ? id : null);
  const active = () => ({ light: known(pick?.light), dark: known(pick?.dark) });
  const picks: ThemeChoice[] = [];
  const saves: { id: string; file: ThemeFile; guard: ThemeGuard | undefined }[] = [];
  const removes: { id: string; guard: ThemeGuard | undefined }[] = [];
  const client: ThemeClient = {
    list: vi.fn(async () => ({ version: 1, defaultTheme: "dispatch", maxThemes: 50, builtins: [], themes: library, pick, active: active(), rev: null, discarded: [] })),
    save: vi.fn(async (id: string, file: unknown, guard?: ThemeGuard) => {
      saves.push({ id, file: file as ThemeFile, guard });
      clock += 1;
      const theme = { id, name: (file as ThemeFile).name, file: file as ThemeFile, updatedAt: "2026-12-09T00:00:00Z", version: `v${clock + 1}` };
      library = [...library.filter((t) => t.id !== id), theme];
      return { theme, active: active(), rev: null };
    }),
    remove: vi.fn(async (id: string, guard?: ThemeGuard) => {
      removes.push({ id, guard });
      if (pick?.light === id || pick?.dark === id) throw new ApiError("http", `"${id}" is the board's picked theme; pick another theme before deleting it`, 400, null);
      library = library.filter((t) => t.id !== id);
      return { deleted: id, active: active(), rev: null };
    }),
    pick: vi.fn(async (choice: ThemeChoice) => {
      picks.push(choice);
      const previous = pick;
      const next = "theme" in choice ? { light: choice.theme, dark: choice.theme } : { light: pick?.light ?? null, dark: pick?.dark ?? null, ...choice };
      pick = next.light === null && next.dark === null ? null : next;
      return { pick, previous, active: active(), rev: null };
    }),
    describe: vi.fn(async () => ({})),
  };
  return { client, picks, saves, removes };
}

function stale(pick: ThemePick | null, rev: string | null = null): ApiError {
  const active = { light: pick?.light ?? null, dark: pick?.dark ?? null };
  const error = "a newer theme pick from this page reached the board first; the board keeps that pick";
  return new ApiError("http", error, 409, { error, pick, active, rev });
}

function fakePainter(): ThemePainter {
  return { preview: () => undefined, restore: () => undefined, hold: () => undefined, release: () => undefined, commit: async () => undefined };
}

function Host({ library, picker = false, openVsx }: { library: ThemeLibrary; picker?: boolean; openVsx?: OpenVsxClient }) {
  const [prefs, setPrefs] = useState(PREFS);
  const [open, setOpen] = useState(false);
  return (
    <PrefsContext.Provider value={{ prefs, setPrefs: (patch) => setPrefs((p) => ({ ...p, ...patch })) }}>
      {picker ? <ThemePicker themes={library.client} library={library} prefs={prefs} setPrefs={() => undefined} open={open} onOpenChange={setOpen} painter={fakePainter()} /> : null}
      <ThemeList library={library} openVsx={openVsx} active painter={fakePainter()}>
        {(suspended) => <p data-suspended={suspended ? "" : undefined}>Import controls</p>}
      </ThemeList>
    </PrefsContext.Provider>
  );
}

function expand(section: string) {
  fireEvent.click(screen.getByRole("heading", { name: section }).closest("summary")!);
}

function setup(start: ThemePick | null = null, picker = false, stored?: StoredTheme[], openVsx?: OpenVsxClient) {
  const user = userEvent.setup();
  const fake = fakeThemes(start, stored);
  const library = new ThemeLibrary(fake.client);
  render(<Host library={library} picker={picker} openVsx={openVsx} />);
  expand("Your themes");
  expand("Built-in themes");
  return { user, library, ...fake };
}

const group = (name: string) => screen.getByRole("list", { name });
const row = (name: string) => screen.getByText(name, { selector: ".tl-name" }).closest("li")!;
const choose = async (name: string) => fireEvent.click((await screen.findByText(name, { selector: ".tl-name" })).closest("summary")!);

afterEach(() => {
  for (const el of document.head.querySelectorAll('link[rel="stylesheet"]')) el.remove();
});

describe("ThemeList", () => {
  it("lists your themes and the built-ins apart, with previews and the modes each sets", async () => {
    setup();
    await screen.findByRole("list", { name: "Your themes" });
    expect(within(group("Your themes")).getAllByRole("listitem").map((li) => li.dataset.themeKey)).toEqual(["theme:quay-night"]);
    expect(within(group("Built-in themes")).getAllByRole("listitem").map((li) => li.dataset.themeKey)).toEqual(["default", ...BUILTIN_THEMES.map((t) => `theme:${t.id}`)]);
    expect(row("Quay Night")).toHaveTextContent("Dark");
    expect(row("Linen")).toHaveTextContent("Light and dark");
    expect(row("Default")).toHaveTextContent("Follows layout (Dispatch)");
    expect(screen.getByText("Default follows each person’s layout. Yours is Dispatch.")).toBeVisible();
    expect(row("Quay Night").querySelector(".tp-wire")).not.toBeNull();
    expect(screen.getByText("Import controls")).not.toBeVisible();
    expand("Import a theme");
    expect(screen.getByText("Import controls")).toBeVisible();
  });

  it("marks the current theme, or each mode's theme of a pair", async () => {
    setup({ light: "linen", dark: "quay-night" });
    await waitFor(() => expect(row("Quay Night")).toHaveTextContent("Current for dark mode"));
    expect(row("Linen")).toHaveTextContent("Current for light mode");
    expect(row("Fjord")).not.toHaveTextContent("Current");
    expect(screen.queryByText(/Default follows each person/)).toBeNull();
  });

  it("applies a theme to both modes, marks it, and Undo puts the old pick back", async () => {
    const { user, picks } = setup({ light: "linen", dark: "linen" });
    await waitFor(() => expect(row("Linen")).toHaveTextContent("Current"));
    expect(row("Linen")).not.toHaveTextContent("Current for");
    await choose("Linen");
    expect(screen.getByRole("button", { name: "Apply Linen" })).toBeDisabled();
    await user.click(screen.getByRole("button", { name: "Apply Quay Night" }));
    expect(await screen.findByRole("status")).toHaveTextContent("Theme: Quay Night.");
    expect(row("Quay Night")).toHaveTextContent("Current");
    expect(row("Linen")).not.toHaveTextContent("Current");
    await user.click(screen.getByRole("button", { name: "Undo" }));
    await screen.findByText("Restored the previous theme.");
    expect(picks).toEqual([{ theme: "quay-night" }, { light: "linen", dark: "linen" }]);
    expect(row("Linen")).toHaveTextContent("Current");
  });

  it("applies a theme to one mode of a pair", async () => {
    const { user, picks } = setup({ light: "linen", dark: "linen" });
    await screen.findByRole("list", { name: "Your themes" });
    await user.click(screen.getByRole("radio", { name: "Dark" }));
    const apply = screen.getByRole("button", { name: "Apply to Dark, Quay Night" });
    expect(apply).toHaveTextContent("Apply to Dark");
    await user.click(apply);
    expect(await screen.findByRole("status")).toHaveTextContent("Dark theme: Quay Night.");
    expect(picks).toEqual([{ dark: "quay-night" }]);
    expect(apply.closest("li")).toHaveTextContent("Current for dark mode");
    await choose("Linen");
    expect(screen.getByRole("button", { name: "Apply to Dark, Linen" }).closest("li")).toHaveTextContent("Current for light mode");
    expect(apply).toBeDisabled();
  });

  it("says so when a pick fails", async () => {
    const { user, client } = setup();
    await screen.findByRole("list", { name: "Your themes" });
    vi.mocked(client.pick).mockRejectedValueOnce(new ApiError("http", "the board is busy", 503, null));
    await choose("Fjord");
    await user.click(screen.getByRole("button", { name: "Apply Fjord" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not switch the theme: the board is busy");
  });

  it("edits a stored theme in place, applies it, and goes back to the list", async () => {
    const { user, saves, picks } = setup();
    expand("Import a theme");
    await screen.findByRole("list", { name: "Your themes" });
    await user.click(screen.getByRole("button", { name: "Edit Quay Night" }));
    const dialog = screen.getByRole("dialog", { name: "Edit Quay Night" });
    expect(screen.getByText("Import controls")).not.toBeVisible();
    expect(screen.getByText("Import controls")).toHaveAttribute("data-suspended");
    const name = within(dialog).getByRole("textbox", { name: "Name" });
    await user.clear(name);
    await user.type(name, "Quay Dusk");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(await screen.findByRole("status")).toHaveTextContent("Theme: Quay Dusk, saved to your themes.");
    expect(saves).toEqual([{ id: "quay-night", file: { ...NIGHT.file, name: "Quay Dusk" }, guard: { version: "v1" } }]);
    expect(picks).toEqual([{ theme: "quay-night" }]);
    expect(row("Quay Dusk")).toHaveTextContent("Current");
    expect(screen.getByRole("button", { name: "Edit Quay Dusk" })).toHaveFocus();
    expect(screen.getByText("Import controls")).toBeVisible();
  });

  it("customizes a built-in as a copy in your themes", async () => {
    const { user, saves } = setup();
    await screen.findByRole("list", { name: "Your themes" });
    await choose("Linen");
    await user.click(screen.getByRole("button", { name: "Customize Linen" }));
    const dialog = screen.getByRole("dialog", { name: "Customize Linen" });
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    await screen.findByText("Theme: Linen copy, saved to your themes.");
    expect(saves.map((s) => [s.id, s.guard])).toEqual([["linen-copy", { create: true }]]);
    await choose("Linen copy");
    expect(within(group("Your themes")).getByRole("button", { name: "Apply Linen copy" })).toBeDisabled();
  });

  it("cancels an edit and puts focus back on its button", async () => {
    const { user, saves } = setup();
    await screen.findByRole("list", { name: "Your themes" });
    await choose("Fjord");
    await user.click(screen.getByRole("button", { name: "Customize Fjord" }));
    await user.click(within(screen.getByRole("dialog", { name: "Customize Fjord" })).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.getByRole("button", { name: "Customize Fjord" })).toHaveFocus();
    expect(saves).toEqual([]);
  });

  it("deletes a stored theme, and Undo saves it back", async () => {
    const { user, removes, saves } = setup();
    await screen.findByRole("list", { name: "Your themes" });
    await user.click(screen.getByRole("button", { name: "Delete Quay Night" }));
    expect(await screen.findByRole("status")).toHaveTextContent("Deleted Quay Night.");
    expect(removes).toEqual([{ id: "quay-night", guard: { version: "v1" } }]);
    expect(screen.queryByRole("list", { name: "Your themes" })).toBeNull();
    expect(screen.getByText(/No themes of your own yet/)).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Your themes" })).toHaveFocus();
    await user.click(screen.getByRole("button", { name: "Undo" }));
    await screen.findByText("Restored the previous theme.");
    expect(saves).toEqual([{ id: "quay-night", file: NIGHT.file, guard: { create: true } }]);
    expect(within(group("Your themes")).getByRole("button", { name: "Delete Quay Night" })).toBeInTheDocument();
  });

  it("asks before deleting a theme that could not be saved back, and offers no Undo", async () => {
    expect(checkTheme(MUDDY.id, MUDDY.file, []).ok).toBe(false);
    const { user, removes } = setup(null, false, [NIGHT, MUDDY]);
    await choose("Muddy");
    await screen.findByRole("button", { name: "Apply Muddy" });
    screen.getByRole("button", { name: "Delete Muddy" }).focus();
    await user.keyboard("{Enter}");
    expect(removes).toEqual([]);
    expect(screen.getByRole("alert")).toHaveTextContent("Muddy no longer passes the board's checks, so Undo cannot bring it back.");
    expect(screen.getByRole("button", { name: "Keep Muddy" })).toHaveFocus();
    await user.keyboard("{Enter}{Enter}{Enter}{Enter}");
    expect(removes).toEqual([]);
    await user.click(screen.getByRole("button", { name: "Keep Muddy" }));
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.getByRole("button", { name: "Delete Muddy" })).toHaveFocus();
    await user.click(screen.getByRole("button", { name: "Delete Muddy" }));
    await user.click(screen.getByRole("button", { name: "Delete Muddy for good" }));
    expect(await screen.findByRole("status")).toHaveTextContent("Deleted Muddy. It no longer passes the board's checks, so it cannot be restored.");
    expect(removes.map((r) => r.id)).toEqual(["muddy"]);
    expect(screen.queryByRole("button", { name: "Undo" })).toBeNull();
  });

  it("asks in the editor too before deleting a theme that could not be saved back", async () => {
    const { user, removes } = setup(null, false, [NIGHT, MUDDY]);
    await choose("Muddy");
    await user.click(await screen.findByRole("button", { name: "Edit Muddy" }));
    const dialog = screen.getByRole("dialog", { name: "Edit Muddy" });
    within(dialog).getByRole("button", { name: "Delete" }).focus();
    await user.keyboard("{Enter}");
    expect(removes).toEqual([]);
    expect(within(dialog).getByRole("alert")).toHaveTextContent("Muddy no longer passes the board's checks, so Undo cannot bring it back.");
    expect(within(dialog).getByRole("button", { name: "Keep it" })).toHaveFocus();
    await user.keyboard("{Enter}{Enter}{Enter}{Enter}");
    expect(removes).toEqual([]);
    await user.click(within(dialog).getByRole("button", { name: "Keep it" }));
    expect(within(dialog).getByRole("button", { name: "Delete" })).toHaveFocus();
    await user.click(within(dialog).getByRole("button", { name: "Delete" }));
    await user.click(within(dialog).getByRole("button", { name: "Delete for good" }));
    expect(await screen.findByRole("status")).toHaveTextContent("Deleted Muddy. It no longer passes the board's checks, so it cannot be restored.");
    expect(removes.map((r) => r.id)).toEqual(["muddy"]);
  });

  it("asks before saving over a theme that could not be saved back", async () => {
    const { user, saves } = setup(null, false, [NIGHT, MUDDY]);
    await choose("Muddy");
    await user.click(await screen.findByRole("button", { name: "Edit Muddy" }));
    const dialog = screen.getByRole("dialog", { name: "Edit Muddy" });
    await user.click(within(dialog).getByRole("button", { name: "Remove the text override" }));
    within(dialog).getByRole("button", { name: "Save" }).focus();
    await user.keyboard("{Enter}");
    expect(saves).toEqual([]);
    expect(within(dialog).getByRole("alert")).toHaveTextContent("The saved Muddy no longer passes the board's checks, so Undo cannot bring it back after you save over it.");
    expect(within(dialog).getByRole("button", { name: "Keep editing" })).toHaveFocus();
    await user.keyboard("{Enter}{Enter}{Enter}{Enter}");
    expect(saves).toEqual([]);
    await user.click(within(dialog).getByRole("button", { name: "Keep editing" }));
    expect(within(dialog).getByRole("button", { name: "Save" })).toHaveFocus();
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    await user.click(within(dialog).getByRole("button", { name: "Save over it" }));
    expect(await screen.findByRole("status")).toHaveTextContent("Theme: Muddy, saved to your themes. The earlier version no longer passes the board's checks, so Undo cannot bring it back.");
    expect(saves.map((x) => x.id)).toEqual(["muddy"]);
  });

  it("reloads the board's pick when a delete answers after a newer pick", async () => {
    const fake = fakeThemes(null, [NIGHT, MUDDY]);
    const library = new ThemeLibrary(fake.client);
    await library.load();
    const real = vi.mocked(fake.client.remove).getMockImplementation()!;
    let land = () => undefined as void;
    vi.mocked(fake.client.remove).mockImplementationOnce((id, guard) =>
      real(id, guard).then((v) => new Promise((resolve) => (land = () => resolve(v)))),
    );
    const removing = library.writer.remove("muddy");
    await waitFor(() => expect(fake.removes).toHaveLength(1));
    await library.pick({ theme: "quay-night" }, fakePainter());
    land();
    const lists = vi.mocked(fake.client.list).mock.calls.length;
    await library.deleted(await removing, MUDDY.file as ThemeFile, fakePainter());
    await waitFor(() => expect(vi.mocked(fake.client.list).mock.calls.length).toBe(lists + 1));
    expect(library.snapshot().active).toEqual({ light: "quay-night", dark: "quay-night" });
  });

  it("reloads the board's pick when a save answers after a newer pick and its apply fails", async () => {
    const fake = fakeThemes({ light: "fjord", dark: "fjord" }, [NIGHT]);
    const library = new ThemeLibrary(fake.client);
    await library.load();
    const real = vi.mocked(fake.client.save).getMockImplementation()!;
    let land = () => undefined as void;
    vi.mocked(fake.client.save).mockImplementationOnce((id, file, guard) => real(id, file, guard).then((v) => new Promise((resolve) => (land = () => resolve(v)))));
    const saving = library.writer.save(NIGHT.id, NIGHT.file, { version: NIGHT.version });
    await waitFor(() => expect(fake.saves).toHaveLength(1));
    await library.pick({ theme: "quay-night" }, fakePainter());
    land();
    const saved = await saving;
    expect(saved.active).toEqual({ light: "fjord", dark: "fjord" });
    vi.mocked(fake.client.pick).mockRejectedValueOnce(new ApiError("http", "the theme changed since it was read", 409, null));
    const lists = vi.mocked(fake.client.list).mock.calls.length;
    const edited: EditTarget = { id: NIGHT.id, version: NIGHT.version, baseName: NIGHT.name, file: NIGHT.file as ThemeFile, seeded: false };
    const notice = await library.saved(saved, edited, "both", fakePainter(), true);
    expect(notice.fail).toBe(true);
    await waitFor(() => expect(vi.mocked(fake.client.list).mock.calls.length).toBe(lists + 1));
    expect(library.snapshot().active).toEqual({ light: "quay-night", dark: "quay-night" });
  });

  it("lets go of the editor's preview when the tab is hidden during a save", async () => {
    const user = userEvent.setup();
    const fake = fakeThemes();
    vi.mocked(fake.client.save).mockImplementationOnce(() => new Promise(() => undefined));
    const log: string[] = [];
    const painter: ThemePainter = { ...fakePainter(), preview: () => void log.push("preview"), restore: () => void log.push("restore") };
    const library = new ThemeLibrary(fake.client);
    const { rerender } = render(<ThemeList library={library} active painter={painter} />);
    expand("Built-in themes");
    await choose("Fjord");
    await user.click(await screen.findByRole("button", { name: "Customize Fjord" }));
    await user.click(within(screen.getByRole("dialog", { name: "Customize Fjord" })).getByRole("button", { name: "Save" }));
    log.length = 0;
    rerender(<ThemeList library={library} active={false} painter={painter} />);
    expect(log).toEqual(["restore"]);
    expect(screen.getByRole("dialog", { name: "Customize Fjord", hidden: true })).toBeInTheDocument();
    log.length = 0;
    rerender(<ThemeList library={library} active painter={painter} />);
    expect(log).toEqual(["preview"]);
  });

  it("shows the board's refusal to delete the picked theme", async () => {
    const { user } = setup({ light: "quay-night", dark: "quay-night" });
    await screen.findByRole("list", { name: "Your themes" });
    await user.click(screen.getByRole("button", { name: "Delete Quay Night" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(`Could not delete Quay Night: "quay-night" is the board's picked theme; pick another theme before deleting it`);
    expect(row("Quay Night")).toBeInTheDocument();
  });

  it("exports a stored or built-in theme as its JSON file, but not a layout's own colors", async () => {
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
      const { user } = setup();
      await screen.findByRole("list", { name: "Your themes" });
      await user.click(screen.getByRole("button", { name: "Export Quay Night" }));
      await choose("Fjord");
      await user.click(screen.getByRole("button", { name: "Export Fjord" }));
      expect(names).toEqual(["quay-night.json", "fjord.json"]);
      expect(JSON.parse(await created[0]!.text())).toEqual(NIGHT.file);
      expect(screen.queryByRole("button", { name: "Export Dispatch" })).toBeNull();
      expect(screen.queryByRole("button", { name: "Export Default" })).toBeNull();
    } finally {
      url.mockRestore();
      revoke.mockRestore();
      click.mockRestore();
    }
  });

  it("retries a list that failed to load", async () => {
    const user = userEvent.setup();
    const fake = fakeThemes();
    vi.mocked(fake.client.list).mockRejectedValueOnce(new Error("store is busy"));
    render(<Host library={new ThemeLibrary(fake.client)} />);
    expand("Your themes");
    expect(await screen.findByText(/Could not load your themes: store is busy/)).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Retry" }));
    expect(await screen.findByRole("button", { name: "Apply Quay Night" })).toBeInTheDocument();
  });

  it("shares its state with the top-bar picker both ways", async () => {
    const { user, client } = setup(null, true);
    await screen.findByRole("list", { name: "Your themes" });
    await user.click(screen.getByRole("button", { name: "Apply Quay Night" }));
    await screen.findByText("Theme: Quay Night.");
    vi.mocked(client.list).mockImplementation(() => new Promise(() => undefined));
    await user.click(screen.getByRole("button", { name: "Themes" }));
    expect(screen.getByRole("option", { name: /Quay Night.*current/ })).toBeInTheDocument();
    await user.click(screen.getByRole("option", { name: "Fjord" }));
    await waitFor(() => expect(row("Fjord")).toHaveTextContent("Current"));
    expect(row("Quay Night")).not.toHaveTextContent("Current");
  });

  it("badges only the modes a theme sets colors for", () => {
    const file = { version: 1 as const, name: "Hollow", appearance: "dark" as const, canvas: "#101820", accent: "#4ea1e8" };
    const modes = (f: ThemeFile) => entryModes(themeEntries("dispatch", [{ ...NIGHT, id: "hollow", file: f }]).find((e) => e.id === "hollow")!);
    expect(modes({ ...file, variants: { light: {} } })).toEqual(["dark"]);
    expect(modes({ ...file, variants: { light: { colors: {} } } })).toEqual(["dark"]);
    expect(modes({ ...file, variants: { light: { canvas: "#f4f1ea" } } })).toEqual(["light", "dark"]);
  });

  it("marks the board's pick from the list even when its stylesheet does not load", async () => {
    const fake = fakeThemes({ light: "fjord", dark: "fjord" });
    const real = vi.mocked(fake.client.list).getMockImplementation()!;
    vi.mocked(fake.client.list).mockImplementation(async () => ({ ...(await real()), rev: "r9" }));
    const library = new ThemeLibrary(fake.client);
    await library.load();
    expect(library.snapshot().active).toEqual({ light: "fjord", dark: "fjord" });
  });

  it("sends picks to the board one at a time and keeps the newest", async () => {
    const fake = fakeThemes();
    const library = new ThemeLibrary(fake.client);
    const real = vi.mocked(fake.client.pick).getMockImplementation()!;
    let late = () => undefined as void;
    vi.mocked(fake.client.pick).mockImplementationOnce((choice) => real(choice).then((v) => new Promise((resolve) => (late = () => resolve(v)))));
    const first = library.pick({ theme: "fjord" }, fakePainter());
    const second = library.pick({ theme: "quay-night" }, fakePainter());
    await waitFor(() => expect(fake.picks).toHaveLength(1));
    await new Promise((r) => setTimeout(r, 20));
    expect(fake.picks).toEqual([{ theme: "fjord" }]);
    late();
    await Promise.all([first, second]);
    expect(fake.picks).toEqual([{ theme: "fjord" }, { theme: "quay-night" }]);
    expect(library.snapshot().active).toEqual({ light: "quay-night", dark: "quay-night" });
  });

  it("shows the board's pick when the board refuses a pick a newer one beat", async () => {
    const fake = fakeThemes({ light: "fjord", dark: "fjord" });
    const mine = new ThemeLibrary(fake.client);
    const other = new ThemeLibrary(fake.client);
    await mine.load();
    let refuse = () => undefined as void;
    vi.mocked(fake.client.pick).mockImplementationOnce((choice) => {
      fake.picks.push(choice);
      return new Promise((_, reject) => (refuse = () => reject(stale({ light: "quay-night", dark: "quay-night" }))));
    });
    const entry = themeEntries("dispatch", [NIGHT]).find((e) => e.id === "linen")!;
    const applying = mine.apply(entry, "both", fakePainter(), true, "fjord");
    await waitFor(() => expect(fake.picks).toHaveLength(1));
    await other.pick({ theme: "quay-night" }, fakePainter());
    const lists = vi.mocked(fake.client.list).mock.calls.length;
    refuse();
    const notice = await applying;
    expect(notice).toMatchObject({ ok: false, fail: true, text: expect.stringContaining("a newer theme pick from this page reached the board first") });
    expect(mine.snapshot().active).toEqual({ light: "quay-night", dark: "quay-night" });
    await new Promise((r) => setTimeout(r, 20));
    expect(vi.mocked(fake.client.list).mock.calls.length).toBe(lists);
  });

  it("reloads the board's pick after a refusal when a newer pick of its own follows", async () => {
    const fake = fakeThemes({ light: "fjord", dark: "fjord" });
    const library = new ThemeLibrary(fake.client);
    await library.load();
    let refuse = () => undefined as void;
    vi.mocked(fake.client.pick).mockImplementationOnce((choice) => {
      fake.picks.push(choice);
      return new Promise((_, reject) => (refuse = () => reject(stale({ light: "linen", dark: "linen" }))));
    });
    const first = library.pick({ theme: "linen" }, fakePainter()).catch((e: unknown) => e);
    const second = library.pick({ theme: "quay-night" }, fakePainter());
    await waitFor(() => expect(fake.picks).toHaveLength(1));
    const lists = vi.mocked(fake.client.list).mock.calls.length;
    refuse();
    expect(await first).toBeInstanceOf(ApiError);
    await second;
    expect(fake.picks).toEqual([{ theme: "linen" }, { theme: "quay-night" }]);
    await waitFor(() => expect(vi.mocked(fake.client.list).mock.calls.length).toBe(lists + 1));
    expect(library.snapshot().active).toEqual({ light: "quay-night", dark: "quay-night" });
  });

  it("reads the board again when the refused pick's stylesheet does not load", async () => {
    const fake = fakeThemes({ light: "fjord", dark: "fjord" });
    const library = new ThemeLibrary(fake.client);
    await library.load();
    vi.mocked(fake.client.pick).mockRejectedValueOnce(stale({ light: "quay-night", dark: "quay-night" }, "r7"));
    const lists = vi.mocked(fake.client.list).mock.calls.length;
    await expect(library.pick({ theme: "linen" }, fakePainter())).rejects.toBeInstanceOf(ApiError);
    expect(library.snapshot().active).toEqual({ light: "quay-night", dark: "quay-night" });
    const link = document.head.querySelector<HTMLLinkElement>('link[href="/api/board/theme.css?rev=r7"]')!;
    expect(link).not.toBeNull();
    link.dispatchEvent(new Event("error"));
    await waitFor(() => expect(vi.mocked(fake.client.list).mock.calls.length).toBe(lists + 1));
    expect(document.head.querySelector('link[href="/api/board/theme.css?rev=r7"]')).toBeNull();
  });

  it("reads the board one recovery at a time and paints only the newest read", async () => {
    const fake = fakeThemes({ light: "fjord", dark: "fjord" });
    const library = new ThemeLibrary(fake.client);
    await library.load();
    const real = vi.mocked(fake.client.list).getMockImplementation()!;
    let answer = () => undefined as void;
    vi.mocked(fake.client.list).mockImplementationOnce(() => real().then((v) => new Promise((resolve) => (answer = () => resolve(v)))));
    const shown: (string | null)[] = [];
    library.subscribe(() => shown.push(library.snapshot().active.dark));
    const lists = () => vi.mocked(fake.client.list).mock.calls.length;
    const before = lists();
    await fake.client.pick({ theme: "linen" });
    const first = library.repaint();
    await fake.client.pick({ theme: "quay-night" });
    const second = library.repaint();
    expect(lists()).toBe(before + 1);
    answer();
    await Promise.all([first, second]);
    await waitFor(() => expect(lists()).toBe(before + 2));
    await waitFor(() => expect(library.snapshot().active).toEqual({ light: "quay-night", dark: "quay-night" }));
    expect(shown).not.toContain("linen");
  });

  it("keeps the board's pick from a late answer over an older load", async () => {
    const fake = fakeThemes({ light: "fjord", dark: "fjord" });
    const library = new ThemeLibrary(fake.client);
    await library.load();
    const realPick = vi.mocked(fake.client.pick).getMockImplementation()!;
    const realList = vi.mocked(fake.client.list).getMockImplementation()!;
    let late = () => undefined as void;
    vi.mocked(fake.client.pick).mockImplementationOnce(async (choice, _versions, landed) => {
      fake.picks.push(choice);
      if (landed) late = landed;
      throw new ApiError("network", "The board could not reach inspan.", 0, null);
    });
    const lists = () => vi.mocked(fake.client.list).mock.calls.length;
    const before = lists();
    await library.pick({ theme: "linen" }, fakePainter()).catch(() => null);
    await waitFor(() => expect(lists()).toBe(before + 1));
    let release = () => undefined as void;
    vi.mocked(fake.client.list).mockImplementationOnce(() => realList().then((v) => new Promise((resolve) => (release = () => resolve(v)))));
    const loading = library.load();
    await realPick({ theme: "linen" });
    late();
    await waitFor(() => expect(library.snapshot().active).toEqual({ light: "linen", dark: "linen" }));
    release();
    await loading;
    await new Promise((r) => setTimeout(r, 20));
    expect(library.snapshot().active).toEqual({ light: "linen", dark: "linen" });
  });

  it("keeps a newer load's pick over a recovery read that answers after it", async () => {
    const fake = fakeThemes({ light: "fjord", dark: "fjord" });
    const library = new ThemeLibrary(fake.client);
    await library.load();
    const realList = vi.mocked(fake.client.list).getMockImplementation()!;
    let release = () => undefined as void;
    vi.mocked(fake.client.list).mockImplementationOnce(() => realList().then((v) => new Promise((resolve) => (release = () => resolve(v)))));
    const recovering = library.repaint();
    await fake.client.pick({ theme: "quay-night" });
    await library.load();
    expect(library.snapshot().active).toEqual({ light: "quay-night", dark: "quay-night" });
    release();
    await recovering;
    expect(library.snapshot().active).toEqual({ light: "quay-night", dark: "quay-night" });
  });

  it("keeps a recovery read's pick over an older load that answers after it", async () => {
    const fake = fakeThemes({ light: "fjord", dark: "fjord" });
    const library = new ThemeLibrary(fake.client);
    await library.load();
    const realList = vi.mocked(fake.client.list).getMockImplementation()!;
    let release = () => undefined as void;
    vi.mocked(fake.client.list).mockImplementationOnce(() => realList().then((v) => new Promise((resolve) => (release = () => resolve(v)))));
    const loading = library.load();
    await fake.client.pick({ theme: "quay-night" });
    await library.repaint();
    expect(library.snapshot().active).toEqual({ light: "quay-night", dark: "quay-night" });
    release();
    await loading;
    expect(library.snapshot().active).toEqual({ light: "quay-night", dark: "quay-night" });
    expect(library.snapshot().loadError).toBe("");
  });

  it("drops the error of a load that a newer recovery read overtook", async () => {
    const fake = fakeThemes({ light: "fjord", dark: "fjord" });
    const library = new ThemeLibrary(fake.client);
    await library.load();
    let fail = () => undefined as void;
    vi.mocked(fake.client.list).mockImplementationOnce(
      () => new Promise((_, reject) => (fail = () => reject(new ApiError("network", "The board could not reach inspan.", 0, null)))),
    );
    const loading = library.load();
    await fake.client.pick({ theme: "quay-night" });
    await library.repaint();
    fail();
    await loading;
    expect(library.snapshot().loadError).toBe("");
    expect(library.snapshot().active).toEqual({ light: "quay-night", dark: "quay-night" });
  });

  it("clears a load's error once a recovery read sent after it succeeds", async () => {
    const fake = fakeThemes({ light: "fjord", dark: "fjord" });
    const library = new ThemeLibrary(fake.client);
    await library.load();
    vi.mocked(fake.client.list).mockRejectedValueOnce(new ApiError("network", "The board could not reach inspan.", 0, null));
    await library.load();
    expect(library.snapshot().loadError).not.toBe("");
    await fake.client.pick({ theme: "quay-night" });
    await library.repaint();
    expect(library.snapshot().loadError).toBe("");
    expect(library.snapshot().active).toEqual({ light: "quay-night", dark: "quay-night" });
  });

  it("keeps the error of a load sent after a recovery read that succeeds", async () => {
    const fake = fakeThemes({ light: "fjord", dark: "fjord" });
    const library = new ThemeLibrary(fake.client);
    await library.load();
    const realList = vi.mocked(fake.client.list).getMockImplementation()!;
    let release = () => undefined as void;
    vi.mocked(fake.client.list).mockImplementationOnce(() => realList().then((v) => new Promise((resolve) => (release = () => resolve(v)))));
    const recovering = library.repaint();
    vi.mocked(fake.client.list).mockRejectedValueOnce(new ApiError("network", "The board could not reach inspan.", 0, null));
    await library.load();
    release();
    await recovering;
    expect(library.snapshot().loadError).toBe("The board could not reach inspan.");
  });

  it("does not hold the next recovery behind a stylesheet that never loads", async () => {
    const fake = fakeThemes({ light: "fjord", dark: "fjord" });
    const library = new ThemeLibrary(fake.client);
    await library.load();
    const real = vi.mocked(fake.client.list).getMockImplementation()!;
    vi.mocked(fake.client.list).mockImplementationOnce(async () => ({ ...(await real()), rev: "stalled" }));
    const done = await Promise.race([library.repaint().then(() => true), new Promise<boolean>((r) => setTimeout(() => r(false), 50))]);
    expect(done).toBe(true);
    await fake.client.pick({ theme: "quay-night" });
    await library.repaint();
    expect(library.snapshot().active).toEqual({ light: "quay-night", dark: "quay-night" });
    document.head.querySelectorAll('link[href*="rev=stalled"]').forEach((l) => l.remove());
  });

  it("gives up on a recovery read the board does not answer so the next one runs", async () => {
    const fake = fakeThemes({ light: "fjord", dark: "fjord" });
    const library = new ThemeLibrary(fake.client);
    await library.load();
    vi.useFakeTimers();
    try {
      vi.mocked(fake.client.list).mockImplementationOnce(() => new Promise(() => undefined));
      const stuck = library.repaint();
      const signal = vi.mocked(fake.client.list).mock.lastCall?.[0]?.signal;
      await fake.client.pick({ theme: "quay-night" });
      void library.repaint();
      expect(signal?.aborted).toBe(false);
      await vi.advanceTimersByTimeAsync(READ_GIVE_UP_MS);
      expect(signal?.aborted).toBe(true);
      await stuck;
      await vi.advanceTimersByTimeAsync(1);
      expect(library.snapshot().active).toEqual({ light: "quay-night", dark: "quay-night" });
    } finally {
      vi.useRealTimers();
    }
  });

  it("retries a failed recovery read, waiting longer each time, until it succeeds", async () => {
    const fake = fakeThemes({ light: "fjord", dark: "fjord" });
    const library = new ThemeLibrary(fake.client);
    await library.load();
    vi.useFakeTimers();
    try {
      const down = () => Promise.reject(new ApiError("network", "The board could not reach inspan.", 0, null));
      vi.mocked(fake.client.list).mockImplementationOnce(down).mockImplementationOnce(down);
      const lists = () => vi.mocked(fake.client.list).mock.calls.length;
      const before = lists();
      await fake.client.pick({ theme: "quay-night" });
      await library.repaint();
      expect(lists()).toBe(before + 1);
      await vi.advanceTimersByTimeAsync(RETRY_FIRST_MS - 1);
      expect(lists()).toBe(before + 1);
      await vi.advanceTimersByTimeAsync(1);
      expect(lists()).toBe(before + 2);
      expect(library.snapshot().active).toEqual({ light: "fjord", dark: "fjord" });
      await vi.advanceTimersByTimeAsync(2 * RETRY_FIRST_MS - 1);
      expect(lists()).toBe(before + 2);
      await vi.advanceTimersByTimeAsync(1);
      expect(lists()).toBe(before + 3);
      expect(library.snapshot().active).toEqual({ light: "quay-night", dark: "quay-night" });
      await vi.advanceTimersByTimeAsync(4 * RETRY_MAX_MS);
      expect(lists()).toBe(before + 3);
    } finally {
      vi.useRealTimers();
    }
  });

  it("retries a recovery read it gave up on", async () => {
    const fake = fakeThemes({ light: "fjord", dark: "fjord" });
    const library = new ThemeLibrary(fake.client);
    await library.load();
    vi.useFakeTimers();
    try {
      vi.mocked(fake.client.list).mockImplementationOnce(() => new Promise(() => undefined));
      const lists = () => vi.mocked(fake.client.list).mock.calls.length;
      const before = lists();
      await fake.client.pick({ theme: "quay-night" });
      const stuck = library.repaint();
      const signal = vi.mocked(fake.client.list).mock.lastCall?.[0]?.signal;
      await vi.advanceTimersByTimeAsync(READ_GIVE_UP_MS);
      await stuck;
      expect(signal?.aborted).toBe(true);
      expect(lists()).toBe(before + 1);
      await vi.advanceTimersByTimeAsync(RETRY_FIRST_MS);
      expect(lists()).toBe(before + 2);
      expect(library.snapshot().active).toEqual({ light: "quay-night", dark: "quay-night" });
    } finally {
      vi.useRealTimers();
    }
  });

  it("holds a retry until the board writes in flight finish", async () => {
    const fake = fakeThemes({ light: "fjord", dark: "fjord" });
    const library = new ThemeLibrary(fake.client);
    await library.load();
    vi.useFakeTimers();
    try {
      vi.mocked(fake.client.list).mockRejectedValueOnce(new ApiError("network", "The board could not reach inspan.", 0, null));
      const lists = () => vi.mocked(fake.client.list).mock.calls.length;
      const before = lists();
      await library.repaint();
      let finish = () => undefined as void;
      const writing = library.track(() => new Promise<void>((done) => (finish = done)));
      await vi.advanceTimersByTimeAsync(4 * RETRY_MAX_MS);
      expect(lists()).toBe(before + 1);
      await fake.client.pick({ theme: "quay-night" });
      finish();
      await writing;
      await vi.advanceTimersByTimeAsync(0);
      expect(lists()).toBe(before + 2);
      expect(library.snapshot().active).toEqual({ light: "quay-night", dark: "quay-night" });
    } finally {
      vi.useRealTimers();
    }
  });

  it("stops retrying once closed, aborting its read, and reads again when opened", async () => {
    const fake = fakeThemes({ light: "fjord", dark: "fjord" });
    const library = new ThemeLibrary(fake.client);
    await library.load();
    vi.useFakeTimers();
    try {
      vi.mocked(fake.client.list).mockImplementationOnce(() => new Promise(() => undefined));
      const lists = () => vi.mocked(fake.client.list).mock.calls.length;
      const before = lists();
      const stuck = library.repaint();
      const signal = vi.mocked(fake.client.list).mock.lastCall?.[0]?.signal;
      library.close();
      expect(signal?.aborted).toBe(true);
      await stuck;
      await vi.advanceTimersByTimeAsync(4 * RETRY_MAX_MS);
      expect(lists()).toBe(before + 1);
      await library.repaint();
      expect(lists()).toBe(before + 1);
      await fake.client.pick({ theme: "quay-night" });
      library.open();
      await vi.advanceTimersByTimeAsync(0);
      expect(lists()).toBe(before + 2);
      expect(library.snapshot().active).toEqual({ light: "quay-night", dark: "quay-night" });
    } finally {
      vi.useRealTimers();
    }
  });

  it("keeps to the retry wait when board writes finish while a recovery read keeps failing", async () => {
    const fake = fakeThemes({ light: "fjord", dark: "fjord" });
    const library = new ThemeLibrary(fake.client);
    await library.load();
    vi.useFakeTimers();
    try {
      vi.mocked(fake.client.list).mockRejectedValue(new ApiError("network", "The board could not reach inspan.", 0, null));
      const lists = () => vi.mocked(fake.client.list).mock.calls.length;
      const before = lists();
      await library.repaint();
      for (let i = 0; i < 4; i += 1) await library.track(async () => undefined);
      await vi.advanceTimersByTimeAsync(RETRY_FIRST_MS - 1);
      expect(lists()).toBe(before + 1);
      await vi.advanceTimersByTimeAsync(1);
      expect(lists()).toBe(before + 2);
    } finally {
      vi.mocked(fake.client.list).mockReset();
      vi.useRealTimers();
    }
  });

  it("reads again at once when reopened before its aborted read settles", async () => {
    const fake = fakeThemes({ light: "fjord", dark: "fjord" });
    const library = new ThemeLibrary(fake.client);
    await library.load();
    vi.useFakeTimers();
    try {
      vi.mocked(fake.client.list).mockImplementationOnce(() => new Promise(() => undefined));
      const lists = () => vi.mocked(fake.client.list).mock.calls.length;
      const before = lists();
      const stuck = library.repaint();
      await fake.client.pick({ theme: "quay-night" });
      library.close();
      library.open();
      await stuck;
      await vi.advanceTimersByTimeAsync(0);
      expect(lists()).toBe(before + 2);
      expect(library.snapshot().active).toEqual({ light: "quay-night", dark: "quay-night" });
    } finally {
      vi.useRealTimers();
    }
  });

  it("reads again once the write in flight finishes when reopened before its aborted read settles", async () => {
    const fake = fakeThemes({ light: "fjord", dark: "fjord" });
    const library = new ThemeLibrary(fake.client);
    await library.load();
    vi.useFakeTimers();
    try {
      vi.mocked(fake.client.list).mockImplementationOnce(() => new Promise(() => undefined));
      const lists = () => vi.mocked(fake.client.list).mock.calls.length;
      const before = lists();
      const stuck = library.repaint();
      let finish = () => undefined as void;
      const writing = library.track(() => new Promise<void>((done) => (finish = done)));
      library.close();
      library.open();
      await stuck;
      await fake.client.pick({ theme: "quay-night" });
      finish();
      await writing;
      await vi.advanceTimersByTimeAsync(0);
      expect(lists()).toBe(before + 2);
      expect(library.snapshot().active).toEqual({ light: "quay-night", dark: "quay-night" });
    } finally {
      vi.useRealTimers();
    }
  });

  it("does not count a read it closed as a failure when it next waits to retry", async () => {
    const fake = fakeThemes({ light: "fjord", dark: "fjord" });
    const library = new ThemeLibrary(fake.client);
    await library.load();
    vi.useFakeTimers();
    try {
      vi.mocked(fake.client.list)
        .mockImplementationOnce(() => new Promise(() => undefined))
        .mockRejectedValueOnce(new ApiError("network", "The board could not reach inspan.", 0, null));
      const lists = () => vi.mocked(fake.client.list).mock.calls.length;
      const before = lists();
      const stuck = library.repaint();
      library.close();
      await stuck;
      library.open();
      await vi.advanceTimersByTimeAsync(0);
      expect(lists()).toBe(before + 2);
      await vi.advanceTimersByTimeAsync(RETRY_FIRST_MS);
      expect(lists()).toBe(before + 3);
    } finally {
      vi.useRealTimers();
    }
  });

  it("does not paint a recovery read that answers as it is closed, and reads again when opened", async () => {
    const fake = fakeThemes({ light: "fjord", dark: "fjord" });
    const library = new ThemeLibrary(fake.client);
    await library.load();
    const real = vi.mocked(fake.client.list).getMockImplementation()!;
    await fake.client.pick({ theme: "quay-night" });
    vi.mocked(fake.client.list).mockReturnValueOnce(Promise.resolve(await real()));
    const lists = () => vi.mocked(fake.client.list).mock.calls.length;
    const before = lists();
    const recovering = library.repaint();
    library.close();
    await recovering;
    expect(library.snapshot().active).toEqual({ light: "fjord", dark: "fjord" });
    expect(lists()).toBe(before + 1);
    library.open();
    await waitFor(() => expect(lists()).toBe(before + 2));
    await waitFor(() => expect(library.snapshot().active).toEqual({ light: "quay-night", dark: "quay-night" }));
  });

  it("doubles the wait between retries up to a cap", () => {
    expect([1, 2, 3, 5, 6, 50].map(retryDelay)).toEqual([RETRY_FIRST_MS, 2 * RETRY_FIRST_MS, 4 * RETRY_FIRST_MS, 16 * RETRY_FIRST_MS, RETRY_MAX_MS, RETRY_MAX_MS]);
  });

  it("reloads the board's pick when picks it gave up on answer late", async () => {
    const fake = fakeThemes({ light: "fjord", dark: "fjord" });
    const library = new ThemeLibrary(fake.client);
    await library.load();
    const real = vi.mocked(fake.client.pick).getMockImplementation()!;
    const lates: (() => void)[] = [];
    vi.mocked(fake.client.pick).mockImplementation(async (choice, _versions, late) => {
      fake.picks.push(choice);
      if (late) lates.push(late);
      throw new ApiError("network", "The board could not reach inspan.", 0, null);
    });
    const lists = vi.mocked(fake.client.list).mock.calls.length;
    await Promise.all([library.pick({ theme: "linen" }, fakePainter()).catch(() => null), library.pick({ theme: "quay-night" }, fakePainter()).catch(() => null)]);
    await waitFor(() => expect(vi.mocked(fake.client.list).mock.calls.length).toBe(lists + 1));
    expect(library.snapshot().active).toEqual({ light: "fjord", dark: "fjord" });
    await real({ theme: "quay-night" });
    lates[1]?.();
    lates[0]?.();
    await waitFor(() => expect(library.snapshot().active).toEqual({ light: "quay-night", dark: "quay-night" }));
  });

  it("keeps picks in order after one the board did not answer, then reloads the board's pick", async () => {
    const fake = fakeThemes();
    const library = new ThemeLibrary(fake.client);
    let fail = () => undefined as void;
    vi.mocked(fake.client.pick).mockImplementationOnce((choice) => {
      fake.picks.push(choice);
      return new Promise((_, reject) => (fail = () => reject(new ApiError("network", "The board could not reach inspan.", 0, null))));
    });
    const first = library.pick({ theme: "fjord" }, fakePainter()).catch((e: unknown) => e);
    const second = library.pick({ theme: "quay-night" }, fakePainter());
    await new Promise((r) => setTimeout(r, 20));
    expect(fake.picks).toEqual([{ theme: "fjord" }]);
    const lists = vi.mocked(fake.client.list).mock.calls.length;
    fail();
    expect(await first).toBeInstanceOf(ApiError);
    await second;
    expect(fake.picks).toEqual([{ theme: "fjord" }, { theme: "quay-night" }]);
    await waitFor(() => expect(vi.mocked(fake.client.list).mock.calls.length).toBe(lists + 1));
    expect(library.snapshot().active).toEqual({ light: "quay-night", dark: "quay-night" });
  });

  it("puts the last passing draft back on the page when the tab shows again", async () => {
    const user = userEvent.setup();
    const fake = fakeThemes();
    vi.mocked(fake.client.save).mockImplementationOnce(() => new Promise(() => undefined));
    const log: string[] = [];
    const painter: ThemePainter = { ...fakePainter(), preview: (t) => void log.push(`preview ${t.dark.canvas}`), restore: () => void log.push("restore") };
    const library = new ThemeLibrary(fake.client);
    const { rerender } = render(<ThemeList library={library} active painter={painter} />);
    expand("Your themes");
    await user.click(await screen.findByRole("button", { name: "Edit Quay Night" }));
    const dialog = screen.getByRole("dialog", { name: "Edit Quay Night" });
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    const canvas = within(dialog).getByRole("textbox", { name: "Canvas" });
    await user.clear(canvas);
    await user.type(canvas, "#eeeeee");
    expect(within(dialog).getByRole("status")).toHaveTextContent(/^Save is blocked|^Saving/);
    rerender(<ThemeList library={library} active={false} painter={painter} />);
    log.length = 0;
    rerender(<ThemeList library={library} active painter={painter} />);
    expect(log).toEqual([`preview ${NIGHT.file.canvas}`]);
  });

  it("drops an older stylesheet still loading once a newer list finds the board's own one painted", async () => {
    const fake = fakeThemes({ light: "fjord", dark: "fjord" });
    const real = vi.mocked(fake.client.list).getMockImplementation()!;
    const painted = document.createElement("link");
    painted.rel = "stylesheet";
    painted.id = "inspan-theme";
    painted.href = "/api/board/theme.css?rev=r0";
    document.head.append(painted);
    const library = new ThemeLibrary(fake.client);
    vi.mocked(fake.client.list).mockImplementationOnce(async () => ({ ...(await real()), rev: "r1" }));
    await library.load();
    const pending = [...document.head.querySelectorAll<HTMLLinkElement>('link[rel="stylesheet"]')].find((l) => l !== painted)!;
    expect(pending.getAttribute("href")).toContain("rev=r1");
    vi.mocked(fake.client.list).mockImplementationOnce(async () => ({ ...(await real()), rev: "r0" }));
    await library.load();
    await act(async () => void pending.dispatchEvent(new Event("load")));
    expect([...document.head.querySelectorAll('link[rel="stylesheet"]')]).toEqual([painted]);
  });

  it("finishes a save started before the tab was hidden, with its notice and Undo", async () => {
    const user = userEvent.setup();
    const fake = fakeThemes();
    const real = vi.mocked(fake.client.save).getMockImplementation()!;
    let land = () => undefined as void;
    vi.mocked(fake.client.save).mockImplementationOnce((id, file, guard) => real(id, file, guard).then((v) => new Promise((resolve) => (land = () => resolve(v)))));
    const library = new ThemeLibrary(fake.client);
    const { rerender } = render(<ThemeList library={library} active painter={fakePainter()} />);
    expand("Built-in themes");
    await choose("Fjord");
    await user.click(await screen.findByRole("button", { name: "Customize Fjord" }));
    await user.click(within(screen.getByRole("dialog", { name: "Customize Fjord" })).getByRole("button", { name: "Save" }));
    rerender(<ThemeList library={library} active={false} painter={fakePainter()} />);
    await act(async () => land());
    rerender(<ThemeList library={library} active painter={fakePainter()} />);
    expect(await screen.findByRole("status")).toHaveTextContent("Theme: Fjord copy, saved to your themes.");
    expect(fake.picks).toEqual([{ theme: "fjord-copy" }]);
    expect(screen.getByRole("button", { name: "Undo" })).toBeInTheDocument();
  });

  it("loads again each time it is shown", async () => {
    const fake = fakeThemes();
    const library = new ThemeLibrary(fake.client);
    const { rerender } = render(<ThemeList library={library} active={false} painter={fakePainter()} />);
    expand("Your themes");
    expect(fake.client.list).not.toHaveBeenCalled();
    rerender(<ThemeList library={library} active painter={fakePainter()} />);
    await screen.findByRole("button", { name: "Apply Quay Night" });
    rerender(<ThemeList library={library} active={false} painter={fakePainter()} />);
    await act(async () => rerender(<ThemeList library={library} active painter={fakePainter()} />));
    expect(fake.client.list).toHaveBeenCalledTimes(2);
  });
});

const EXTENSION = "catppuccin.catppuccin-vsc";
const LABEL = "Catppuccin for VSCode";
const NAME = `${LABEL} 3.17.0`;

function palette(id: string, name: string, appearance: "light" | "dark", canvas: string, accent: string, version = "3.17.0"): StoredTheme {
  const source = { kind: "openvsx" as const, label: LABEL, pack: { extension: EXTENSION, version, palette: name } };
  return { id, name, updatedAt: "2026-12-01T00:00:00Z", version: "v1", file: { version: 1, name, appearance, canvas, accent, source } };
}

const LATTE = palette("catppuccin-latte", "Catppuccin Latte", "light", "#eff1f5", "#1e66f5");
const FRAPPE = palette("catppuccin-frappe", "Catppuccin Frappé", "dark", "#303446", "#4ea1e8");
const MOCHA = palette("catppuccin-mocha", "Catppuccin Mocha", "dark", "#1e1e2e", "#4ea1e8");
const OLD_MOCHA = palette("catppuccin-mocha-old", "Catppuccin Mocha 2", "dark", "#1e1e2e", "#4ea1e8", "3.16.0");
const PACK = [NIGHT, LATTE, FRAPPE, MOCHA];

function vsixTheme(name: string): OpenVsxInstall["themes"][number]["theme"] {
  const parsed = parseJsonc(readFileSync(join(__dirname, "import", "fixtures", "dracula.vscode.jsonc"), "utf8"));
  if (!parsed.ok) throw new Error(parsed.message);
  return { ...(parsed.value as object), name } as OpenVsxInstall["themes"][number]["theme"];
}

function fakeOpenVsx(fail?: ApiError): OpenVsxClient {
  const labels = ["Catppuccin Latte", "Catppuccin Frappé", "Catppuccin Macchiato", "Catppuccin Mocha"];
  return {
    search: vi.fn(async () => {
      throw new Error("no search here");
    }),
    install: vi.fn(async (ext) => {
      if (fail) throw fail;
      return { ...ext, displayName: LABEL, license: "MIT", icon: null, themes: labels.map((label) => ({ label, uiTheme: "vs-dark", theme: vsixTheme(label) })) };
    }),
  };
}

const packRow = () => screen.getByRole("button", { name: `Manage the palettes of ${NAME}` }).closest("li")!;
const switcher = (mode?: "light" | "dark") => screen.getByRole("group", { name: `Switch ${NAME} palette${mode ? ` for ${mode} mode` : ""}` });

describe("ThemeList packs", () => {
  it("shows the saved palettes of one extension version as one entry with a switcher", async () => {
    setup({ light: "catppuccin-mocha", dark: "catppuccin-mocha" }, false, [...PACK, OLD_MOCHA]);
    await screen.findByRole("list", { name: "Your themes" });
    const items = within(group("Your themes")).getAllByRole("listitem");
    expect(items.map((li) => li.dataset.packKey ?? li.dataset.themeKey)).toEqual(["theme:quay-night", `pack:${EXTENSION}@3.17.0`, `pack:${EXTENSION}@3.16.0`]);
    expect(packRow()).toHaveTextContent("3.17.0, 3 palettes saved");
    expect(packRow()).toHaveTextContent("Current: Catppuccin Mocha");
    const chips = within(switcher()).getAllByRole("button");
    expect(chips.map((b) => [b.textContent, b.getAttribute("aria-label"), b.getAttribute("aria-pressed")])).toEqual([
      ["Latte", "Catppuccin Latte", "false"],
      ["Frappé", "Catppuccin Frappé", "false"],
      ["Mocha", "Catppuccin Mocha", "true"],
    ]);
    expect(screen.queryByRole("button", { name: "Apply Catppuccin Latte" })).toBeNull();
  });

  it("opens the correct saved pack at the current palette without switching", async () => {
    const { user, picks } = setup({ light: "linen", dark: MOCHA.id }, false, PACK);
    const current = await screen.findByRole("button", { name: /Show Catppuccin Mocha in the library/ });
    expand("Your themes");
    await user.click(current);
    expect(screen.getByRole("button", { name: "Edit Catppuccin Mocha" })).toHaveFocus();
    expect(picks).toEqual([]);
  });

  it("switches palettes at once for both modes when the pack holds both", async () => {
    const { user, picks } = setup({ light: "catppuccin-mocha", dark: "catppuccin-mocha" }, false, PACK);
    await screen.findByRole("list", { name: "Your themes" });
    await user.click(within(switcher()).getByRole("button", { name: "Catppuccin Latte" }));
    expect(await screen.findByRole("status")).toHaveTextContent("Theme: Catppuccin Latte.");
    expect(within(switcher()).getByRole("button", { name: "Catppuccin Latte" })).toHaveAttribute("aria-pressed", "true");
    await user.click(within(switcher()).getByRole("button", { name: "Catppuccin Frappé" }));
    await waitFor(() => expect(packRow()).toHaveTextContent("Current: Catppuccin Frappé"));
    expect(picks).toEqual([{ theme: "catppuccin-latte" }, { theme: "catppuccin-frappe" }]);
  });

  it("keeps a palette button on a pack with one saved palette", async () => {
    const { user, picks } = setup({ light: "quay-night", dark: "quay-night" }, false, [NIGHT, MOCHA]);
    await screen.findByRole("list", { name: "Your themes" });
    const chip = within(switcher()).getByRole("button", { name: "Catppuccin Mocha" });
    expect(chip).toHaveTextContent("Catppuccin Mocha");
    expect(chip).toHaveAttribute("aria-pressed", "false");
    await user.click(chip);
    await waitFor(() => expect(packRow()).toHaveTextContent("Current: Catppuccin Mocha"));
    expect(picks).toEqual([{ theme: "catppuccin-mocha" }]);
  });

  it("switches only the mode the pack holds, and the mode Apply to names", async () => {
    const { user, picks } = setup({ light: "linen", dark: "catppuccin-mocha" }, false, PACK);
    await screen.findByRole("list", { name: "Your themes" });
    expect(within(switcher("dark")).getByText("Dark mode only")).toBeVisible();
    await user.click(within(switcher("dark")).getByRole("button", { name: "Catppuccin Frappé" }));
    await waitFor(() => expect(packRow()).toHaveTextContent("Current for dark mode: Catppuccin Frappé"));
    expect(row("Linen")).toHaveTextContent("Current for light mode");
    await user.click(screen.getByRole("radio", { name: "Light" }));
    await user.click(within(switcher("light")).getByRole("button", { name: "Catppuccin Latte" }));
    await waitFor(() => expect(packRow()).toHaveTextContent("Current for light mode: Catppuccin Latte, Current for dark mode: Catppuccin Frappé"));
    expect(picks).toEqual([{ dark: "catppuccin-frappe" }, { light: "catppuccin-latte" }]);
  });

  it("lists each saved palette under Manage, with Apply, Edit, Export and Delete", async () => {
    const { user, removes } = setup({ light: "catppuccin-mocha", dark: "catppuccin-mocha" }, false, PACK);
    await screen.findByRole("list", { name: "Your themes" });
    const manage = screen.getByRole("button", { name: `Manage the palettes of ${NAME}` });
    expect(manage).toHaveAttribute("aria-expanded", "false");
    await user.click(manage);
    expect(manage).toHaveAttribute("aria-expanded", "true");
    const saved = screen.getByRole("list", { name: `Saved palettes of ${NAME}` });
    expect(
      within(saved)
        .getAllByRole("listitem")
        .map((li) => li.dataset.themeKey),
    ).toEqual(["theme:catppuccin-latte", "theme:catppuccin-frappe", "theme:catppuccin-mocha"]);
    expect(within(saved).getByRole("button", { name: "Edit Catppuccin Frappé" })).toBeInTheDocument();
    expect(within(saved).getByRole("button", { name: "Export Catppuccin Frappé" })).toBeInTheDocument();
    await user.click(within(saved).getByRole("button", { name: "Delete Catppuccin Frappé" }));
    expect(await screen.findByRole("status")).toHaveTextContent("Deleted Catppuccin Frappé.");
    expect(removes.map((r) => r.id)).toEqual(["catppuccin-frappe"]);
    expect(
      within(switcher())
        .getAllByRole("button")
        .map((b) => b.textContent),
    ).toEqual(["Latte", "Mocha"]);
    expect(screen.queryByRole("button", { name: /Find the other palettes/ })).toBeNull();
  });

  it("fetches the pack's version again and saves a palette not saved yet, applying none", async () => {
    const openVsx = fakeOpenVsx();
    const { user, saves, picks } = setup({ light: "catppuccin-mocha", dark: "catppuccin-mocha" }, false, PACK, openVsx);
    await screen.findByRole("list", { name: "Your themes" });
    await user.click(screen.getByRole("button", { name: `Manage the palettes of ${NAME}` }));
    await user.click(screen.getByRole("button", { name: `Find the other palettes of ${LABEL} 3.17.0` }));
    expect(openVsx.install).toHaveBeenCalledWith({ namespace: "catppuccin", name: "catppuccin-vsc", version: "3.17.0" }, { signal: expect.any(AbortSignal) });
    const missing = await screen.findByRole("list", { name: `Palettes of ${LABEL} 3.17.0 not saved yet` });
    expect(
      within(missing)
        .getAllByRole("listitem")
        .map((li) => li.dataset.palette),
    ).toEqual(["Catppuccin Macchiato"]);
    await user.click(within(missing).getByRole("button", { name: "Save Catppuccin Macchiato" }));
    expect(await screen.findByRole("status")).toHaveTextContent("Saved Catppuccin Macchiato to your themes.");
    expect(saves.map((x) => [x.id, x.file.source, x.guard])).toEqual([
      ["catppuccin-macchiato", { kind: "openvsx", label: LABEL, pack: { extension: EXTENSION, version: "3.17.0", palette: "Catppuccin Macchiato" } }, { create: true }],
    ]);
    expect(picks).toEqual([]);
    expect(
      within(switcher())
        .getAllByRole("button")
        .map((b) => b.textContent),
    ).toEqual(["Latte", "Frappé", "Mocha", "Macchiato"]);
    expect(screen.getByText(`Every palette of ${LABEL} 3.17.0 is in your themes.`)).toBeInTheDocument();
    expect(openVsx.install).toHaveBeenCalledTimes(1);
  });

  it("says why the pack could not be fetched and offers to try again", async () => {
    const openVsx = fakeOpenVsx(new ApiError("http", "no such version", 404, null));
    const { user } = setup(null, false, PACK, openVsx);
    await screen.findByRole("list", { name: "Your themes" });
    await user.click(screen.getByRole("button", { name: `Manage the palettes of ${NAME}` }));
    await user.click(screen.getByRole("button", { name: `Find the other palettes of ${LABEL} 3.17.0` }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not install the extension: Open VSX has no such extension or version. no such version");
    expect(screen.getByRole("button", { name: `Find the other palettes of ${LABEL} 3.17.0` })).toHaveTextContent("Try again");
  });

  it("shows a pack as one option in the top-bar picker and switches palettes with the arrow keys", async () => {
    const { user, picks } = setup({ light: "catppuccin-mocha", dark: "catppuccin-mocha" }, true, PACK);
    await screen.findByRole("list", { name: "Your themes" });
    await user.click(screen.getByRole("button", { name: "Themes" }));
    const options = () => screen.getAllByRole("option").filter((o) => o.dataset.packKey);
    expect(options()).toHaveLength(1);
    expect(options()[0]).toHaveAccessibleName(/^Catppuccin Mocha, palette 3 of 3 of Catppuccin for VSCode/);
    const search = screen.getByRole("combobox", { name: "Search themes" });
    fireEvent.keyDown(search, { key: "ArrowRight" });
    expect(options()[0]).toHaveAttribute("data-theme-key", "theme:catppuccin-latte");
    expect(options()[0]).toHaveAttribute("aria-selected", "true");
    fireEvent.keyDown(search, { key: "ArrowLeft" });
    fireEvent.keyDown(search, { key: "ArrowLeft" });
    expect(options()[0]).toHaveAttribute("data-theme-key", "theme:catppuccin-frappe");
    fireEvent.keyDown(search, { key: "Enter" });
    await waitFor(() => expect(packRow()).toHaveTextContent("Current: Catppuccin Frappé"));
    expect(picks).toEqual([{ theme: "catppuccin-frappe" }]);
  });

  it("switches the mode the pack holds from a palette chip in the picker", async () => {
    const { user, picks } = setup({ light: "catppuccin-latte", dark: null }, true, PACK);
    await screen.findByRole("list", { name: "Your themes" });
    await user.click(screen.getByRole("button", { name: "Themes" }));
    const chip = document.querySelector<HTMLElement>('[data-palette-key="theme:catppuccin-frappe"]')!;
    await user.click(chip);
    await waitFor(() => expect(picks).toEqual([{ light: "catppuccin-frappe" }]));
    await waitFor(() => expect(packRow()).toHaveTextContent("Current for light mode: Catppuccin Frappé"));
  });

  it("lists each matching palette on its own while searching, and leaves the caret keys to the search box", async () => {
    const { user } = setup({ light: "catppuccin-mocha", dark: "catppuccin-mocha" }, true, PACK);
    await screen.findByRole("list", { name: "Your themes" });
    await user.click(screen.getByRole("button", { name: "Themes" }));
    const search = screen.getByRole("combobox", { name: "Search themes" });
    await user.type(search, "catppuccin");
    const keys = () => screen.getAllByRole("option").map((o) => o.dataset.themeKey);
    expect(keys()).toEqual(["theme:catppuccin-latte", "theme:catppuccin-frappe", "theme:catppuccin-mocha"]);
    expect(screen.getAllByRole("option").filter((o) => o.dataset.packKey)).toEqual([]);
    const lit = () => screen.getAllByRole("option").find((o) => o.getAttribute("aria-selected") === "true")?.dataset.themeKey;
    const before = lit();
    fireEvent.keyDown(search, { key: "ArrowRight" });
    expect(lit()).toBe(before);
  });

  it("leaves the caret keys to a search box holding only spaces", async () => {
    const { user } = setup({ light: "catppuccin-mocha", dark: "catppuccin-mocha" }, true, PACK);
    await screen.findByRole("list", { name: "Your themes" });
    await user.click(screen.getByRole("button", { name: "Themes" }));
    const search = screen.getByRole("combobox", { name: "Search themes" });
    await user.type(search, "  ");
    fireEvent.keyDown(search, { key: "ArrowLeft" });
    expect(screen.getAllByRole("option").find((o) => o.dataset.packKey)).toHaveAttribute("data-theme-key", "theme:catppuccin-mocha");
  });

  it("moves to the next palette from a button outside the list, then applies it from its option", async () => {
    const { user, picks } = setup({ light: "catppuccin-mocha", dark: "catppuccin-mocha" }, true, PACK);
    await screen.findByRole("list", { name: "Your themes" });
    await user.click(screen.getByRole("button", { name: "Themes" }));
    await user.click(screen.getByRole("button", { name: `Show the next palette of ${LABEL}: Catppuccin Latte` }));
    const option = screen.getAllByRole("option").find((o) => o.dataset.packKey)!;
    expect(option).toHaveAttribute("data-theme-key", "theme:catppuccin-latte");
    expect(screen.getByRole("button", { name: `Show the next palette of ${LABEL}: Catppuccin Frappé` })).toBeInTheDocument();
    await user.click(option);
    await waitFor(() => expect(picks).toEqual([{ theme: "catppuccin-latte" }]));
  });

  it("switches the mode the whole pack holds when a search hides its other palettes", async () => {
    const { user, picks } = setup({ light: "linen", dark: "catppuccin-mocha" }, true, PACK);
    await screen.findByRole("list", { name: "Your themes" });
    await user.click(screen.getByRole("button", { name: "Themes" }));
    await user.type(screen.getByRole("combobox", { name: "Search themes" }), "latte");
    fireEvent.keyDown(screen.getByRole("combobox", { name: "Search themes" }), { key: "Enter" });
    await waitFor(() => expect(picks).toEqual([{ dark: "catppuccin-latte" }]));
    expect(row("Linen")).toHaveTextContent("Current for light mode");
  });

  it("forgets a palette moved to once Theme for changes, so Enter keeps the mode's own palette", async () => {
    const { user, picks } = setup({ light: "catppuccin-mocha", dark: "catppuccin-latte" }, true, PACK);
    await screen.findByRole("list", { name: "Your themes" });
    await user.click(screen.getByRole("button", { name: "Themes" }));
    const search = screen.getByRole("combobox", { name: "Search themes" });
    fireEvent.keyDown(search, { key: "ArrowRight" });
    expect(screen.getAllByRole("option").find((o) => o.dataset.packKey)).toHaveAttribute("data-theme-key", "theme:catppuccin-frappe");
    await user.click(within(screen.getByRole("group", { name: "Theme for" })).getByRole("radio", { name: "Light" }));
    expect(screen.getAllByRole("option").find((o) => o.dataset.packKey)).toHaveAttribute("data-theme-key", "theme:catppuccin-mocha");
    fireEvent.keyDown(search, { key: "Enter" });
    await waitFor(() => expect(picks).toEqual([{ light: "catppuccin-mocha" }]));
  });

  it("previews a palette in the mode the switch will change", async () => {
    const fake = fakeThemes({ light: "catppuccin-latte", dark: null }, PACK);
    const library = new ThemeLibrary(fake.client);
    const previews: boolean[] = [];
    const painter = { ...fakePainter(), preview: (_theme: unknown, dark: boolean) => void previews.push(dark) };
    render(<ThemePicker themes={fake.client} library={library} prefs={PREFS} setPrefs={() => undefined} open onOpenChange={() => undefined} painter={painter} />);
    await waitFor(() => expect(screen.getAllByRole("option").find((o) => o.dataset.packKey)).toBeTruthy());
    fireEvent.pointerEnter(screen.getAllByRole("option").find((o) => o.dataset.packKey)!);
    fireEvent.keyDown(screen.getByRole("combobox", { name: "Search themes" }), { key: "ArrowRight" });
    await waitFor(() => expect(previews.at(-1)).toBe(false));
    expect(screen.getAllByRole("option").find((o) => o.dataset.packKey)).toHaveAttribute("data-theme-key", "theme:catppuccin-frappe");
  });

  it("names the version on picker options whose palettes share a name", async () => {
    const { user } = setup(null, true, [...PACK, palette("catppuccin-mocha-old", "Catppuccin Mocha", "dark", "#1e1e2e", "#4ea1e8", "3.16.0")]);
    await screen.findByRole("list", { name: "Your themes" });
    await user.click(screen.getByRole("button", { name: "Themes" }));
    await user.type(screen.getByRole("combobox", { name: "Search themes" }), "mocha");
    expect(screen.getAllByRole("option").map((o) => o.textContent)).toEqual(["Catppuccin Mocha3.17.0", "Catppuccin Mocha3.16.0"]);
  });

  it("keeps focus on a palette button switched from the keyboard", async () => {
    const { user } = setup({ light: "catppuccin-mocha", dark: "catppuccin-mocha" }, false, PACK);
    await screen.findByRole("list", { name: "Your themes" });
    const latte = within(switcher()).getByRole("button", { name: "Catppuccin Latte" });
    latte.focus();
    await user.keyboard("{Enter}");
    expect(await screen.findByRole("status")).toHaveTextContent("Theme: Catppuccin Latte.");
    expect(latte).toHaveFocus();
  });

  it("drops a pack fetch still running when the list goes away", async () => {
    const openVsx = fakeOpenVsx();
    let signal: AbortSignal | undefined;
    vi.mocked(openVsx.install).mockImplementationOnce((_ext, options) => {
      signal = options?.signal;
      return new Promise(() => undefined);
    });
    const fake = fakeThemes(null, PACK);
    const library = new ThemeLibrary(fake.client);
    const user = userEvent.setup();
    const { unmount } = render(<ThemeList library={library} openVsx={openVsx} active painter={fakePainter()} />);
    expand("Your themes");
    await user.click(await screen.findByRole("button", { name: `Manage the palettes of ${NAME}` }));
    await user.click(screen.getByRole("button", { name: `Find the other palettes of ${NAME}` }));
    expect(signal?.aborted).toBe(false);
    unmount();
    expect(signal?.aborted).toBe(true);
  });
});
